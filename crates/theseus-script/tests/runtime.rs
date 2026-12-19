use std::time::{Duration, Instant};

use serde_json::{Value, json};
use theseus_script::{Ending, Host, Limits, QuickJs, Reply, ScriptError, run_ts};

/// Records every call; answers from a closure.
struct Recorder<F: FnMut(&str, &Value) -> Reply> {
    calls: Vec<(String, Value)>,
    answer: F,
}

impl<F: FnMut(&str, &Value) -> Reply> Host for Recorder<F> {
    fn call(&mut self, name: &str, args: Value) -> Reply {
        let reply = (self.answer)(name, &args);
        self.calls.push((name.to_owned(), args));
        reply
    }
}

fn recorder<F: FnMut(&str, &Value) -> Reply>(answer: F) -> Recorder<F> {
    Recorder {
        calls: Vec::new(),
        answer,
    }
}

fn run(ts: &str, bindings: &[&str], host: &mut dyn Host) -> theseus_script::ScriptRun {
    run_ts(
        &QuickJs,
        ts,
        bindings,
        host,
        &Limits {
            time: Duration::from_secs(5),
            ..Limits::default()
        },
    )
}

fn names<F: FnMut(&str, &Value) -> Reply>(r: &Recorder<F>) -> Vec<&str> {
    r.calls.iter().map(|(n, _)| n.as_str()).collect()
}

#[test]
fn host_calls_run_in_program_order_and_resolve_with_the_hosts_value() {
    let mut host = recorder(|name, args| Reply::Return(json!({ "name": name, "args": args })));
    let out = run(
        "const a: any = await fs.read('x');\nconst b = await sh('ls', { idempotent: true });\nreturn [a.name, b.args];",
        &["fs.read", "sh"],
        &mut host,
    );
    assert_eq!(
        out.ending,
        Ending::Returned(json!(["fs.read", ["ls", { "idempotent": true }]]))
    );
    assert_eq!(names(&host), ["fs.read", "sh"]);
}

#[test]
fn a_thrown_host_error_is_catchable_by_name() {
    let mut host = recorder(|_, _| Reply::Throw(ScriptError::new("Interrupted", "cut off")));
    let out = run(
        "try { await sh('x'); return 'no'; } catch (e: any) { return [e.name, e.message, e instanceof Error]; }",
        &["sh"],
        &mut host,
    );
    assert_eq!(
        out.ending,
        Ending::Returned(json!(["Interrupted", "cut off", true]))
    );
}

#[test]
fn halt_stops_the_script_even_if_it_catches_and_no_later_call_reaches_the_host() {
    let mut host = recorder(|name, _| {
        if name == "report" {
            Reply::Halt
        } else {
            Reply::Return(Value::Null)
        }
    });
    let out = run(
        "try { report({}); } catch {}\nawait fs.write('after', 'x');\nwhile (true) {}",
        &["report", "fs.write"],
        &mut host,
    );
    assert_eq!(out.ending, Ending::Halted);
    assert_eq!(names(&host), ["report"]);
}

#[test]
fn clocks_and_randomness_go_through_the_host() {
    let mut host = recorder(|name, args| match name {
        "Date.now" => Reply::Return(json!(1_000_000)),
        "Math.random" => Reply::Return(json!([1, 2, 3, 4])),
        "crypto.getRandomValues" => {
            Reply::Return(json!(vec![7; args[0].as_u64().unwrap() as usize]))
        }
        _ => Reply::Throw(ScriptError::new("TypeError", "unexpected")),
    });
    let out = run(
        "const r = [Math.random(), Math.random()];\n\
         return { now: Date.now(), d: new Date().getTime(), fixed: new Date(5).getTime(), isDate: new Date() instanceof Date,\n\
                  r, bytes: Array.from(crypto.getRandomValues(new Uint8Array(3))) };",
        &[],
        &mut host,
    );
    let Ending::Returned(v) = out.ending else {
        panic!("{:?}", out.ending)
    };
    assert_eq!(v["now"], json!(1_000_000));
    assert_eq!(v["d"], json!(1_000_000));
    assert_eq!(v["fixed"], json!(5));
    assert_eq!(v["isDate"], json!(true));
    assert_eq!(v["bytes"], json!([7, 7, 7]));
    let (r0, r1) = (v["r"][0].as_f64().unwrap(), v["r"][1].as_f64().unwrap());
    assert!((0.0..1.0).contains(&r0) && (0.0..1.0).contains(&r1) && r0 != r1);
    // One seed call, however many numbers are drawn.
    assert_eq!(
        names(&host),
        [
            "Math.random",
            "Date.now",
            "Date.now",
            "Date.now",
            "crypto.getRandomValues"
        ]
    );

    // Same seed, same numbers: replay sees the same world.
    let mut again = recorder(|_, _| Reply::Return(json!([1, 2, 3, 4])));
    let out = run("return [Math.random(), Math.random()];", &[], &mut again);
    assert_eq!(out.ending, Ending::Returned(v["r"].clone()));
}

