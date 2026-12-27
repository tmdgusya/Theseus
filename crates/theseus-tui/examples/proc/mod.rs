//! What Linux tells of a process: the CPU time and the writes of each thread, and its memory.

use std::collections::BTreeMap;
use std::fs;
use std::io;

/// Of one thread so far.
#[derive(Clone, Default)]
pub struct Thread {
    pub name: String,
    /// CPU time, in ms.
    pub cpu: f64,
    pub writes: u64,
    pub bytes: u64,
}

/// The number after `name` in a file of lines such as `VmRSS:  12 kB`.
fn after(text: &str, name: &str) -> u64 {
    let line = text.lines().find_map(|l| l.strip_prefix(name));
    let number = line.and_then(|l| l.split_whitespace().next());
    number.and_then(|n| n.parse().ok()).unwrap_or(0)
}

/// The threads of `pid` by their ids. One that ends meanwhile is left out.
pub fn threads(pid: u32) -> io::Result<BTreeMap<String, Thread>> {
    let mut all = BTreeMap::new();
    for at in fs::read_dir(format!("/proc/{pid}/task"))? {
        let at = at?.path();
        let read = |name| fs::read_to_string(at.join(name)).unwrap_or_default();
        // nanoseconds, where `stat` counts in hundredths of a second
        let ran = read("schedstat");
        let ran = ran.split(' ').next().and_then(|n| n.parse::<f64>().ok());
        let Some(ran) = ran else { continue };
        let io = read("io");
        let id = at.file_name().unwrap_or_default();
        let thread = Thread {
            name: read("comm").trim().to_owned(),
            cpu: ran / 1e6,
            writes: after(&io, "syscw:"),
            bytes: after(&io, "wchar:"),
        };
        all.insert(id.to_string_lossy().into_owned(), thread);
    }
    Ok(all)
}

/// What each thread did between two looks, the busiest first; those of one name are one.
pub fn between(before: &BTreeMap<String, Thread>, after: &BTreeMap<String, Thread>) -> Vec<Thread> {
    let mut names: BTreeMap<&str, Thread> = BTreeMap::new();
    for (id, now) in after {
        let then = before.get(id).cloned().unwrap_or_default();
        let sum = names.entry(&now.name).or_default();
        sum.name.clone_from(&now.name);
        sum.cpu += now.cpu - then.cpu;
        sum.writes += now.writes - then.writes;
        sum.bytes += now.bytes - then.bytes;
    }
    let mut all: Vec<Thread> = names.into_values().collect();
    all.sort_by(|a, b| b.cpu.total_cmp(&a.cpu));
    all
}

/// The busiest threads, in percent of one core over `ms`.
pub fn busiest(all: &[Thread], ms: f64) -> String {
    let some = all.iter().filter(|t| t.cpu / ms >= 0.0005).take(6);
    let some = some.map(|t| format!("{} {:.2}%", t.name, t.cpu / ms * 100.0));
    some.collect::<Vec<_>>().join(" · ")
}

/// The memory of `pid`: all, what of it is its own data, and the most it ever had.
pub fn memory(pid: u32) -> io::Result<String> {
    let status = fs::read_to_string(format!("/proc/{pid}/status"))?;
    let mb = |name| after(&status, name) as f64 / 1024.0;
    Ok(format!(
        "{:.1} MB, {:.1} of it data · {:.1} at most",
        mb("VmRSS:"),
        mb("RssAnon:"),
        mb("VmHWM:")
    ))
}
