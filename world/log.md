# Log

## 2026-12-27

- Update: [Dreaming](architecture/dreaming.md) — 돌아보기가 오류를 다루는 방식이 바뀌어서 설계 문서의 설명도 맞춰요. 한 번뿐인 오류는 묻지 않고, 서로 다른 작업 3개 이상에서 되풀이된 교훈만 한 장으로 묻는다는 내용이에요.

## 2026-12-26

- Creation: [Memory](architecture/memory.md) — 지난 대화를 찾아 근거와 함께 답하는 기억 구조의 설계 문서예요. 상태 그림, 저장하는 것, 함수 두 개의 약속, 고장과 복구, 한국어 검색 비교, 그리고 약속마다 검사와 증명 결과를 담았어요. 기능은 아직 만들지 않았어요.

- Creation: [Memory is proved, not only model-checked](decisions/2026-12-26-memory-is-proved.md) — 기억은 틀려도 티가 나지 않고 끝없이 늘어나서, 작은 크기만 검사하는 방식으로는 부족해요. 예전에 비용 때문에 쓰지 않기로 한 증명을 이 부분에만 더하는 이유를 적었어요. 다른 부분은 지금처럼 검사만 해요.

- Creation: [시각적 완성도가 정말 중요해 항상 기억해둬](always/rule-1.md) — The sovereign holds work to this from now on, by their pick on offer/1.; verified by human:owner

