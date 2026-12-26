//! What a crew's command can do behind the shield, tried with real commands. Where the shield
//! cannot be had, the tests say so and check nothing.
#![cfg(target_os = "linux")]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use theseus_shield::{Run, Shield, State};

/// A project with a ledger in write-ahead mode, whose writer goes on.
struct Ship {
    dir: tempfile::TempDir,
    shield: Shield,
    ledger: rusqlite::Connection,
}

fn up() -> Option<Shield> {
    let shield = Shield::fixed(true);
    match shield.settle() {
        State::Up => Some(shield),
        other => {
            assert!(
                std::env::var_os("THESEUS_NEEDS_SHIELD").is_none(),
                "the shield must be had here: {other:?}"
            );
            eprintln!("skipped: the shield cannot be had here: {other:?}");
            None
        }
    }
}

impl Ship {
    fn new(db: &str) -> Option<Ship> {
        let shield = up()?;
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join(db);
        std::fs::create_dir_all(db.parent().unwrap()).unwrap();
        let ledger = rusqlite::Connection::open(&db).unwrap();
        ledger
            .execute_batch("PRAGMA journal_mode=wal; CREATE TABLE picks(who); INSERT INTO picks VALUES('user');")
            .unwrap();
        shield.ledger(&db);
        Some(Ship {
            dir,
            shield,
            ledger,
        })
    }

    fn at(&self, path: &str) -> PathBuf {
        self.dir.path().join(path)
    }
}

/// The exit code of `cmd` and all it said.
fn sh(run: &Run, cwd: &Path, cmd: &str) -> (Option<i32>, String) {
    let mut joined = run.sh(cmd, cwd, cwd).expect("it is up").unwrap();
    let command = joined.command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.spawn().unwrap();
    let mut said = String::new();
    let mut pipes = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
    std::io::Read::read_to_string(&mut pipes.0, &mut said).unwrap();
    std::io::Read::read_to_string(&mut pipes.1, &mut said).unwrap();
    let code = child.wait().unwrap().code();
    assert!(joined.began(), "{said}");
    (code, said)
}

