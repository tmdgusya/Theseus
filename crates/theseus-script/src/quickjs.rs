//! QuickJS backend. A fresh runtime per run, on its own thread: rquickjs needs `'static`
//! callbacks, so the script thread asks the caller's thread to perform each host call over a
//! channel and waits for the reply. Calls stay synchronous and in program order.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use rquickjs::{Coerced, Context, Ctx, FromJs, Function, Promise, Runtime, Value as JsValue};
use serde_json::{Value, json};

use crate::{CONSOLE_CAP, Ending, Host, Limits, Reply, ScriptError, ScriptRun, ScriptRuntime};

const PRELUDE: &str = include_str!("prelude.js");
const HALT: &str = r#"{"halt":true}"#;

/// How often a script that computes without calling the host is checked on.
const CHECK: Duration = Duration::from_millis(50);

pub struct QuickJs;

enum ToHost {
    Call(String, Value),
    Done(ScriptRun),
}

impl ScriptRuntime for QuickJs {
    fn run(&self, js: &str, bindings: &[&str], host: &mut dyn Host, limits: &Limits) -> ScriptRun {
        let halt = Arc::new(AtomicBool::new(false));
        std::thread::scope(|scope| {
            let (to_host, from_script) = mpsc::channel::<ToHost>();
            let (to_script, from_host) = mpsc::channel::<Reply>();
            let halted = halt.clone();
            let worker = std::thread::Builder::new()
                .name("theseus-script".into())
                .stack_size(limits.stack_bytes + (8 << 20))
                .spawn_scoped(scope, move || {
                    let run = execute(js, bindings, limits, halted, &to_host, from_host);
                    let _ = to_host.send(ToHost::Done(run));
                })
                .expect("spawn script thread");
            loop {
                match from_script.recv_timeout(CHECK) {
                    Ok(ToHost::Call(name, args)) => {
                        let _ = to_script.send(host.call(&name, args));
                    }
                    Ok(ToHost::Done(run)) => return run,
                    Err(RecvTimeoutError::Timeout) => {
                        if host.halted() {
                            halt.store(true, Ordering::Relaxed);
                        }
                    }
                    Err(RecvTimeoutError::Disconnected) => match worker.join() {
                        Err(panic) => std::panic::resume_unwind(panic),
                        Ok(()) => unreachable!("script thread exits only after sending Done"),
                    },
                }
            }
        })
    }
}

struct State {
    halted: Cell<bool>,
    deadline: Cell<Instant>,
    console: RefCell<Vec<String>>,
    console_bytes: Cell<usize>,
}

fn execute(
    js: &str,
    bindings: &[&str],
    limits: &Limits,
    halt: Arc<AtomicBool>,
    to_host: &Sender<ToHost>,
    from_host: Receiver<Reply>,
) -> ScriptRun {
    let state = Rc::new(State {
        halted: Cell::new(false),
        deadline: Cell::new(Instant::now() + limits.time),
        console: RefCell::new(Vec::new()),
        console_bytes: Cell::new(0),
    });
    let ending = match Runtime::new() {
        Err(e) => Ending::Threw(ScriptError::new("InternalError", e.to_string())),
        Ok(rt) => {
            rt.set_memory_limit(limits.memory_bytes);
            rt.set_max_stack_size(limits.stack_bytes);
            let interrupt = state.clone();
            rt.set_interrupt_handler(Some(Box::new(move || {
                if halt.load(Ordering::Relaxed) {
                    interrupt.halted.set(true);
                }
                interrupt.halted.get() || Instant::now() > interrupt.deadline.get()
            })));
            match Context::full(&rt) {
                Err(e) => Ending::Threw(ScriptError::new("InternalError", e.to_string())),
                Ok(context) => context.with(|ctx| {
                    let ending = evaluate(&ctx, js, bindings, &state, to_host.clone(), from_host);
                    if state.halted.get() {
                        Ending::Halted
                    } else {
                        ending
                    }
                }),
            }
        }
    };
    let console = state.console.take();
    ScriptRun { ending, console }
}

