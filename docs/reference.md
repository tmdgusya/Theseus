# Reference

What the [README](../README.md) leaves out: models, spending limits, the bridge in detail, and every command. Most of it can also be had by asking Theseus in your own words.

- [Your project and its World](#your-project-and-its-world)
- [Fonts](#fonts)
- [Models](#models)
- [Spending limits](#spending-limits)
- [The bridge](#the-bridge)
- [The shield](#the-shield)
- [Dreaming](#dreaming)
- [Commands](#commands)

## Your project and its World

Run `theseus` in a project folder, or any folder inside it. Each project has its own World:

- Opening a project writes nothing. The first thing you say creates `.theseus/`, which git skips.
- Before there is a goal, ask anything: with a model connected, Theseus reads the project and answers, and changes nothing. If you want what came up in the talk, say "do that" and pick it; it becomes your first goal, and three short questions follow.
- The card says what each of your answers holds for: all work here from now on, or this goal only. Pick a line to change its words or what it holds for.
- Once you agree to what Theseus understood, the World is committed, in one commit, to the branch you are on, in `world/`. If that folder holds other files, or git ignores it, it goes into `theseus-world/`; the card says which. If neither can be used, Theseus says so before it asks anything, and `--world` names another folder. If a commit hook of your repository rewrites those pages, as a formatter does, the work starts all the same; Theseus tells you which pages, and does not sign them in your name.
- The World follows the branch. On a branch without it, Theseus tells you which branch has it.
- Outside git, `world/` becomes a small git repository of its own.
- In your home directory itself, Theseus uses a personal World in `~/.local/share/theseus` (or `$THESEUS_HOME`).

By default the World is `world/` and the Ledger is `.theseus/ledger.sqlite` in the project: the nearest folder with a World, from the current one up to the top of its git repository. Change them with `--world` and `--db`.


## Fonts

`install.sh` also adds the fonts your computer lacks for what Theseus shows, Korean included: D2Coding and Cascadia Mono, at most 5 MB, into your own font folder. `THESEUS_NO_FONTS=1 ./install.sh` leaves your fonts alone. If you see boxes instead of letters, run `theseus fonts`. Over SSH, the fonts belong on the computer you sit at.

If Korean letters stand too far apart in your terminal, `theseus fonts set` shows what mends it and `theseus fonts set --yes` does it; `theseus fonts undo` takes it back. It works in foot, kitty, Ghostty and Alacritty. The bridge offers it too, and changes nothing until you have seen the change and picked it.

## Models

Theseus knows the 1,752 chat models of 43 providers that the [pi coding agent](https://github.com/badlogic/pi-mono) supports, plus a local Ollama. Roles ask for the aliases `deep` and `fast`; connecting means giving a provider a credential and an alias a model. On the bridge, `/models` does both: find the provider (once there is a model, pick the alias first), type or paste its key (hidden) or sign in, find the model. It works from any view, also behind a message you have half written, which waits in the box meanwhile. The lower edge of the box always says which models answer: `deep` and `fast`, or the one `--model` names. One that cannot be called is red, with the reason. A message that needs a model waits, and is sent once one is connected.

On the command line:

```bash
theseus login                                       # lists the providers
theseus login anthropic                             # signs in to a Claude subscription
theseus login anthropic --key                       # or stores an API key, typed hidden
theseus models opus --provider anthropic            # finds a model
theseus model deep anthropic/claude-opus-5-5        # and gives it to an alias
```

- **Keys.** A provider's usual variable works too (`ANTHROPIC_API_KEY`, `GEMINI_API_KEY`, an AWS profile, Google's default credentials, ...). A credential stored by `theseus login` wins over the environment. It is kept in `~/.config/theseus/auth.json`, readable by you alone.
- **Sign-ins.** `theseus login` signs in to `anthropic` (a Claude Pro/Max subscription), `openai-codex` (a ChatGPT plan), `github-copilot`, `kimi-coding`, `meta`, `xai`, `openrouter`, `radius` and `google-ai-ultra` (which needs an OAuth client of your own). Anthropic, OpenAI, GitHub, Kimi, Meta and xAI are reached with a client made for the vendor's own app, as pi does. Check the vendor's terms before you use one.
- **Not supported.** AWS SSO and assumed roles, and pi's image and classifier models.

`~/.config/theseus/models.toml` holds the aliases, and can add providers and models or change any field of a bundled one:

```toml
[providers.local]
api = "openai-completions"
base_url = "http://localhost:8080/v1"

[providers.local.models."qwen3"]
context_window = 32000
max_output = 8000

[aliases]
deep = "anthropic/claude-opus-5-5"
fast = "local/qwen3"
```

A provider of yours that needs a key names its variable with `api_key_env`.

If the file has a mistake, Theseus names the file, the line and what is wrong, on its opening screen and under `/models`. It goes on by itself once you mend the line, and never writes over a file it cannot read.

## Spending limits

There is no limit until you set one: not on money, not on tokens, not on how many turns a piece of work takes. For a day's limit in dollars, say so ("at most 2 dollars a day") and pick it, or type `/budget day 2`; `/budget day none` takes it away. It holds until the file changes. To cap more than that, add a `[budget]` table to `.theseus/config.toml` (beside the Ledger, or pass `--config`). Each cap takes `tokens`, `cost` in USD, or both, and `run` also `turns`:

```toml
[budget]
daily = { tokens = 2000000, cost = 20.0 }
task = { cost = 5.0 }
run = { tokens = 400000, turns = 200 }
```

A turn is one answer of the model with the steps it asks for. A role can have a limit of its own, `turns: 40` under `theseus.role` in the header of `crew/<role>.md` in the World. The lower of the two holds, and `--max-turns` goes before both. An answer of Theseus is a run too.

**Work that a limit ends** says which limit it was and where it is set. "Continue" under it, or `/again task/N`, goes on from where it stopped, with all it had done and a fresh count of turns. So does older work that was ended by a limit nobody had set, which Theseus had then.

Caps for every project go in `~/.config/theseus/config.toml`. A project's own file overrides them key by key. The daily cap counts each project on its own. Theseus does not open with a mistake in one of these files: it names the file and the line, since going on would mean guessing what it may spend. The bridge shows today's spend above the talk once something is spent or a daily cap is set.

## The bridge

The bridge is the screen that `theseus` opens. Just type. Theseus answers, looks things up and offers work, and nothing starts until you choose "Start it", unless you set it to yolo (below).

- **Ask for anything in your own words**, such as "stop dreaming". It comes on a card, and nothing happens until you pick it. `/` lists the commands you need most, and typing a letter finds the others; they do the same. `/help all` has every command, view and key.
- **Set a goal by saying it.** "This week, let us get the tables right" sets one for the next days; a longer aim becomes a long-term goal. Say "that is done", "drop it" or "take it up again" later. New work serves the goals under way.
- **Answering a card with "yes"** lights its button, and `Enter` picks it. So does a yes to a question that takes only "Approve" or "Reject". The word alone decides nothing.
- **A card is read before it is picked.** `Enter` starts work, answers a question or holds a rule only once all the words of its card were on the screen. Until then it says "show it" and goes on to those that were not. The list in Work has the title of an offer alone, so there `Enter` on "Start it" opens the page of that work first, and starts it from there; a question that the list has to cut is opened the same way.
- **The card shows what the crew will be told**: your own words, quoted, and apart from them what Theseus adds. If a condition is missing, say so, and Theseus offers the work again; the earlier card closes, so only the newer one can start. Work you have not started is listed under Work, with its buttons. `/why task/N` shows them later.
- **To have something hold from now on**, say it: "from now on, always commit when you are done". Theseus shows your sentence on a card, and work that starts after you pick "Always" is held to it. Say what should change to replace it, or that it should go to drop it. Your pick is one commit on the branch you are on, and the card says so (with a single commit checked out it is on no branch, and the card and the reply say that); where a commit hook may change files, there are two. What holds is what you picked, whatever becomes of its page in `world/always/`: a rule that somebody else wrote there, such as in a project you cloned, holds nothing until you pick it, and Theseus asks you once about each. What you write on such a page and have not committed is never lost: before Theseus writes there at your pick, it commits the page as you left it. If you take the new words of a page, what you wrote under them stays, and the card shows it. What the header of a page holds beyond a rule is named on the card too; a pick writes that header anew, and git keeps the old one. A line you paste or dictate counts as yours, and the card says that it was pasted; a longer text or one with line breaks, such as a log or a page, never does. Your sentences are pages in the World, under `always/`. Every crew reads all your rules first, so you can keep 12, with 3,000 characters together; a card about a rule that does not fit says so instead of offering to hold it.
- **`Tab` goes through Chat, Work, History and Knowledge** (`F1` to `F5` go to one). Each is a list: `Enter` opens a row and `Esc` goes back to it. Work has your goals with the work on each.
- **See into work** by opening its row: what you asked for, what its crew says and does as it happens, its questions, and what came of it. Type there to talk to its crew: "make the music calmer", or "why did you do that?". It hears you after the step it is on, answers, and holds to it from then on. Under what you said stands whether it was heard. If the crew had finished, Theseus answers instead. A word answers no question and approves nothing: those wait for your pick. In the talk you can ask for the same ("tell them to make it calmer"), or type `/tell task/N <words>`. When you and Theseus settle something there that bears on work under way, Theseus offers to pass it on: the card shows your words and what it adds, and your pick sends it, in yolo too.
- **A crew can read the talk its work came from**, when your card leaves the direction or the taste open. The card stays what was agreed: an idea you dropped in the talk is no order. On the page of the work, the line "From the talk" leads you to that place too, and `Esc` back.
- **A crew's question shows in the talk**, with answers to pick from. Typing never answers it.
- **Large work is planned first.** Its card says "it plans the work, and starts what it plans". Parts that serve another goal wait on one card that names them, and so do all parts in ask mode: "Start its 3 parts" starts them with one choice. "Show its parts", or asking what they wait for, names every part with what it does or waits for, such as `after “Read the messages”` or `until a crew is free`.
- **How much Theseus does without asking** is set with `Shift+Tab`: ask, pilot, auto or yolo. Before yolo it says what that does and asks, every time; `Shift+Tab` again passes it by, and `Esc` leaves the mode as it was. In ask, you start every piece of work, the parts of a plan too. In pilot, you start the work it offers, and the parts of its plan for the same goal follow by themselves; parts for another goal wait for you. Auto is as pilot, and `/dispatch` sends out all ready work without a question. In yolo, work it offers starts by itself; it still waits for your answers, your approvals and your budgets. Yolo covers only what this window's own answers offered; what another window or `theseus say` offered waits for you. So does work you stopped, when it is offered again. To start in one every time, put `autonomy = "auto"` under `[bridge]` in `~/.config/theseus/config.toml`. A project's own file can only make it ask more.
- **What is under way** stands right of the talk in a window of 156 columns or more: what waits for you, what failed, what is being worked on for which goal and what it is at, and what ended last. In a narrower window a line above the box has the most pressing of it, and how much more there is. `F3` leads to what waits. Say "hide the panel" or type `/panel off` to have the line in a wide window too, as when you select text in the terminal, and `/panel on` to have it back. To open without it, put `panel = false` under `[bridge]` in `~/.config/theseus/config.toml`.
- **Work is named over what is said about it.** Over the answer that started it stands `↳`, its name and for how long it has gone on, and the same name stands over its result. While somebody is on it a light goes over the name, in the talk and in the panel beside it alike. You can go on talking meanwhile; the box says so. `←→` picks a name and `Enter` shows that work in the panel beside the talk: what it is at, your words that it came from and what ran. `Enter` once more opens its page, with everything its crew does, and `Esc` brings the list back. Without the panel `Enter` opens the page.
- **Stop work** with "Stop it" on its page or under it in Work, by saying so, or with `/stop task/N`. What it had done stays, and nothing takes it up again unless you start it again. `/stop all` stops everything, also work that waits for your answer: nothing goes on until you say so. Work that had not started waits on its card. Where it comes after something you stopped, the card says "Start again from “Read the messages”", and one choice starts both in order. `Esc` stops only the answer, and what you have read stays.
- **If Theseus closes while work is under way, that work waits.** It goes on by itself when you open Theseus there again, and a line says which. Work you stopped does not go on.
- **Read more.** `/read <thing>` reads something Theseus knows, `/history <thing>` shows how it changed, and "Why" under finished work, or `/why`, tells how it came to be. What happened is told by the names of that time: a goal that has another name now keeps the old one where it is about the past, and what became of it is said beside it. History shows the work that finished, stopped or failed with its result, and what you decided, such as "You agreed to add “One emoji at most”"; `Enter` opens it. An entry that rests on many records shows one row of them and how many there are; `Ctrl+O` unfolds them a few rows at a time, `←→` and `↑↓` go through them, `Enter` opens one, and `Ctrl+O` or `Esc` folds them again. The logbook itself keeps its own words, and `/why proposal/N` names the commit. `/budget` shows today's spend and the limits, `/crew` who does the work.
- **See what work changed.** Under a result stand the files it wrote, with how many lines came and went. "Show changes", or `/changes task/N`, opens the lines. Only what Theseus wrote itself is shown as its own. Files that changed while its commands ran are named, but not whose doing that was: it may have been the command, other work, or you. A file that is gone is named with "(deleted)". Files that git is told to leave out are not looked at. A file that may hold secrets, such as `.env`, is only named here. That does not keep it out of the record: what work reads from such a file, or writes into a script, stands in `.theseus/ledger.sqlite`, as everything that work reads and runs does, so give that file to nobody. It works without git too.
- **To send a picture**, drop its file on the terminal, paste it with `Ctrl+V`, or type its path. Position, camera and other metadata are removed before it is sent. If the model takes no pictures, Theseus says so first and offers another connected model that does. A picture goes along with your next 3 messages too, and Theseus says when that begins and ends.
- **Longer messages.** `Alt+Enter` starts a new line. Pasted text keeps its lines and is never sent by itself.
- **A World file that cannot be read** is named at the top and left out; Theseus opens without it.
- **If the project's folder or Theseus's records go away while it is open**, or cannot be written (read-only, a full disk, another program that holds them), Theseus says what happened, what is safe and what to do. What you type stays in the box, and the message you sent goes out by itself once that is mended; commands wait for `Enter`. Without git, or while a left-over `index.lock` blocks it, the talk goes on, and changes to the World that you agreed to go in as soon as git is free.
- **Back to the shell for a moment.** `Ctrl+Z`, or `kill -TSTP` from elsewhere, stops Theseus, and with it all work under way; `fg` in the same shell goes on. `Ctrl+C` quits.
- **What moves** is drawn as often as your terminal shows it, up to 240 times a second, less over ssh, in tmux and on battery. The opening screen slows down after a minute without a key. `--no-motion` keeps the screen still.
- **Its language.** Buttons, hints and messages are in English or Korean. Until you write something, the bridge goes by the language of your system (`LC_ALL`, `LC_MESSAGES`, `LANG`), and then by the one you write in. A command, a file name, code, pasted output or a word such as "ok" changes nothing, and once a language is known it takes two messages in a row in the other one. To choose for good, say "show the buttons in Korean" and pick it, or type `/language ko`, `en` or `auto`. That puts `language = "ko"` under `[bridge]` in `~/.config/theseus/config.toml`; the file of a project has no say in it, and another window follows when it is opened again. Names of views, commands, modes and settings are the same in both languages, and what `theseus` prints on the command line is in English.
- **Colours.** `Ctrl+T` goes through the five palettes; `--palette` opens in one: `aegean` (the usual one), `labyrinth`, `minotaur`, `ariadne` (light) or `athena`.

## The shield

What work runs has your rights, so it can change what you can, Theseus's own records too: which work you picked, your rules, the mode the next session opens in. The shield takes that away and leaves the rest as it is. It is off until you turn it on.

- **Turn it on** by saying so ("shield the crews") and picking it on the card, with `/shield on`, or in `~/.config/theseus/config.toml`:

  ```toml
  [crew]
  shield = true
  ```

- **Turn it off** in the same ways: "take the shield down", `/shield off`, or `shield = false`. Only your own file counts. The same line in a project's file does nothing, and work behind the shield can change neither.
- It holds in every window and project of yours, for each command that begins after the change. What is running goes on as it began.
- While it is up, `shield` stands on the box beside the mode. `/shield` tells how it stands, what it keeps, and what is open all the same. `/why task/N` tells how many of the commands of some work ran behind it.
- **What it keeps.** Commands can read the records (`theseus why` and `theseus log` work), and can change neither them nor the settings nor the `theseus` program. They cannot read your sign-ins. They cannot reach your service manager, your terminals or your desktop's sockets to have something run for them, and nothing they start outlives the run. The file calls of work are refused the same things.
- **What it needs.** Linux and `bwrap`, from the package `bubblewrap`, and that you do not run Theseus as root. Theseus tries it by using it. If that fails, it says so once with what to do, and work goes on without: then `shield` is not on the box. On macOS and other systems only the file calls are kept from Theseus's own things; commands are not.
- **On Ubuntu** 24.04 and 26.04 programs may not make the private spaces that `bwrap` needs. Only you can allow it, and Theseus names the command that does so until the next start of the system. To allow it for good, and to `bwrap` alone, give it a profile:

  ```sh
  # only where Ubuntu has a profile for bwrap already, as 26.04 does
  sudo ln -s /etc/apparmor.d/bwrap-userns-restrict /etc/apparmor.d/disable/
  sudo apparmor_parser -R /etc/apparmor.d/bwrap-userns-restrict

  sudo tee /etc/apparmor.d/bwrap <<'END'
  abi <abi/4.0>,
  profile bwrap /usr/bin/bwrap flags=(unconfined) {
    userns,
  }
  END
  sudo apparmor_parser -r /etc/apparmor.d/bwrap
  ```

  Any program can then get such a space by way of `bwrap`, which is what Ubuntu holds back. Ubuntu 22.04 needs none of this.

**What does not work behind it:** `sudo` and other programs that change who you are; a sandbox inside the shield, such as the one Chrome makes for itself (`--no-sandbox` turns that off) or `bwrap`; what asks your session for something, such as `systemctl --user`, the keyring (and `gh`, where its token is kept there) and notifications. Signing commits with a gpg passphrase asks in vain; the ssh agent works. Files that belong to root look as if they were nobody's.

**What it does not stop.** It is there for accidents and direct attempts, and is no wall against a program made to break out:

- What you start later runs outside. A command can still write `~/.bashrc`, a program in your path, or something that starts when you sign in.
- A commit can hold a forged `.theseus/ledger.sqlite`, and your own `git merge` or `git checkout` would write it over yours. If a branch touches `.theseus/`, do not take it.
- Some doors lead out: Docker, `ssh` to your own computer, and programs that take orders over a local port or from the X server.
- The records of your other projects are open, as all other files are. So are keys in environment variables.

[The design](../world/decisions/2026-12-26-shield-for-crews.md) has the whole list.

## Dreaming

While `theseus` is open, or `theseus watch` runs, Theseus goes over past work when you are away: around 03:00, or after 30 idle minutes once 20 or more runs of code have piled up, and at most every 6 hours. It uses the model for this. It looks for what went wrong more than once and for what it keeps doing, proposes what it learned as changes that wait for you, and leaves a morning report. When you come back it stops at once and goes on another time.

Dreams have no limit of their own: each stage runs once, and then the sleep is over. If you set a daily limit, the dreams of a day may use 10% of it (`budget_share` under `[dreaming]` changes that). To limit dreams alone, set `daily_budget = 2000000` there: they may use the same share of those tokens. Say "stop dreaming", type `/dream off` or run `theseus dream off` to end it. To have it off from the start:

```toml
[dreaming]
enabled = false
```

in `.theseus/config.toml`. [Dreaming](../world/architecture/dreaming.md) is the design.

## Commands

Every command takes `--world`, `--db`, `--config` and `--events <file>` (every event as a JSON line). Run `theseus <command> --help` for the rest.

| Command | What it does |
|---|---|
| `theseus tui` | Opens the bridge, as a bare `theseus` on a terminal does: a conversation, its answers drawn as Markdown with the pictures of your project in them, with Work, History and Knowledge behind it (`Tab`, or `F1` to `F5`). See [The bridge](#the-bridge). |
| `theseus fonts` | Shows whether every character Theseus prints has a font here, and what to set in your terminal. `theseus fonts install` adds the missing ones; `set` brings Korean letters closer together and `undo` takes that back. |
| `theseus say <message>` | One message of the same conversation from the command line, and its answer, also before there is a goal. `--new` begins a new conversation, `--model` picks the model. |
| `theseus start task/N` | Starts work that Theseus offered in the conversation, and waits for its result. |
| `theseus tell task/N "<words>"` | Says something to the crew of work under way, in whatever process. It hears it after the step it is on. `theseus why word/N` shows who heard it, and what came of it. |
| `theseus stop task/N` | Stops one Task that is being worked on, in whatever process, with the commands it runs, and waits until its crew is back. What it had done stays, the other Tasks go on, and nothing takes it up again. |
| `theseus run <goal>` | Creates a Task that serves a Goal (default: the Vision, what the project is for; the bridge calls it its purpose) and runs one crew role on it. `--role`, `--model` (alias, `provider/id` or `mock:<file>`), `--max-turns`, `--json`. |
| `theseus dispatch` | Sends proposed Tasks whose dependencies are done to crews of their roles, at most `--max` (default 4) at once, gated by `--autonomy ask\|pilot\|auto` (or L0, L1, L2; default pilot). |
| `theseus crew [role]` | Lists the roles: what each may call, its models, its limit on turns if it has one, and where it is defined. |
| `theseus models [filter]` | Lists the models Theseus knows and whether each can be called now. `--provider`, `--ready`, `--json`. |
| `theseus model [alias provider/id]` | Shows the aliases and how they stand, or gives one a model. |
| `theseus login [provider]` | Signs in, or stores an API key (`--key`). Without a provider, lists them. `theseus logout <provider>` forgets what was stored. |
| `theseus petitions` | Lists the Petitions waiting for you, with the answers each one offers. |
| `theseus answer <petition> <text>` | Answers a Petition. A yes or no takes `approve` or `reject`, with words after a colon if you like (`reject: not this week`). The decision goes into the logbook, signed `captain`. |
| `theseus proposals` | Lists the changes to the World that wait for you. |
| `theseus approve <proposal>` | Writes the change into the World as one git commit, which `theseus why proposal/N` names. Run it again if it could not be written. |
| `theseus reject <proposal> [reason]` | Turns the change down. Nothing in the World changes. |
| `theseus resume` | Continues every run that has not ended, that you did not stop and that no other process is working on, falling back to the next model where a provider failed, and reruns lone executions that crashed or whose Petition was answered. |
| `theseus exec <file>` | Runs a TypeScript file as one execution, outside any run. |
| `theseus why <ref>` | Follows `task/N`, `exec/N`, `exec/N#SEQ`, `petition/N`, `log/N`, `proposal/N`, `word/N` or `offer/N` back to its purpose; `<plank>@vN` (e.g. `procedure/honestSh@v1`) traces an applied plank back through its improvement, gates and rehearsals to the waking runs that motivated it. |
| `theseus budget` | Prints the limits in force, or that there are none, and a day's spend (`--date`) by origin, role and model. |
| `theseus log` | Prints the logbook (`--date`). `theseus log seal --date <YYYY-MM-DD>` seals that day into `<world>/logbook/<date>.md`. |
| `theseus dream now\|off\|on\|status` | Orders the dream keeper: sleep now (and wait for the morning report), stop or resume dreaming, or show its state, its pressure and what dreams spent today. If another process keeps the ship, the order goes to it through the ledger. |
| `theseus watch` | Keeps the ship headless: runs the dream keeper and a dispatch round every `--every` seconds (default 600), and takes `theseus dream` orders from other processes. |