- Update: the panel shows at a glance that work goes on ([TUI](architecture/tui.md#what-is-under-way)). The oars row beside what a crew is at and rest when it went quiet, and headings count what works and waits and set apart what ended.
- Update: the bridge speaks the language of whoever reads it, English or Korean: buttons, hints, notices and errors ([Conversation](architecture/conversation.md#the-language-of-the-bridge)). It follows what they write, and before that their locale; `language` under `[bridge]`, a card or `/language` sets it. All texts are in one crate, `theseus-lang`, and nothing decides by one. The Ledger keeps what stood on a button in every language: schema v29.
- Update: what is under way is told by name in one place besides the talk: a panel in the margin from 156 columns on, else a line above the box, else the header ([TUI](architecture/tui.md#what-is-under-way)). Work that was started is one line in the talk, which opens its page. Whoever scrolled up keeps their place when something above them changes. The panel is hidden and shown by saying so or with `/panel`.

- Update: the [shield](decisions/2026-12-26-shield-for-crews.md) can be had on Ubuntu. Its trial misread one answer of the shell there and gave up a shield that held. It names what stays open now, and where Ubuntu forbids what `bwrap` needs, the command that allows it fits the release.

- Update: the [shield](decisions/2026-12-26-shield-for-crews.md) is built, and off until the user turns it on, by saying so, with `/shield on` or in their own configuration. On Linux a run's commands go behind it, and so does Theseus's own git; elsewhere only the file calls are checked. The draft says what was measured, what the first design had wrong, what it costs the work and what it does not stop. Ledger schema v28. No protocol changed, so there is no new specification.

- Creation: a draft Decision proposes [a shield around what is Theseus's own](decisions/2026-12-26-shield-for-crews.md): commands keep the user's rights except over the Ledger, the settings and the sign-ins. The user wants it built and off, and decides about the default after trying it.

- Update: no path that a script, a page, a link or a person names leads Theseus to open the ledger's own files ([Harness Engine](architecture/harness-engine.md)). One `fs.read` of the ledger dropped the locks SQLite had on it, and another process could then lose what was written after. `fs.write` could replace the ledger. Both are refused now, and the script is told how to read the records.

- Update: a crew can read the talk its work came from ([Conversation](architecture/conversation.md#the-talk-behind-the-work)), and what the talk settles for work under way is offered on a card and goes to its crew by a pick ([Passed on from the talk](architecture/conversation.md#passed-on-from-the-talk)). The page of a piece of work leads to its place in the talk, and back. `spec/TalkBehind.tla` and `spec/PassedOn.tla` are new and pass TLC (1,527,116 and 2,436,736 states), 24 mutations detected. Ledger schema v27.

- Update: Theseus sets no limit of its own ([Harness Engine](architecture/harness-engine.md), [Dreaming](architecture/dreaming.md)). A run takes as many turns as it needs and a dream has no budget, unless the user sets one: `[budget] run = { turns = N }` is new. Work that a limit ended says which one, and "Continue" goes on from where it stopped. What a long run sends is fitted to the model's context window. `spec/AgentLoop.tla` passes TLC (27,348 states) with a limit and without, `spec/Dreaming.tla` and `spec/DreamingUncapped.tla` too (1,226 states each), 8 mutations detected.

- Update: `Shift+Tab` asks before it enters yolo ([Conversation](architecture/conversation.md#the-question-before-yolo)). A second `Shift+Tab` passes yolo by, and only a pick that could be read enters it. `spec/BeforeYolo.tla` passes TLC (592 states), 10 mutations detected.

- Update: what the user types into work under way reaches its crew ([Conversation](architecture/conversation.md#said-to-a-crew-at-work)): on record first, heard between two steps, once and in order, also over a crash; what no crew answered goes to Theseus. A part that starts again hears what was said to the part before it. `spec/Words.tla`, `spec/WordsAgain.tla` and `spec/WordsAnswered.tla` pass TLC (3,038,276, 7,501,221 and 22,254 states), 18 mutations detected. Yolo does not start again what the user stopped: an offer that brings it back waits for a pick (`spec/StoppedWork.tla`, 511,476 states, 4 mutations detected). Ledger schema v25; v26 lets a long conversation be answered as quickly as a short one.

- Update: a commit hook that rewrites the first goal's pages no longer stops the work; what it made of them is told and not signed (`spec/Genesis.tla`).

- Update: what waits for a stopped or failed part starts again from it with one pick, and nothing is offered that cannot start ([Conversation](architecture/conversation.md#parts-of-started-work)). A plan tried again keeps the promise its card shows. `spec/DispatchAgain.tla` is new and passes TLC (1,596,953 states), 8 mutations detected; `Parts.tla` has the retry, 4 more. Ledger schema v24.

- Update: the drawing thread of the bridge waits for nothing, and says all the same when the folder, the disk, the ledger's file or git gives way ([TUI](architecture/tui.md)). Work shows a goal's day and sign, and how a goal ended.

- Update: a random walk presses keys on the bridge that nobody would think of, and checks after each what must always hold (`crates/theseus-tui/src/walk.rs`, [how to run it](../docs/development.md)). What it found is mended, each with its steps as a test. A key pressed before something new could be seen decides nothing about it.

## 2026-12-25

- Update: a goal can be set for the next days, with a day and a sign that it is reached, and can be reached, dropped and taken up again, all by talking ([Conversation](architecture/conversation.md)). `spec/Goals.tla` is new. A typed "yes" under a card lights its button and still decides nothing (`ConversationActs.tla`, `Nod`).

- Update: a ledger that is up to date opens without the write lock, so Theseus no longer fails to start with `database is locked` while another process waits for a busy disk. Whoever does wait in vain is told who has the ledger open. `spec/Opening.tla` passes TLC (35,919 states), 11 mutations detected ([Formal foundation](architecture/formal-foundation.md)).

- Update: a Claude subscription can sign in. `theseus login anthropic` uses Claude Code's client, as pi does, and `--key` still stores an API key. The Decision [Theseus speaks to every chat model pi does](decisions/2026-12-25-every-model-pi-speaks-to.md) now says so.

- Update: a rule holds by the record of the pick, whatever becomes of its page ([Conversation](architecture/conversation.md#what-holds-from-now-on)), and one pick is one commit. A crew hears what the pages say as the person's only where the record says that they decided it. `spec/Canon.tla`, `spec/CanonCrash.tla` and `spec/CanonRules.tla` pass TLC (186,230, 89,465 and 14,454 states), 25 mutations detected.

- Update: work offered anew closes the card it changes ([Conversation](architecture/conversation.md)), and nothing can start the old one: `spec/OfferAnew.tla` passes TLC (1,463,812 states), 7 mutations detected. A card nobody picked no longer follows the talk; Work lists it. Each crew is told which part of a message is its own.

- Update: every view of the bridge is a list that opens ([TUI](architecture/tui.md#views)). Goals and Work are one view. Opened work reads like the talk, goes on live, and its box talks about that work.

- Update: the card of the first goal says what each answer holds for, everything done here or this goal only, and the user can change it ([Genesis](architecture/cultivation-loop.md)). The project is called by its folder's name, and the first goal is a goal under it. One agreement is one commit, verified in it, unless a git hook or a filter may change a page on its way: then the verification waits for a commit of its own. `spec/Genesis.tla` and `spec/GenesisTalk.tla` pass TLC (95,248 and 453,498 states), 8 new mutations detected.

- Update: `/stop all` means that nothing goes on until the user says so ([Crew Swarm](architecture/crew-swarm.md)): it reaches work that waits for an answer, and what was picked and had not started waits on its card again. And only what was picked goes on after a crash. The model had let both through, for it took any new process to be sent by the user's word. The Ledger now keeps what each dispatch was for, and `spec/Dispatch.tla` has `StopAll` and `NothingUnsaid`. `Dispatch.tla`, `DispatchLevels.tla`, `DispatchParts.tla` and `Parts.tla` pass TLC (662,379, 710,554, 510,404 and 25,020 states), 9 new mutations detected.

- Update: a file that a command deleted is named under the result as well ([Harness Engine](architecture/harness-engine.md#what-work-changed)). The names in the folder are taken before the command too. `spec/Changes.tla` passes TLC (569,701 states), 5 mutations detected.

- Update: started work starts [its parts](architecture/conversation.md#parts-of-started-work) as far as the user picked them. A card says so before it counts, and one card names every part that waits. `spec/Parts.tla` and `spec/DispatchParts.tla` pass TLC (17,174 and 79,419 states), 17 mutations detected.

- Update: a result names the files its work changed, and "Show changes" opens the lines ([Harness Engine](architecture/harness-engine.md#what-work-changed)). The Ledger keeps what a file held and what a call puts there before the call writes. What a command changed nobody sees, so the files that changed while it ran are named, and nobody is said to have done it. `spec/Changes.tla` passes TLC (134,769 states), 4 mutations detected.

- Update: a change to the World is asked about once, and what the user says from now on holds is kept as a rule ([Conversation](architecture/conversation.md#what-holds-from-now-on)). One pick approves a change, and verifies it when it says what the user wants. A rule is their own sentence; every piece of work that starts later is told it. `spec/Canon.tla` and `spec/CanonCrash.tla` pass TLC (95,430 and 38,697 states), 15 mutations detected.

- Update: Theseus answers before there is a World ([Conversation](architecture/conversation.md#before-there-is-a-world)): it reads and changes nothing, the talk is recorded from its first message, and a goal may come out of it by a pick. A folder that is only named `world/` is told from a damaged World by the Ledger and git ([decision](decisions/2026-12-25-world-per-project.md)), and a goal's pages never go among other files. `spec/GenesisTalk.tla` passes TLC (243,950 states), 9 mutations detected.

- Update: what was agreed reaches the work ([Conversation](architecture/conversation.md#what-was-agreed)). An offer carries the person's own words and what Theseus adds, its card shows them apart, and every run of it is told them unchanged. `spec/Briefing.tla` passes TLC (1,243,312 states), 9 mutations detected.

- Update: a yes or no is picked, never read out of words ([Conversation](architecture/conversation.md)). `spec/ConversationAnswers.tla` passes TLC (15,587 states).

- Update: pictures go with a message ([Conversation](architecture/conversation.md#pictures)): kept once in the Ledger by hash, sent as the same bytes on a retry or a resume, and traceable with `/why picture/N`. A drawing (SVG) is sent as a picture of it. `spec/Pictures.tla` passes TLC (3,540 states), 7 mutations detected.

- Update: the [TUI](architecture/tui.md#what-is-written) plays pictures that move, a few times, while they are in sight.

- Update: the [TUI](architecture/tui.md#what-is-written) draws SVG, in a process of its own with limits on time and memory, and lays a see-through picture on a light ground where its lines would be lost on the dark one.

- Update: the [TUI](architecture/tui.md#what-is-written) draws what Theseus writes. Markdown is laid out in the three colors, with weight in place of syntax colors, and pictures of the project are shown as pictures, or in ink by the scene's renderers where the terminal cannot. Nothing is fetched from the web. The role `theseus` now knows that it can show a picture.

- Update: the [TUI](architecture/tui.md) has one way to choose on every card, reads a rejection back before it is sent, shows a change by its text first, and asks for the first model by its provider.

- Update: the first goal is confirmed before the questions, and can be stepped back from or dropped until the agreement ([Genesis](architecture/cultivation-loop.md)). `spec/Genesis.tla` passes TLC (43,140 states), 17 mutations detected. `install.sh` and the opening screen add the fonts a computer lacks ([TUI](architecture/tui.md)).

- Update: the [TUI](architecture/tui.md) can do by talking all that its commands do. Theseus offers it on a card and only a pick does it ([Conversation](architecture/conversation.md)). Questions are answered and changes to the World are decided there; approved ones are inscribed. Work can be stopped, continued and tried again. Four autonomy modes, up to yolo, are set with `Shift+Tab`: in yolo, Theseus starts what an answer offered once the answer is over, and what a stopped answer offered waits for the user. The views are now Goals, Work, History and Knowledge, and Work has one row for each piece of work.
- Update: the user can stop one Task alone, and work that was cut short goes on when Theseus is opened again. A stop is written in the Ledger, final, and holds across processes and crashes. `spec/Conversation.tla` and `spec/Dispatch.tla` gained `Stop` and pass TLC (542,481 and 609,041 states), 9 new mutations detected. [Conversation](architecture/conversation.md), [TUI](architecture/tui.md), [Crew Swarm](architecture/crew-swarm.md) and [Formal foundation](architecture/formal-foundation.md) updated.

- Update: [Each project folder has its own World](decisions/2026-12-25-world-per-project.md) is built. Theseus finds the project from any folder in it, writes nothing before the first goal, and commits the World to the current branch after the agreement. `spec/Genesis.tla` now has branches and passes TLC (40,808 states), 14 mutations detected.

- Creation: the Decision [Each project folder has its own World](decisions/2026-12-25-world-per-project.md) (draft). The user chose one World per project folder, which answers Q2; how Theseus finds the project and when it writes is proposed there and not built.

- Update: a first [Genesis](architecture/cultivation-loop.md) is built. The first message on a blank World opens three questions and one card, and only an agreement writes the World. `spec/Genesis.tla` passes TLC (3,509 states), 11 mutations detected. In the [TUI](architecture/tui.md) Genesis now gathers a globe instead of building the ship, as in the mock-up the user asked for.

- Creation: [Conversation](architecture/conversation.md) (draft). A plain line now talks with Theseus instead of setting a goal. Theseus answers, looks things up and offers work, and only the sovereign starts it. `spec/Conversation.tla` passes TLC, 10 mutations detected. [TUI](architecture/tui.md) and [Formal foundation](architecture/formal-foundation.md) updated.

- Update: [TUI](architecture/tui.md). The TUI opens on the conversation, and Ariadne's thread runs from the ship to the box the user types in. Letters always go to that box, so the single-letter keys are gone and Petitions are answered with `←→` and `Enter`. The departure splash and the header emblem are replaced. The user approved the direction from the mock-up [docs/tui-chat.html](../docs/tui-chat.html).

- Creation: the Decision [Theseus speaks to every chat model pi does](decisions/2026-12-25-every-model-pi-speaks-to.md) (draft, awaiting the owner). `spec/Connection.tla` and `spec/Connect.tla` pass TLC, 7 and 13 mutations detected. `/models` on the [bridge](architecture/tui.md) connects a model. The [Harness Engine](architecture/harness-engine.md) now describes the imported catalog, the eleven Apis and the keyring.

- Update: the two meet. `/models` borrows the box of the conversation, the opening screen says when no model can answer, and the box always says how `deep` and `fast` stand ([TUI](architecture/tui.md#connecting-a-model)). A message, an offer's start and `/task` are refused by one check, which now also knows about missing credentials ([Conversation](architecture/conversation.md)). `spec/Connect.tla` is unchanged.

## 2026-12-19

- Update: the architecture pages now say what the build at commit `2d68708` does. Each of [overview](architecture/overview.md), [harness-engine](architecture/harness-engine.md), [knowledge-store](architecture/knowledge-store.md), [cultivation-loop](architecture/cultivation-loop.md), [crew-swarm](architecture/crew-swarm.md), [tui](architecture/tui.md), [logbook](architecture/logbook.md), [dreaming](architecture/dreaming.md), [fantasy-tasks](architecture/fantasy-tasks.md), [self-improvement](architecture/self-improvement.md) and [formal-foundation](architecture/formal-foundation.md) gained a "Status (build)" section that lists what is built, built differently, and not built. Two texts were corrected. In [Logbook §6](architecture/logbook.md), `c` appends a correction signed `operator` rather than sending a Petition. In the [formal foundation catalog](architecture/formal-foundation.md), `Dispatch.tla` is checked rather than planned, and `AgentLoop.tla` has a new state count. Design intent is unchanged.

- Translation: the World moved from Korean to English for a global audience. Content unchanged.

- Decision: open question L1 (density of the log) resolved by adopting the recommendation. [Logbook §7](architecture/logbook.md).

- Creation: [Logbook](architecture/logbook.md) and the Decision [Theseus keeps a Logbook](decisions/2026-12-19-logbook.md). Required provenance citations, signatures stamped by the engine and a dream mark (☾), corrections as appended entries, sealed into the Canon when a watch ends. Host API `log`, ontology type `Logbook`, TUI log view. `spec/Logbook.tla` passes TLC, 6 mutations detected. Open question L1 added.

- Verification: the user approved the Decision [Fantasy tasks drop anchor in reality](decisions/2026-12-19-fantasy-tasks.md); now stable.

- Creation: [Fantasy tasks and lineage](architecture/fantasy-tasks.md) and its Decision (draft). Combines four independent proposals from the Philosophy team (Ship, Thread, Blueprint, Critic). Adds the run origin `origin` (waking/dream/gate) and the plank vector `plank_set` to the Ledger, splits Improvement into `motivated_by`, `practice_evidence` and `gate_evidence`, and adds `theseus why`. `spec/Fantasy.tla` passes TLC, 8 mutations detected. D2 resolved, D3 added.

- Creation: [Dreaming](architecture/dreaming.md) and the Decision [Self-improvement happens in dreams](decisions/2026-12-19-dreaming.md). Filtered a literature survey (DreamCoder, Sleep-time Compute, ACE, Auto-Dreamer, LMs Need Sleep, GEPA, Darwin Gödel Machine, Managed Agents dreaming) through the Philosophy into five stages (Replay · Abstract · Rehearse · Anticipate · Report). Split the evaluation set into a practice set and an exam set. Added `Dream` to the ontology. `spec/Dreaming.tla` passes TLC, 6 mutations detected. Open questions D1 and D2 added.

- Creation: [Self-improvement](architecture/self-improvement.md) and the Decision [Theseus improves itself, except for its keel](decisions/2026-12-19-self-improvement.md). New Charter Article 8, Keel (user decision: the hull starts in sovereign mode, but the user may choose YOLO mode at any time). Added `Procedure` and `Improvement` to the ontology. `spec/SelfImprove.tla` passes TLC (104,120 states), 5 mutations detected. Open questions R1 and R2 added.

- Creation: [The engine is rebuilt in Rust, with code mode only](decisions/2026-12-19-codemode-engine.md). Redesigned the [Harness Engine](architecture/harness-engine.md) around code mode (rules derived from the Philosophy, the host API and effect grades, journal replay, per-host-call policy). `spec/Journal.tla` passes TLC (17,821 states), 4 mutations detected. Open questions F4 and H6 added.

- Update: with user verification (`human:owner`), the worldview, the three principles of the Philosophy, the Charter, the ontology, the architecture, and the harness decisions moved to stable. Open questions (open-questions.md) stay draft.

- Update: added a visual identity to the [TUI](architecture/tui.md): a black-sailed silhouette crossing the moon, braille and block renderers, five palettes, and a Genesis sequence in which the ship is built. Mock-up at docs/tui.html.

- Update: Charter Article 6 revised: in YOLO mode even external actions are not confirmed; `guarded` mode is optional. The user verified the YOLO and TLA+ decisions (stable). Confirmed that the formal foundation also applies to user Worlds.

- Creation: top-level architecture (overview.md) and a visualization page (docs/architecture.html).

- Creation: Daedalus' Blueprint (the formal foundation principle), new Charter Article 7, Article 6 revised to YOLO (user instruction), TLA+ properties linked to each article. `spec/AgentLoop.tla` and `spec/Canon.tla` pass TLC. Decisions: YOLO execution, TLA+ as the foundation. Added the `Specification` type and the `formalizes` relation to the ontology. Added the Logician Crew.

- Creation: Harness Engine design (provider-agnostic, layered like pi), Rust decision. Open question Q1 resolved, H1–H5 added.
- Creation: first draft of the worldview. Philosophy (Ship, Thread, Charter), meta-model, relation vocabulary, World bundle structure, architecture for the stores, cultivation loop, Crew and TUI, open questions.
