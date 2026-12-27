//! What a bridge that runs costs right now, without starting it anew: frames a second, their size,
//! the CPU time of each thread, and memory. Linux only; it reads `/proc` and touches nothing.
//!
//!     cargo run --release -p theseus-tui --example pulse -- $(pgrep -x theseus) --secs 10
//!
//! A frame that changed nothing is not sent, and a large one may take more than one write, so the
//! writes of the thread that sends them are close to the frames, not the same.

mod proc;

use std::time::{Duration, Instant};
use std::{env, thread};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (mut pids, mut secs) = (Vec::new(), 5.0);
    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--secs" => secs = args.next().ok_or("--secs 5")?.parse()?,
            pid => pids.push(pid.parse::<u32>()?),
        }
    }
    if pids.is_empty() {
        return Err("name the process first, such as $(pgrep -x theseus)".into());
    }
    let from = Instant::now();
    // of many some may have ended since they were named
    let looks = pids.iter().map(|pid| (*pid, proc::threads(*pid)));
    let before: Vec<_> = looks.filter_map(|(pid, t)| Some((pid, t.ok()?))).collect();
    if before.is_empty() {
        return Err("no such process".into());
    }
    thread::sleep(Duration::from_secs_f64(secs));
    for (pid, before) in &before {
        let Ok(after) = proc::threads(*pid) else {
            println!("{pid} ended meanwhile");
            continue;
        };
        let all = proc::between(before, &after);
        let ms = from.elapsed().as_secs_f64() * 1000.0;
        let cpu: f64 = all.iter().map(|t| t.cpu).sum();
        println!("{pid} · CPU {:.2}% of a core", cpu / ms * 100.0);
        println!("  threads  {}", proc::busiest(&all, ms));
        if let Some(screen) = all.iter().find(|t| t.name.ends_with("screen")) {
            println!(
                "  frames   {:.1}/s · {} bytes each · {:.1} KB/s",
                screen.writes as f64 / ms * 1000.0,
                screen.bytes.checked_div(screen.writes).unwrap_or(0),
                screen.bytes as f64 / ms * 1000.0 / 1024.0
            );
        }
        println!("  memory   {}", proc::memory(*pid)?);
    }
    Ok(())
}
