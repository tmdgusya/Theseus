---
type: Decision
title: A shield around what is Theseus's own
description: Commands of a crew keep the user's rights everywhere except over Theseus's own records, settings and keys. Built as an option that is off until the user turns it on.
status: draft
tags: [execution, permissions, sandbox, yolo]
generated: {by: "claude-code/opus-5.6", at: "2026-12-26T01:30:00Z"}
theseus:
  rationale: >
    Rules, picks and stops hold because the Ledger says that the user made them. A crew's command runs with the
    user's rights, so it can write that record itself. Closing this one gap costs the work nothing; a sandbox
    around the work itself would.
  alternatives:
    - No sandbox (the build today) — a command can forge a pick, open the next session in yolo, or read the sign-ins
    - Only the project folder may be written — safer for the rest of the computer, but breaks package caches, toolchains and installs, which is why the user chose YOLO
    - Containers — strong, but heavy, and the work no longer sees the user's own tools
    - Landlock — allows folders but cannot take one out of an allowed folder, and `.theseus/` lies inside the project
    - Signing each pick — the key would lie where a command with the user's rights can read it
  relations:
    - {rel: embodies, to: ../philosophy/charter.md}
    - {rel: derived_from, to: 2026-12-19-yolo-execution.md}
---

# A shield around what is Theseus's own

The user decided on 2026-12-26: build it, leave it **off**, and decide about the default after trying it. So [the execution environment is YOLO](2026-12-19-yolo-execution.md) and [Article 6](../philosophy/charter.md) stand unchanged: without the user's own choice there is no sandbox.

## What it is for

Two things are often called a sandbox. They are separate choices.