fn evaluate<'js>(
    ctx: &Ctx<'js>,
    js: &str,
    bindings: &[&str],
    state: &Rc<State>,
    to_host: Sender<ToHost>,
    from_host: Receiver<Reply>,
) -> Ending {
    let timed_out = |error: ScriptError| {
        if Instant::now() > state.deadline.get() {
            ScriptError::new("TimeLimit", "script exceeded its time limit")
        } else {
            error
        }
    };
    if let Err(e) = install(ctx, bindings, state, to_host, from_host) {
        return Ending::Threw(ScriptError::new(
            "InternalError",
            format!("installing host bindings: {e}"),
        ));
    }
    // Same line as the script's first line, so line numbers are unchanged.
    let wrapped = format!("(async () => {{{js}\n}})()");
    let promise: Promise = match ctx.eval::<JsValue, _>(wrapped) {
        Ok(value) => match value.into_promise() {
            Some(p) => p,
            None => {
                return Ending::Threw(ScriptError::new(
                    "InternalError",
                    "script did not produce a promise",
                ));
            }
        },
        Err(_) => return Ending::Threw(timed_out(exception(ctx, ctx.catch()))),
    };
    let job_error = ctx.drain_jobs().err().map(|e| match e.into_value(ctx) {
        Ok(value) => exception(ctx, value),
        Err(e) => ScriptError::new("InternalError", e.to_string()),
    });
    match promise.result::<JsValue>() {
        Some(Ok(value)) => match to_json(ctx, value) {
            Ok(v) => Ending::Returned(v),
            Err(e) => Ending::Threw(e),
        },
        Some(Err(_)) => Ending::Threw(timed_out(exception(ctx, ctx.catch()))),
        None => Ending::Threw(timed_out(job_error.unwrap_or_else(|| {
            ScriptError::new(
                "Stalled",
                "the script awaited a promise that can never settle",
            )
        }))),
    }
}

fn install<'js>(
    ctx: &Ctx<'js>,
    bindings: &[&str],
    state: &Rc<State>,
    to_host: Sender<ToHost>,
    from_host: Receiver<Reply>,
) -> rquickjs::Result<()> {
    let call_state = state.clone();
    let host = Function::new(ctx.clone(), move |name: String, args: String| -> String {
        if call_state.halted.get() {
            return HALT.to_owned();
        }
        let args = serde_json::from_str(&args).unwrap_or(Value::Null);
        let started = Instant::now();
        let reply = match to_host.send(ToHost::Call(name, args)) {
            Ok(()) => from_host.recv().unwrap_or(Reply::Halt),
            Err(_) => Reply::Halt,
        };
        call_state
            .deadline
            .set(call_state.deadline.get() + started.elapsed());
        match reply {
            Reply::Return(v) => json!({ "ok": v }).to_string(),
            Reply::Throw(e) => json!({ "err": e }).to_string(),
            Reply::Halt => {
                call_state.halted.set(true);
                HALT.to_owned()
            }
        }
    })?;
    let print_state = state.clone();
    let print = Function::new(ctx.clone(), move |line: String| {
        let used = print_state.console_bytes.get();
        if used < CONSOLE_CAP {
            let mut line = line;
            if used + line.len() > CONSOLE_CAP {
                let mut cut = CONSOLE_CAP - used;
                while !line.is_char_boundary(cut) {
                    cut -= 1;
                }
                line.truncate(cut);
                line.push_str(" [console truncated]");
            }
            print_state.console_bytes.set(used + line.len());
            print_state.console.borrow_mut().push(line);
        }
    })?;
    let prelude: Function = ctx.eval(PRELUDE)?;
    let names: Vec<String> = bindings.iter().map(|s| (*s).to_owned()).collect();
    prelude.call::<_, ()>((host, print, names))
}

fn exception<'js>(ctx: &Ctx<'js>, value: JsValue<'js>) -> ScriptError {
    let field = |key: &str| {
        value
            .as_object()
            .and_then(|o| o.get::<_, Option<Coerced<String>>>(key).ok().flatten())
            .map(|c| c.0)
    };
    match (field("name"), field("message")) {
        (Some(name), Some(message)) => ScriptError::new(name, message),
        _ => {
            let text = Coerced::<String>::from_js(ctx, value.clone()).map(|c| c.0);
            ScriptError::new(
                "Error",
                text.unwrap_or_else(|_| "unknown exception".to_owned()),
            )
        }
    }
}

fn to_json<'js>(ctx: &Ctx<'js>, value: JsValue<'js>) -> Result<Value, ScriptError> {
    if value.is_undefined() {
        return Ok(Value::Null);
    }
    match ctx.json_stringify(value) {
        Ok(Some(s)) => {
            let text = s
                .to_string()
                .map_err(|e| ScriptError::new("TypeError", e.to_string()))?;
            serde_json::from_str(&text).map_err(|e| ScriptError::new("TypeError", e.to_string()))
        }
        Ok(None) => Ok(Value::Null),
        Err(_) => Err(ScriptError::new(
            "TypeError",
            "the script's return value is not JSON",
        )),
    }
}