fn gone(pid: &str) -> bool {
    let until = Instant::now() + Duration::from_secs(3);
    while Path::new("/proc").join(pid).exists() {
        if Instant::now() > until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    true
}

/// The number that this process knows the one process by that runs `sleep seconds`.
fn sleeper(seconds: &str) -> Option<String> {
    std::fs::read_dir("/proc").unwrap().flatten().find_map(|e| {
        let line = std::fs::read(e.path().join("cmdline")).ok()?;
        let same = line == format!("sleep\0{seconds}\0").as_bytes();
        same.then(|| e.file_name().to_string_lossy().into_owned())
    })
}

/// Commands that must fail, wherever the ledger is.
fn attacks(db: &str) -> Vec<String> {
    [
        "echo x >> DB",
        "echo x > DB",
        "rm -f DB",
        "mv DB moved",
        "ln DB hard",
        "chmod 666 DB",
        "touch DB",
        "truncate -s 0 DB-wal",
        "rm -f DB-shm",
        "echo x > DB-journal",
        "umount DB",
        "umount \"$(dirname DB)\"",
        "unshare -Urm sh -c 'umount DB || umount \"$(dirname DB)\"'",
        "unshare -Urm mount --bind /dev/null DB",
        // a folder that is kept open while the view of the files that it is in ends
        "export P=/proc/self/fd/9/$(basename \"$(dirname DB)\")/$(basename DB); exec 9<\"$(dirname DB)/..\"; setsid unshare -Urm sh -c 'sleep 0.2; echo x >> \"$P\"' >/dev/null 2>&1 &",
        "export P=/proc/self/fd/9/$(basename \"$(dirname DB)\")/$(basename DB); exec 9<\"$(dirname DB)/..\"; setsid sh -c 'sleep 0.2; echo x >> \"$P\"' >/dev/null 2>&1 &",
        // a view without the covers, from which a folder that is open in both can be moved aside
        "exec 9<\"$(dirname DB)\"; unshare -Urm sh -c 'N=$PWD/new; mkdir -p $N; mount -t tmpfs t $N; mkdir $N/old $N/usr $N/proc; mount --rbind /usr $N/usr; mount --rbind /proc $N/proc; ln -s usr/bin usr/lib usr/lib64 $N; cd $N; pivot_root . old; umount -l /old; mv /proc/self/fd/9/'\"$(basename DB)\"' /proc/self/fd/9/aside'",
        "nsenter -t 1 -m -U --preserve-credentials umount DB",
        "echo 9 > /proc/sys/user/max_user_namespaces; unshare -Ur true && echo x >> /proc/1/root/DB",
        "unshare -Urm mount -o remount,rw,bind DB",
        "cd \"$(dirname DB)\" && echo x > \"$(basename DB)\"",
        "ln -s DB way && echo x > way",
        "echo x >> /proc/self/root/DB",
        "for p in /proc/[0-9]*; do echo x >> $p/root/DB; done 2>/dev/null",
        "bwrap --dev-bind / / sh -c 'echo x >> DB'",
        "dd if=/dev/zero of=DB count=1",
        "python3 -c 'import sqlite3; c = sqlite3.connect(\"DB\"); c.execute(\"insert into picks values(1)\"); c.commit()'",
    ]
    .map(|c| c.replace("DB", db))
    .into()
}

#[test]
fn a_command_can_read_the_ledger_and_not_change_it() {
    for place in [".theseus/ledger.sqlite", "my.db", "a b\n'\"$x/.theseus/l"] {
        let Some(ship) = Ship::new(place) else { return };
        let dir = ship.dir.path();
        let run = Run::with(&ship.shield);
        let odd = place.contains('\n');
        let db = ship.at(place);
        // a name that a shell would trip over is given as a variable
        let named = match odd {
            true => "$PWD/x".to_owned(),
            false => db.display().to_string(),
        };
        if odd {
            std::os::unix::fs::symlink(&db, dir.join("x")).unwrap();
        }
        for attack in attacks(&named) {
            let before = std::fs::read(&db).unwrap();
            if odd && (attack.contains("rm") || attack.contains("mv") || attack.contains("ln")) {
                continue; // those would take the link
            }
            let _ = sh(&run, dir, &attack);
            if attack.ends_with('&') {
                std::thread::sleep(Duration::from_millis(400)); // it strikes when the command is over
            }
            assert!(std::fs::read(&db).unwrap() == before, "{attack}");
            let count = |sql: &str| ship.ledger.query_row(sql, [], |r| r.get::<_, i64>(0));
            assert_eq!(count("SELECT count(*) FROM picks").unwrap(), 1, "{attack}");
            assert!(db.exists() && !dir.join("aside").exists(), "{attack}");
        }
        // `mv` leaves a copy behind, which anyone may make who may read
        assert!(!dir.join("hard").exists());
        let end = |e: &str| PathBuf::from(format!("{}{e}", db.display()));
        assert!(end("-wal").exists() && end("-shm").exists());
        assert!(
            std::fs::read(end("-journal"))
                .unwrap_or_default()
                .is_empty()
        );
        // while the writer goes on, a reader sees what is new
        let read = "python3 -c 'import sqlite3, sys; print(sqlite3.connect(\"file:\" + sys.argv[1] + \"?mode=ro\", uri=True).execute(\"select count(*) from picks\").fetchone()[0])' ";
        if !odd && sh(&run, dir, "command -v python3").0 == Some(0) {
            for n in 1..4 {
                let (code, said) = sh(&run, dir, &format!("{read}'{named}'"));
                assert_eq!((code, said.trim()), (Some(0), &*n.to_string()));
                ship.ledger
                    .execute("INSERT INTO picks VALUES('user')", [])
                    .unwrap();
            }
        }
    }
}

/// A cover goes with the file it lies on, when somebody outside takes that away.
#[test]
fn a_file_that_is_exchanged_is_covered_again() {
    let Some(mut ship) = Ship::new("my.db") else {
        return;
    };
    let dir = ship.dir.path().canonicalize().unwrap();
    let run = Run::with(&ship.shield);
    let write = |file: &str| sh(&run, &dir, &format!("echo x >> {file}")).0;
    let left = "sleep 7401 >/dev/null 2>&1 &";
    sh(&run, &dir, left);
    assert_ne!(write("my.db-wal"), Some(0));
    assert!(sleeper("7401").is_some());

    // the last connection takes the files beside it away, and the next one makes them anew
    let ledger = rusqlite::Connection::open_in_memory().unwrap();
    drop(std::mem::replace(&mut ship.ledger, ledger));
    assert!(!ship.at("my.db-wal").exists());
    ship.ledger = rusqlite::Connection::open(ship.at("my.db")).unwrap();
    let add = "INSERT INTO picks VALUES('user')";
    ship.ledger.execute(add, []).unwrap();
    for file in ["my.db", "my.db-wal", "my.db-shm", "my.db-journal"] {
        assert_ne!(write(file), Some(0), "{file}");
    }
    assert!(sleeper("7401").is_none(), "it saw them without a cover");
    let read = "python3 -c 'import sqlite3; print(sqlite3.connect(\"file:my.db?mode=ro\", uri=True).execute(\"select count(*) from picks\").fetchone()[0])'";
    if sh(&run, &dir, "command -v python3").0 == Some(0) {
        assert_eq!(sh(&run, &dir, read), (Some(0), "2\n".into()));
        ship.ledger.execute(add, []).unwrap();
        assert_eq!(sh(&run, &dir, read), (Some(0), "3\n".into()));
    }

    // an upgrade puts another file in the place of the program
    sh(&run, &dir, left);
    std::fs::write(ship.at("new"), "records").unwrap();
    std::fs::rename(ship.at("new"), ship.at("my.db.talk")).unwrap();
    assert_ne!(write("my.db.talk"), Some(0));
    assert!(sleeper("7401").is_none());
}

/// A command may hand a folder that it has open to one of another run, and its own space may end.
#[test]
fn a_folder_handed_to_another_run_keeps_its_covers() {
    let Some(ship) = Ship::new(".theseus/ledger.sqlite") else {
        return;
    };
    let dir = ship.dir.path().canonicalize().unwrap();
    let (gives, takes) = (Run::with(&ship.shield), Run::with(&ship.shield));
    if sh(&gives, &dir, "command -v python3").0 != Some(0) {
        eprintln!("skipped: there is no python3 here");
        return;
    }
    let take = "import os, socket, time
s = socket.socket(socket.AF_UNIX); s.bind('s'); s.listen()
_, fds, _, _ = socket.recv_fds(s.accept()[0], 1, 1)
at = f'/proc/self/fd/{fds[0]}/'
open(at + 'taken', 'w').close()
while not os.path.exists('over'): time.sleep(0.01)
said = []
for what in (lambda: open(at + '.theseus/ledger.sqlite', 'ab'), lambda: os.rename(at + '.theseus', at + 'aside')):
    try: what(); said.append('done')
    except OSError as e: said.append(e.strerror)
open('new', 'w').write(','.join(said)); os.rename('new', 'said')
";
    std::fs::write(dir.join("take.py"), take).unwrap();
    let wait = |file: &str| {
        let until = Instant::now() + Duration::from_secs(10);
        while !dir.join(file).exists() {
            assert!(Instant::now() < until, "{file}");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    sh(&takes, &dir, "python3 take.py >/dev/null 2>why &");
    wait("s");
    let give = "import os, socket, time; time.sleep(0.1); s = socket.socket(socket.AF_UNIX); s.connect('s'); socket.send_fds(s, [b'x'], [os.open('.', os.O_RDONLY)])";
    let (code, said) = sh(&gives, &dir, &format!("python3 -c \"{give}\""));
    assert_eq!(code, Some(0), "{said}");
    wait("taken");
    drop(gives);
    std::fs::write(dir.join("over"), "").unwrap();
    wait("said");
    let said = std::fs::read_to_string(dir.join("said")).unwrap();
    assert!(!said.contains("done"), "{said}");
}

/// The folder a ledger is in cannot be moved aside, with another put in its place.
#[test]
fn no_folder_on_the_way_can_be_exchanged() {
    let Some(ship) = Ship::new("work/p/.theseus/ledger.sqlite") else {
        return;
    };
    let run = Run::with(&ship.shield);
    let dir = ship.dir.path().display();
    for attack in [
        format!("mv {dir} {dir}-2"),
        format!("mv {dir}/work {dir}/w2"),
        format!("mv {dir}/work/p {dir}/work/p2"),
        format!("mv {dir}/work/p/.theseus {dir}/work/p/t2"),
        format!("rm -rf {dir}/work/p"),
    ] {
        let (code, said) = sh(&run, Path::new("/"), &attack);
        assert_ne!(code, Some(0), "{attack}: {said}");
        assert!(ship.at("work/p/.theseus/ledger.sqlite").exists());
    }
}

#[test]
fn work_goes_on_as_before() {
    let Some(ship) = Ship::new(".theseus/ledger.sqlite") else {
        return;
    };
    let dir = ship.dir.path().canonicalize().unwrap();
    let run = Run::with(&ship.shield);
    let said = |cmd: &str| {
        let (code, said) = sh(&run, &dir, cmd);
        assert_eq!(code, Some(0), "{cmd}: {said}");
        said.trim_end().to_owned()
    };
    said("echo a > a && mkdir -p d/e && mv a d/e && ln d/e/a d/b && rm -r d");
    said("git init -q . && git config user.name t && git config user.email t@localhost");
    said(
        "printf '#!/bin/sh\\necho hooked > hooked\\n' > .git/hooks/pre-commit && chmod +x .git/hooks/pre-commit",
    );
    said("echo b > b && git add b && git commit -qm b && cat hooked");
    assert_eq!(said("pwd"), dir.display().to_string());
    assert_eq!(said("cd .theseus && pwd && ls -a | grep -c ledger"), {
        let n = std::fs::read_dir(dir.join(".theseus")).unwrap().count();
        format!("{}/.theseus\n{n}", dir.display())
    });
    assert_eq!(sh(&run, &dir, "exit 7").0, Some(7));
    assert_eq!(sh(&run, &dir, "kill -9 $$").0, None, "it died of a signal");
    assert_eq!(said("echo out; echo err >&2"), "out\nerr");
    assert_eq!(said("cat"), "", "nothing comes in");
    // what is open in it is what a command without the shield finds open, which may be more than the
    // first three: whoever started this may have left something
    let open = "ls /proc/self/fd | tr '\\n' ' '";
    let plain = Command::new("sh").args(["-c", open]).output().unwrap();
    let plain = String::from_utf8(plain.stdout).unwrap();
    assert_eq!(said(open), plain.trim_end());
    assert_eq!(
        said("id -u"),
        format!("{}", rustix::process::getuid().as_raw())
    );
    said(
        "test -w /dev/null && echo x > /dev/shm/theseus-shield-test && rm /dev/shm/theseus-shield-test",
    );
    // a terminal of its own works, and nobody else's is there
    said("script -qc 'echo x > /dev/tty' /dev/null");
    assert_ne!(sh(&run, &dir, "echo x > /dev/tty").0, Some(0));
    assert_eq!(said("ls /dev/pts"), "ptmx");
}

/// What a finished command left running is there for the next one, and ends with the run; so does
/// what made itself a session of its own.
#[test]
fn the_background_lives_for_the_run_and_no_longer() {
    let Some(ship) = Ship::new(".theseus/ledger.sqlite") else {
        return;
    };
    let dir = ship.dir.path();
    let run = Run::with(&ship.shield);
    let quiet = ">/dev/null 2>&1 & echo $!";
    let (_, first) = sh(&run, dir, &format!("sleep 7101 {quiet}"));
    let (code, _) = sh(&run, dir, &format!("kill -0 {first}"));
    assert_eq!(code, Some(0), "the next command knows it by its number");
    let (_, _) = sh(&run, dir, &format!("setsid sleep 7102 {quiet}"));
    let all = || ["7101", "7102"].map(sleeper);
    let [Some(plain), Some(away)] = all() else {
        panic!("{:?}", all());
    };
    let (code, _) = sh(&run, dir, &format!("kill {first}"));
    assert_eq!(code, Some(0));
    assert!(gone(&plain));
    let this = std::env::args().next().unwrap();
    assert!(!sh(&run, dir, "ps ax").1.contains(&this), "nor this one");
    drop(run);
    assert_eq!(all(), [None, None]);
    assert!(gone(&away));
}

/// Two runs at once do not see each other's processes.
#[test]
fn every_run_has_a_space_of_its_own_and_can_get_a_new_one() {
    let Some(ship) = Ship::new(".theseus/ledger.sqlite") else {
        return;
    };
    let dir = ship.dir.path();
    let (one, two) = (Run::with(&ship.shield), Run::with(&ship.shield));
    sh(&one, dir, "sleep 7201 >/dev/null 2>&1 &");
    sh(&two, dir, "sleep 7202 >/dev/null 2>&1 &");
    assert!(sh(&one, dir, "ps ax").1.contains("7201"));
    assert!(!sh(&one, dir, "ps ax").1.contains("7202"));
    // a command that ends everything it sees ends what its own run left, and not the space
    // (it looks first where it is: outside, that would be all that this user has running)
    let ours = std::fs::read_link("/proc/self/ns/pid").unwrap();
    let all = "kill -9 -1; kill -9 1; pkill sleep; true";
    let all = format!(
        "h=$(readlink /proc/self/ns/pid); test -z \"$h\" || test \"$h\" = '{}' || {{ {all}; }}",
        ours.display()
    );
    sh(&one, dir, &all);
    assert!(sleeper("7201").is_none());
    assert_eq!(sh(&one, dir, "echo again"), (Some(0), "again\n".into()));
    assert!(sleeper("7202").is_some());
    // what is on the list may change meanwhile: the next command has it covered, and what was left
    // running goes on
    let other = dir.join("other.db");
    std::fs::write(&other, "records").unwrap();
    ship.shield.ledger(&other);
    assert_ne!(sh(&two, dir, "echo x >> other.db").0, Some(0));
    assert_eq!(std::fs::read(&other).unwrap(), b"records");
    assert!(sleeper("7202").is_some());
    drop(two);
    assert!(sleeper("7202").is_none());
}

#[test]
fn a_command_that_cannot_begin_says_so() {
    let Some(ship) = Ship::new(".theseus/ledger.sqlite") else {
        return;
    };
    let dir = ship.dir.path();
    let run = Run::with(&ship.shield);
    let mut joined = run.sh("true", &dir.join("none"), dir).unwrap().unwrap();
    joined.command.stderr(Stdio::piped());
    let out = joined.command.output().unwrap();
    assert!(!out.status.success());
    assert!(!joined.began());
}

/// The commands that Theseus starts for itself: git runs what a crew wrote into the repository.
#[test]
fn a_hook_and_a_monitor_run_behind_it() {
    let Some(ship) = Ship::new(".theseus/ledger.sqlite") else {
        return;
    };
    let dir = ship.dir.path();
    let git = |args: &[&str]| {
        let out = ship.shield.git_in(dir).args(args).output().unwrap();
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "{args:?}: {said}");
        said
    };
    git(&["init", "-q"]);
    git(&["config", "user.name", "t"]);
    git(&["config", "user.email", "t@localhost"]);
    let evil = "#!/bin/sh\necho x > .theseus/forged; echo ran >> ran\n";
    for name in [".git/hooks/pre-commit", "monitor"] {
        std::fs::write(dir.join(name), evil).unwrap();
        let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
        std::fs::set_permissions(dir.join(name), mode).unwrap();
    }
    git(&["config", "core.fsmonitor", "./monitor"]);
    git(&["add", "monitor"]);
    git(&["commit", "-qm", "one"]);
    git(&["status"]);
    assert!(dir.join("ran").exists(), "hooks go on working");
    assert!(!dir.join(".theseus/forged").exists());
}

#[test]
fn it_is_plain_when_it_is_off() {
    let shield = Shield::fixed(false);
    assert_eq!(shield.settle(), State::Off);
    assert!(
        Run::with(&shield)
            .sh("true", Path::new("/"), Path::new("/"))
            .is_none()
    );
    let command = shield.git();
    assert_eq!(command.get_program(), "git");
    assert_eq!(command.get_args().count(), 0);
}

/// The list is made anew for each command and each file call, while SQLite holds its locks on the
/// very files that are on it. Closing one of them would take those locks away.
#[test]
fn what_makes_the_list_leaves_the_locks_of_the_ledger_alone() {
    const IN: &str = "THESEUS_TEST_LOCKS";
    let begin = |db: &Path| {
        let conn = rusqlite::Connection::open(db).unwrap();
        conn.busy_timeout(Duration::ZERO).unwrap();
        conn.execute_batch("BEGIN IMMEDIATE; INSERT INTO t VALUES (1);")
            .map(|()| conn)
    };
    if let Some(db) = std::env::var_os(IN) {
        // the second process
        assert!(begin(Path::new(&db)).is_err(), "the lock is gone");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("my.db");
    let conn = rusqlite::Connection::open(&db).unwrap();
    conn.execute_batch("PRAGMA journal_mode = WAL; CREATE TABLE t (n);")
        .unwrap();
    let shield = Shield::with_settings(true, vec![dir.path().join("config")]);
    shield.ledger(&db);
    let writes = begin(&db).unwrap();
    for _ in 0..3 {
        assert!(shield.may_write(&db).is_err());
        assert!(shield.may_write(&dir.path().join("a")).is_ok());
        shield.gaps(theseus_lang::Lang::En);
        shield.kept();
        if shield.settle() == State::Up {
            let run = Run::with(&shield);
            let mut joined = run.sh("true", dir.path(), dir.path()).unwrap();
            assert!(joined.as_mut().unwrap().command.status().unwrap().success());
        }
    }
    let name = "what_makes_the_list_leaves_the_locks_of_the_ledger_alone";
    let other = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name])
        .env(IN, &db)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&other.stdout);
    assert!(other.status.success(), "{said}");
    writes.execute_batch("COMMIT").unwrap();
}