#[test]
fn no_ambient_io_timers_or_clocks() {
    let mut host = recorder(|_, _| Reply::Return(Value::Null));
    let out = run(
        "return ['fetch','require','process','setTimeout','setInterval','performance','WeakRef','FinalizationRegistry','print','std','os']\n\
           .filter((n) => typeof (globalThis as any)[n] !== 'undefined');",
        &[],
        &mut host,
    );
    assert_eq!(out.ending, Ending::Returned(json!([])));
}

#[test]
fn every_run_gets_a_fresh_runtime() {
    let mut host = recorder(|_, _| Reply::Return(Value::Null));
    run("(globalThis as any).leak = 1; return 0;", &[], &mut host);
    let out = run("return typeof (globalThis as any).leak;", &[], &mut host);
    assert_eq!(out.ending, Ending::Returned(json!("undefined")));
}

#[test]
fn time_limit_interrupts_a_busy_loop_but_not_time_spent_in_host_calls() {
    let limits = Limits {
        time: Duration::from_millis(200),
        ..Limits::default()
    };
    let mut host = recorder(|_, _| Reply::Return(Value::Null));
    let started = Instant::now();
    let out = run_ts(&QuickJs, "while (true) {}", &[], &mut host, &limits);
    assert_eq!(
        out.ending,
        Ending::Threw(ScriptError::new(
            "TimeLimit",
            "script exceeded its time limit"
        ))
    );
    assert!(started.elapsed() < Duration::from_secs(3));

    let mut slow = recorder(|_, _| {
        std::thread::sleep(Duration::from_millis(150));
        Reply::Return(Value::Null)
    });
    let out = run_ts(
        &QuickJs,
        "for (let i = 0; i < 3; i++) await sleep(150); return 'ok';",
        &["sleep"],
        &mut slow,
        &limits,
    );
    assert_eq!(out.ending, Ending::Returned(json!("ok")));
}

#[test]
fn memory_limit_fails_the_script_not_the_process() {
    let limits = Limits {
        memory_bytes: 16 << 20,
        ..Limits::default()
    };
    let mut host = recorder(|_, _| Reply::Return(Value::Null));
    let out = run_ts(
        &QuickJs,
        "const a = []; while (true) a.push('x'.repeat(1024));",
        &[],
        &mut host,
        &limits,
    );
    assert!(matches!(out.ending, Ending::Threw(_)), "{:?}", out.ending);
}

#[test]
fn errors_come_back_as_data() {
    let mut host = recorder(|_, _| Reply::Return(Value::Null));
    let thrown = run("throw new TypeError('bad');", &[], &mut host);
    assert_eq!(
        thrown.ending,
        Ending::Threw(ScriptError::new("TypeError", "bad"))
    );
    let syntax = run("const = ;", &[], &mut host);
    assert!(
        matches!(&syntax.ending, Ending::Threw(e) if e.name == "SyntaxError"),
        "{:?}",
        syntax.ending
    );
    let stalled = run("await new Promise(() => {});", &[], &mut host);
    assert!(
        matches!(&stalled.ending, Ending::Threw(e) if e.name == "Stalled"),
        "{:?}",
        stalled.ending
    );
}

#[test]
fn return_values_are_json_and_console_is_captured() {
    let mut host = recorder(|_, _| Reply::Return(Value::Null));
    let out = run(
        "console.log('a', 1, { b: 2 }); console.error('c');",
        &[],
        &mut host,
    );
    assert_eq!(out.ending, Ending::Returned(Value::Null));
    assert_eq!(out.console, ["a 1 {\"b\":2}", "c"]);
}