| | Protects | Costs the work |
|---|---|---|
| **Shield** | Theseus's Ledger, settings, sign-ins and program from the crews | `sudo`, the user's session services, and sandboxes inside the shield ([below](#what-it-costs-the-work)) |
| **Fence** (left out) | The rest of the computer from the crews | Caches, toolchains, installs, network |

With the shield, YOLO stays: no question, no approval, and files, builds, network and pushes as before. What changes is that "only the user decides" is true against a command too, not only against accidents.

## What a crew can do

Each row is a test that runs real commands, with the shield off and on (`crates/theseus-host/tests/shield.rs`).

| | Off, as before | Shielded |
|---|---|---|
| Read the Ledger (`theseus why`, `theseus log`) | yes | yes |
| Write, delete, move or hard-link the Ledger | yes | no |
| Change `~/.config/theseus/`, such as the mode of the next session | yes | no |
| Read the stored sign-ins | yes | no |
| Replace the `theseus` program | yes | no |
| Write project files, commit, write in the home folder, use the network | yes | yes |
| Leave a process running after its run with `setsid` | yes | no |
| Start a program through the user's service manager | yes | no |
| Gain rights through a program such as `sudo` | yes | no |

## How

1. **Commands.** On Linux, the commands of one run share a space that `bwrap` (bubblewrap) makes when the first of them needs it: the whole file system as it is, with `.theseus/`, the settings folder and the running program's file read-only, the sign-ins absent, and processes of its own. The doors to the user's session are shut: the runtime folder (`/run/user/<id>`), the folders of tmux, zellij and screen, every socket that the environment names, the user's terminals, and the devices that can type. A command joins the space with `nsenter`. When the run ends, or Theseus does in whatever way, the system ends all that is in the space.
2. **Two `bwrap`, one in the other.** The first lays the covers. The second copies them into another space of users and then allows no further one. With one alone a command could take the covers off, in two ways ([below](#what-the-first-design-had-wrong)).
3. **File calls.** `fs.write` and `fs.edit` run inside Theseus, not in a command. They refuse the same paths, compared after links are followed, and `fs.read` refuses the sign-ins. With the shield or without it, no file call opens the Ledger ([why](../architecture/harness-engine.md#what-work-changed)).
4. **Theseus's own `git`.** A crew can write `.git/hooks` and `.git/config`, and Theseus runs `git` when it commits a page. Such a hook would run outside the shield. So Theseus's own `git` runs behind it too, wherever it runs, and so do the gates of [self-improvement](../architecture/self-improvement.md). Commit hooks go on working.
5. **One list.** What is protected is named in one place (`crates/theseus-shield/src/kept.rs`), and all of these use it: the Ledger wherever `--db` puts it, with the files SQLite and Theseus keep beside it; the settings under `XDG_CONFIG_HOME` and `~/.config`; the sign-ins; the program; the ship that is in no project. What is not there yet is made first, empty, because what is not there cannot be covered. A folder on the way to one of these cannot be moved aside.
6. **macOS and others.** Only the file calls are checked. Turning the shield on there says that commands are not shielded. `sandbox-exec` could express "everything but these paths", but it is marked deprecated, and nobody tried it on a Mac.

**Where it cannot be had.** This matters only once the user turned it on. Some systems have no `bwrap`, or forbid the user namespaces it needs. Ubuntu 24.04 does, and Ubuntu 26.04 lets `bwrap` make one and not the second inside it. Only the user can allow it: Theseus names the command, and the [reference](../../docs/reference.md#the-shield) has a way that lasts. From what root runs nothing can be kept, so it cannot be had where Theseus runs as root. Theseus tries it by running it, on a thread of its own, when it opens or when the shield is turned on. The trial attempts what must fail, and the shield counts as up only if it did. What did not fail is named to the user. If it is not up, work goes on without, the bridge says so once with the way to get it, and the box does not say `shield`. A shield that was up and cannot be raised over one command is another matter: that command does not run, and the crew is told why.

**On record.** For each `sh`, the Ledger keeps whether it ran behind the shield, and if not though it was wanted, why (`command_shields`, schema v28). It keeps each turning on and off that was said in the bridge too (`shield_turns`). `theseus why` and the page of a piece of work tell it. Each command counts by how it ran itself, so a run that goes on for hours while the setting changes says how many were shielded, and work that goes on after a limit counts its own and not those before it.

**Choosing.** Off by default. `[crew] shield = true` in the user's own configuration turns it on, or saying so and picking, or `/shield on`. All three write that one file. A project's file can neither turn it on nor off, and a command behind the shield cannot write the user's. A change holds for each command that begins after it, in every window, also for crews that are out. A command that is running goes on as it began.

**Off is off.** Without the setting there is no trial, no further process, no message and no row in the Ledger.

## What it costs the work

- `sudo`, and every program that takes on another user's rights when it starts, such as `crontab` and Podman without root.
- A sandbox inside the shield: Chrome's own (it runs with `--no-sandbox`), `bwrap`, Flatpak. No command may make a user namespace, because one that may can make itself a view without the covers. A filter of system calls could forbid only that and let the rest be; it would be code of our own at the lowest level, so it is left out until somebody misses it.
- What asks the session: `systemctl --user`, the keyring (and `gh`, where its token is kept there), notifications, a passphrase for gpg. The ssh agent stays open, and so does Docker.
- A terminal: a command has none, not even `/dev/tty`. It had the bridge's before.
- `ps` shows only the run's processes, files of root look like nobody's, and a move between a folder on the way to the Ledger and another becomes a copy.
- Time: about 7 ms for each command (median of 60: 10 ms instead of 3, in a debug build), and about 10 ms more for the first of a run.

## What was measured

On 2026-12-26, on Linux 7.3 with bubblewrap 0.13.1 and util-linux 2.42:

- **The table above**, row by row, off and on, and some thirty direct attacks on the Ledger, one of them from a second run that was handed an open folder, and one by a command that waited for the Ledger to close.
- **Reading while Theseus writes:** a reader inside sees each new row, also when the `-wal` file was removed and made anew.
- **Endings:** a time limit, a stop, the end of the run and killing Theseus with `kill -9` all end what runs behind the shield, a `setsid` process too. What a finished command left in the background lives on for the run. Exit codes, signals, both outputs, the folder it runs in and the list of changed files are as without the shield.
- **Theseus's own git:** hooks and `core.fsmonitor` run and reach no Ledger; one that hangs is ended, and leaves no `index.lock`.
- **Theseus's own test suite** for the binary passed as a whole with the shield on for every command.
- **A real build:** Theseus built itself from an empty target folder in one shielded `sh`, with the user's toolchain and crate cache, in just under three minutes with two jobs.
- **Older versions:** the tests of the shield pass with bubblewrap 0.6.1, 0.8.0 and 0.9.0 too, built from source here, but for the one about a missing `bwrap`, which cannot be tried that way.
- **`theseus` inside a command:** `why`, `log`, `petitions`, `budget` and the other commands that only read work. `exec` says that the Ledger is read-only there and that the shield is why; with `--db` and a Ledger of its own it works, and says that it can raise no second shield.

- **Ubuntu 22.04, 24.04 and 26.04**, on GitHub's runners: the tests of the shield pass on 22.04 as it is, and on the other two once the user allows it, in either way that the reference names. Before that Theseus says what to do, and the command it names was tried on both. CI runs the tests on 24.04 and fails if the shield cannot be had there.

Not tried: Debian, Fedora, WSL and macOS themselves, and Ubuntu as it is installed on a desktop.

## What the first design had wrong

- **Read-only mounts alone do not hold.** The first build started each command through one `bwrap`. A command then kept a folder open, let its view of the files end, and found `.theseus/` writable through that folder: the covers of a view fall off when it ends. A second one made itself a new view without the covers and moved `.theseus/` aside from there. Both are tests now. They succeeded against that build and fail against this one.
- **`--die-with-parent` is a trap.** It follows the thread that started the command, not the process, and it would end what a finished command had left running. Instead a shell waits on a pipe from Theseus, which the system closes however Theseus ends.
- **Whoever opens a Ledger file and closes it breaks the Ledger.** That drops every lock SQLite holds on it in this process. To cover the files beside a Ledger they are made without being opened.
- **A cover goes with the file it lies on.** When something outside takes that file away, as SQLite does with the files beside a Ledger and an upgrade with the program, the new one is bare. So the commands of a run end before its Ledger closes, and before each command Theseus looks whether every cover still lies. If one does not, the space ends with what was left running in it, and the command gets a new one.
- **The trial trusted what the shell's `read` returns.** The `sh` of Ubuntu 22.04 and 24.04 is a `dash` that reads byte by byte, and the file that says how many user namespaces are allowed answers only the first read. So `read` had the right number and failed all the same, and a shield that held was taken for one that did not. The trial looks at the number now.
- **The runtime folder is not the only door.** tmux listens in `/tmp`. A command could also write to the terminal that the bridge asks on.

## What it does not stop

It stops accidents and direct attempts, and makes a forged pick hard. It is no wall against a program made to break out.

**What runs outside later.** A command can write whatever the user or Theseus starts afterwards:

- `~/.bashrc`, a program in the user's path, a hook or a setting of a repository that the user's own `git` obeys, what starts at sign-in, and what a desktop reads anew when its file changes.
- What Theseus itself starts outside the shield, found by the user's path: the clipboard tools, `fc-list`, the programs that draw pictures, and `credential_process` in `~/.aws/config`.
- **A commit that holds `.theseus/`.** A command cannot write the Ledger, but it can commit a forged one without touching the file. When the user merges or checks out that commit, their own `git` writes it over the real one, without a question, because the file is ignored. Tried, and it works. A cloned repository can bring a Ledger in the same way, shield or not.
- A project inside this one, with a World and a Ledger that a command made, if the user opens Theseus in that folder.
- The next build of Theseus, where the project is Theseus: a program that runs from the project's own folder is not protected, or nobody could build it anew. A change to the hull that passes its gates can alter the shield's code as well; `crates/theseus-shield` is not keel.

**Doors out.**

- Docker and Podman sockets, libvirt, `ssh` to the same computer.
- What takes orders over a local port or an abstract socket, such as an X server or a kitty with remote control, and system services that grant the user something.

**What is not on the list.**

- The Ledgers of other projects, and a Ledger named with `--db` in another window.
- Keys in environment variables, which every command inherits, and sign-ins of other programs.
- A link on the way to one of Theseus's things: a command can point it elsewhere, and the next session follows it. `/shield` names such links.

**What is exchanged while a command runs.** The program is bare from the moment an upgrade replaces it until the next command of the run begins. So is a Ledger outside `.theseus/`, or a file beside it, if something other than Theseus replaces it. What the run has running can write it in that time.

**What was prepared before it was on:** a second name of the Ledger, or a process that already left its run. `/shield` names a second name.

**Getting in the way.** A command can still fill the disk, and can hold a lock on the Ledger, which it may read. That stops work and forges nothing.

**Harm to the rest of the computer.** Files elsewhere, pushes and payments are as open as before. That would be the fence.

## Still to decide

Whether it is on by default. The user decides after trying it; that would change Article 6 and the YOLO decision. The fence stays out.
