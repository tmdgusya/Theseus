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
| **Shield** | Theseus's Ledger, settings, sign-ins and program from the crews | Nothing we found but `sudo` and the user's session services |
| **Fence** (left out) | The rest of the computer from the crews | Caches, toolchains, installs, network |

With the shield, YOLO stays: no question, no approval, and files, builds, network and pushes as before. What changes is that "only the user decides" is true against a command too, not only against accidents.

## What a crew can do

| | Today | Shielded |
|---|---|---|
| Read the Ledger (`theseus why`, `theseus log`) | yes | yes |
| Write, delete, move or hard-link the Ledger | yes | no |
| Change `~/.config/theseus/`, such as the mode of the next session | yes | no |
| Read the stored sign-ins | yes | no |
| Replace the `theseus` program | yes | no |
| Write project files, commit, write in the home folder, use the network | yes | yes |
| Leave a process running after its run with `setsid` | yes | expected no |
| Start a program through the user's service manager | yes | no |
| Use `sudo` where it asks for no password | yes | expected no |

## How

1. **Commands.** On Linux, `sh` starts its command through `bwrap` (bubblewrap): the whole file system as it is, `.theseus/`, the settings folder and the running program's own file read-only, the sign-ins empty, a process space of its own, and the user's runtime folder (`/run/user/<id>`) empty.
2. **File calls.** `fs.write` and `fs.edit` run inside Theseus, not in a command. They refuse the same paths, compared after links are followed, and `fs.read` refuses the sign-ins.
3. **Theseus's own `git`.** A crew can write `.git/hooks` and `.git/config`, and Theseus runs `git` when it commits a page. Such a hook would run outside the shield. So Theseus's own `git` runs behind it too, and hooks go on working.
4. **One list.** What is protected is named in one place, and all three use it.
5. **macOS.** `sandbox-exec` can express "everything but these paths". It is marked deprecated, and nothing here was tried on a Mac.

**Where it cannot be had.** This matters only once the user turned it on. Some systems have no `bwrap`, or forbid the user namespaces it needs, as some Ubuntu releases do. Theseus tries it by running it, when it opens or when the shield is turned on. If that fails, work goes on without a shield, the bridge says so once with the way to get it, and each run records whether it was shielded.

**Choosing.** Off by default. `[crew] shield = true` in the user's own configuration turns it on, or saying so and picking. A project's file can neither turn it on nor off.

## What was tried

On 2026-12-26, bubblewrap 0.13.1, Linux 7.3, with a scratch Ledger in write-ahead mode:

- Writing, deleting, renaming and hard-linking the Ledger failed. So did unmounting the cover, also from a nested user namespace, and going around it through `/proc/<pid>/root` of a process outside.
- Reading the Ledger from inside worked while a writer outside went on, and a new reader saw the new rows.
- Committing with git, writing in the home folder and listening on a port worked.
- With read-only mounts alone, `systemd-run --user` still started a program outside. With the runtime folder empty it could not.
- Killing `bwrap` ended a `setsid` process inside. What a finished command had left in the background, such as a server the next command needs, lived on.
- A command inside could end a process outside only without a process space of its own.
- A command took about 2 ms instead of 1 ms to start (median of 60).

Not tried: Ubuntu, WSL, macOS, a real build under it, `sudo`, and a Theseus with this built in, so also not how a stop reaches what runs behind the shield.

## What it does not stop

- **What the user starts later.** A command can still change `~/.bashrc` or a program in the user's path, and that runs outside when the user next opens a shell.
- **Other doors out.** The Docker socket, `ssh` to the same computer, and programs that take orders over an abstract socket or a local port run things outside.
- **Harm to the rest of the computer.** Files elsewhere, pushes and payments are as open as today. That would be the fence.

So it stops accidents and direct attempts, and makes a forged pick hard. It is no wall against a program made to break out, and the documents must say so.

## What would be built

1. The list of protected paths and the check in `fs.write` and `fs.edit`. This works on every system.
2. `bwrap` for `sh` and for Theseus's own `git`, the trial at the start, and the record per run.
3. The setting, by configuration and by talking, and the README.
4. The table above as tests that run real commands, and a build of Theseus itself under the shield.
5. macOS, once somebody can try it on one.

## Still to decide

Whether it is on by default. The user decides after trying it; that would change Article 6 and the YOLO decision. The fence stays out.
