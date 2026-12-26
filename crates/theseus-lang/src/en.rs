//! What the bridge says, in English.

use std::fmt::Display;

use crate::ear::Tells;
use crate::texts::*;

/// Words that hardly an English sentence is without.
const MARKS: &[&str] = &[
    "a", "an", "and", "any", "are", "be", "but", "can", "could", "do", "does", "don't", "for",
    "from", "how", "i", "i'd", "i'm", "in", "is", "it", "it's", "its", "me", "my", "not", "of",
    "on", "or", "our", "please", "should", "so", "that", "the", "them", "then", "there", "these",
    "this", "to", "was", "we", "what", "what's", "when", "where", "which", "why", "will", "with",
    "would", "you", "your",
];

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// `word` as it stands in the middle of a sentence.
fn lower(word: &dyn Display) -> String {
    let word = word.to_string();
    let mut rest = word.chars();
    let first = rest.next().map(|c| c.to_lowercase().to_string());
    first.unwrap_or_default() + rest.as_str()
}

fn wrote(n: usize) -> String {
    match n {
        1 => "wrote to a file once".into(),
        n => format!("wrote to files {n} times"),
    }
}

fn ran(n: usize) -> String {
    match n {
        1 => "ran a command".into(),
        n => format!("ran {n} commands"),
    }
}

/// `1 file`, `2 files`.
fn many(n: usize, one: &str, more: &str) -> String {
    match n {
        1 => format!("1 {one}"),
        n => format!("{n} {more}"),
    }
}

pub const TEXTS: Texts = Texts {
    own_name: "English",
    ear: Tells {
        letter: |c| c.is_ascii_alphabetic(),
        marks: MARKS,
    },
    time: Time {
        date: |month, day| format!("{} {day}", MONTHS[month.clamp(1, 12) - 1]),
        moment: "<1m",
        seconds: |n| format!("{n} s"),
        minutes: |n| format!("{n} min"),
        short_minutes: |n| format!("{n}m"),
        hours: |h, m| format!("{h}h {m:02}m"),
        days: |d, h| format!("{d}d {h}h"),
    },
    mode: Mode {
        ask: "you start every piece",
        pilot: "you start work, its parts follow",
        auto: "as pilot, with fewer questions",
        yolo: "starts work by itself",
        already: |mode, means| format!("{mode} already · {means}"),
        now: |mode, means| format!("{mode} · {means}"),
        still: |was, why| format!("still {was}: yolo could not be written down: {why}"),
        unwritten: |mode, means, why| format!("{mode} · {means}; not written down yet: {why}"),
        does_ask: "every piece of work waits until you start it, the parts of a plan too",
        does_pilot: "you start what I offer; the parts of its plan for the same goal follow by \
                     themselves",
        does_auto: "as in pilot, and /dispatch sends out all ready work without a question",
        does_yolo: "what I offer starts by itself, and so does all other ready work",
        since: |mode, at, how| format!("You are in {mode} mode, since {at} ({how})."),
        from_start: |mode| format!("You are in {mode} mode, which is how Theseus starts."),
        stopped_elsewhere: "/stop all in another window",
        in_file: |file| format!("[bridge] autonomy in {file}"),
        more: "In ask, pilot and auto, work I offer here waits until you choose Start it, and \
               ready work goes out when you say /dispatch. In pilot and auto, work that only \
               plans also starts what it plans for the same goal; its card says so. Other parts \
               wait on one card.\n\nYolo covers what I offer from then on; earlier offers keep \
               their choice, and work you stopped starts again only when you choose it. It \
               never answers a question that waits for you (a Petition), approves a change to \
               your principles (the Philosophy) or to my own core rules (the keel), or lifts a \
               spending limit.\n\nShift+Tab goes to the next mode, and asks before yolo; \
               /autonomy yolo goes to the one you name. It lasts until you close Theseus. To \
               start in one every time, put `autonomy = \"yolo\"` under `[bridge]` in \
               ~/.config/theseus/config.toml. The same line in a project's own \
               .theseus/config.toml can only make me ask more, never less.",
        yolo_begins: "yolo · I now start what I offer you here, and all ready work, without \
                      asking.",
        ignored: |file, asked, level| {
            format!(
                "This project's file {file} asks me to start in {asked} mode. I did \
                          not: only you decide that I ask less, so this is {level} mode. If you \
                          want {asked}, type /autonomy {asked}."
            )
        },
        always: |asked, file| {
            format!(
                "To start in it every time, put `autonomy = \"{asked}\"` under \
                         `[bridge]` in {file}."
            )
        },
    },
    stand: Stand {
        working: "working",
        for_your_answer: "for your answer",
        its_own_parts: "waits for its own parts",
        stopping: "stopping",
        setting_out: "setting out",
        done: "done",
        stopped: "stopped",
        in_part: "done in part",
        blocked: "blocked",
        failed: "failed",
        yours_to_start_after: |after| format!("for you to start, {after}"),
        yours_to_start: "for you to start",
        plan_first: "until the plan is complete",
        until_dispatch: "until you type /dispatch",
        no_crew_free: "until a crew is free",
        after_undone: |title, how| format!("after “{title}”, which {how}"),
        after: |title| format!("after “{title}”"),
        after_more: |title, n| format!("after “{title}” and {n} more"),
        being_stopped: "is being stopped",
        was_stopped: "was stopped",
        is_blocked: "is blocked",
        is_in_part: "is done only in part",
        under_way: "under way",
        in_line: "in line",
        unfinished: "not finished",
        draft: "draft",
        no_longer: "no longer holds",
        settled: "settled",
        unsaid: "not said whether it is settled",
    },
    parts: Parts {
        again_from: |title| format!("Start again from “{title}”"),
        start_all: |n| format!("Start all {n} of them"),
        start_this: "Start this part",
        start: |n| format!("Start its {n} parts"),
        count: |n, what| format!("{n} {what}"),
        so_far: |all, states| format!("it has {}: {states}", many(all, "part", "parts")),
    },
    ground: Ground {
        folder: "the project's folder is gone",
        records: "my records are gone",
        read_only: "I may not write here",
        full: "the disk is full",
        held: "my records are in use elsewhere",
        git_gone: "git's records are gone",
        git_held: "git is locked",
        what_folder: |at| format!("This project's folder is gone: {at}"),
        what_records: |at| format!("My records of this project are gone: {at}"),
        what_read_only: |at| format!("I may not write in {at}"),
        what_full: |at| format!("The disk is full. My records are on it, in {at}"),
        what_held: |who, at| format!("{who} is using my records and does not let go of them: {at}"),
        another_program: "Another program",
        what_git_gone: |at| format!("Git's records of this project are gone: {at}"),
        what_git_held: |at| format!("Git is locked, by {at}"),
        safe_folder: "What you see here is only on the screen now, and nothing new is kept.",
        safe_records: "They held our talk and the past work, not your own files. What you see \
                       here is only on the screen now, and nothing new is kept.",
        safe_until_now: "What was said and done until now is kept. Nothing new is.",
        safe_git_gone: "Our talk goes on and is kept. Goals and rules cannot change meanwhile.",
        safe_git_held: "What you agreed to is kept, and not in the World yet.",
        mend_folder: "Put it back and I go on. If you meant to delete it, Ctrl+C closes me.",
        mend_records: "Put them back and I go on. If you meant to delete them, close me with \
                       Ctrl+C and open me again: I begin with empty ones.",
        mend_read_only: "Let me write there again and I go on.",
        mend_full: "Make room and I go on.",
        mend_held: "Close what has them open and I go on.",
        mend_git_gone: "Put the folder back and I go on.",
        mend_git_held: "I write it as soon as that file is gone. If no git is at work here, one \
                        was cut off: delete the file.",
        waits_in_box: "Your words wait in the box, and go out once that is mended",
        moved: |to| format!("This project's folder is {to} now. I go on there."),
        taken_away: |file| {
            format!(
                "My records of this project were taken away. I begin with empty \
                             ones: {file}"
            )
        },
        others: |file| format!("Other records lie at {file} now. I go on with those."),
        another_theseus: |pid| format!("Another Theseus (process {pid})"),
        program: |name, pid| format!("The program “{name}” (process {pid})"),
        deleted: |world| {
            format!("What this project is for was deleted from {world}. Restore it from git.")
        },
        on_branch: |branch| {
            format!(
                "What this project is for is on branch {branch}. Switch to it or \
                            merge it."
            )
        },
        bring_back: |world| {
            format!(
                "What we agreed on is gone from {world}, and no branch has it. \
                             Bring it back."
            )
        },
    },
    changes: Changes {
        secret: "not shown, it may hold secrets",
        not_text: "not text",
        too_long: "too long to show",
        unread: "what it held before could not be read",
        new: "new",
        line_ends: "only how its lines end",
        empty: "empty",
        cut_off: "cut off while writing, so it may not be there",
        deleted: |name| format!("{name} (deleted)"),
        names_more: |names, n| format!("{names} and {n} more"),
        more_files: |n| format!("and {}", many(n, "more file", "more files")),
        meanwhile: |n, names| {
            format!(
                "{} changed while its commands ran, by them or by something else: {names}",
                many(n, "file", "files")
            )
        },
        not_there: "It is not there any more.",
        changed_since: "It was changed again since.",
        else_changed: "Something else changed it here. Then the work went on:",
        as_it_was: |n| format!("⋯ {}", many(n, "line as it was", "lines as they were")),
        lines_left: |n| format!("⋯ {}, not shown here", many(n, "more line", "more lines")),
        nobody_saw: "Its commands may have done it, or other work, or you: nobody saw who, so \
                     no lines are shown. Files that git is told to leave out are not looked at.",
        unnamed: |n, text| {
            format!(
                "{} not named. {text}",
                many(n, "more file is", "more files are")
            )
        },
        head_meanwhile: "Changed while its commands ran",
        not_whole: "The folder is large and was not looked over whole after a command.",
        unlooked: |n| {
            format!(
                "Nobody looked at what {} changed.",
                many(n, "command", "commands")
            )
        },
        unmissed: |n| {
            format!(
                "Whether {} deleted files is not on record.",
                many(n, "command", "commands")
            )
        },
        unkept: |n| {
            format!(
                "{} on record without the lines.",
                many(n, "write to a file is", "writes to files are")
            )
        },
        head_untold: "What cannot be told",
        nothing: "No change to a file is on record for it. Files that git is told to leave out \
                  are not looked at.",
        none_ended: "no work has ended in this talk yet; name one, such as /changes task/4",
        not_work: |arg| format!("{arg} is not work, such as task/4"),
        no_such_work: |task| format!("there is no work called {task}"),
        nothing_on_record: "nothing is on record yet",
        unreadable: "it could not be read",
    },
    first: First {
        yes: "Yes, start with this",
        earlier: "No, what I said before it",
        just_talk: "No, just talking",
        connect: "Connect a model",
        agree: "Looks right, start",
        connect_first: "Looks right, connect a model and start",
        skip: "Skip",
        again: "Try again",
        over: "Start over",
        no_line: "None, just talking",
        reword: "Change the words",
        widen: "Hold it for all work here from now on",
        narrow: "Hold it for this goal only",
        keep: "Leave it as it is",
        show: "Show the card",
        meant: "It is my answer",
        asked: "I am asking you",
        q_who: "Who is it for?",
        q_why: "What gets better when it is done?",
        q_rule: "What must it keep to, or never do?",
        q_goal: "What shall we work on?",
        q_who_before: "Who will use it first?",
        q_why_before: "What gets better when it works?",
        q_wins: "If I can't have both, which wins: easy to use, or doing more?",
        just_me: "Just me",
        my_team: "My team",
        others: "Other people",
        saves_time: "It saves time",
        earns: "It earns money",
        happy: "It makes somebody happy",
        easy_wins: "Easy to use, over doing more",
        more_wins: "Doing more, over easy to use",
        simple: "Keep it short and simple",
        as_is: "Leave what is there already as it is",
        about: "Then nothing is saved. I take one goal, ask a few short questions, and start \
                the work once you agree. So tell me one thing you want done, in your own words. \
                /help says what else you can do.",
        why_who: "Whoever it is for decides what \"good enough\" means.",
        why_why: "I check every later step against this, so I can drop work that does not help.",
        why_rule: "I hold the work to it, and need not ask you about each small choice.",
        label_why: "Why it matters",
        label_wins: "What wins",
        label_rule: "What to keep to",
        label_who: "Who it is for",
        label_goal: "First goal",
        wide: "for all work here from now on",
        narrow_only: "for this goal only",
        kept_adrift: "commit them to git, on no branch, for you have a single commit checked out",
        kept_branch: "commit them to git, on the branch you are on",
        kept_alone: "keep every earlier version of them there, with git",
        writes: |pages, world, why, kept| {
            format!(
                "Once you agree, I write this as {pages} short pages in {world}/{why} \
                         and {kept}. Then the work starts."
            )
        },
        yielded: "You wrote your project's page yourself, so I follow that. What shall we work \
                  on?",
        dropped: "I dropped it, and nothing is saved in your project. Tell me your first goal.",
        type_or_choose: "Type a message, or ↑ ↓ to choose",
        choose_or_reword: "↑ ↓ to choose, or say it another way",
        type_message: "Type a message",
        choose_or_own: "↑ ↓ to choose, or type your own",
        enter_shows: "Enter shows the card again, or type a message",
        choose_or_type: "↑ ↓ to choose, or type a message",
        change_or_agree: "↑ a line to change it · ↓ to agree",
        question_in_chat: "A question waits for you in Chat",
        card_in_chat: "What I understood waits for you in Chat",
        pick_first: "pick with ↑ ↓ first",
        can_skip: |why| format!("{why} You can also skip it."),
        how_to_agree: |agree, over| {
            format!(
                "Nothing is saved yet. Pick “{agree}” to agree, a line to \
                               change it, or “{over}” to drop it."
            )
        },
        pick_this: |choice| format!("Pick “{choice}”: words alone decide nothing"),
        pick_one: "Pick one of these with ↑ ↓",
        guide: |how| format!("These lines guide every choice I make. {how}"),
        writing: "I am writing down what we agreed on. Tell me again in a moment.",
        under_question: |meant| {
            format!("Your words wait under the question · Enter picks “{meant}”")
        },
        three_questions: "Good. Three short questions, then I start.",
        agreed_on: "What we agreed on",
        agreed: "Agreed. I hold the work to this, and ask you before I change it.",
        crew_sent: "I sent a crew to it. What comes of it shows here.",
        and: |more, last| format!("{more} and {last}"),
        tidied_one: |page| {
            format!(
                "While I committed {page}, something in your repository changed it, \
                             as a commit hook does. The work starts all the same, and what \
                             became of it is not signed in your name."
            )
        },
        tidied_more: |pages| {
            format!(
                "While I committed {pages}, something in your repository changed \
                              them, as a commit hook does. The work starts all the same, and \
                              what became of them is not signed in your name."
            )
        },
        one_of_these: "Is one of these your first goal? Or just type on.",
        is_this_type_on: "Is this your first goal? Or just type on.",
        start_with: |words| format!("Start with “{words}”"),
        before_it: |before| format!("before it: {before}"),
        is_this: "Is this your first goal?",
        answer_or_question: "Is that your answer, or do you ask me something?",
        card_waits: "Your first goal waits on its card. Nothing starts until you agree.",
        for_a_line: "Is that for a line of the card? Pick it, and trim the words before they go \
                     in.",
        understood: "This is what I understood",
        what_about: |question| format!("“{question}” What about it?"),
        skipped: "skipped",
        undecided: "not decided yet",
        e_already_begun: "the first goal is already being talked over",
        e_not_begun: "there is no first goal yet",
        e_empty: "that needs a few words",
        e_nothing_before: "there is no answer to take back",
        e_not_asked: "that question is not open",
        e_no_card: "the card is not open",
        e_nothing_to_hold: "nothing is said there that could hold",
        e_stale_card: "the card changed since you saw it; look again",
        e_out_of_place: "the first goal is not at that point",
        e_none: "there is no first goal to carry out",
        e_ignored: |page| format!("git ignores {page}, and the World is kept in git"),
        is_file: |name| format!("{name}/ is a file"),
        has_files: |name| format!("{name}/ holds other files"),
        is_ignored: |name| format!("{name}/ is ignored by git"),
        berth_now: |why, other| {
            format!("{why} now. Open me again, and what we agree on goes into {other}/.")
        },
        berth_neither: |whys| {
            format!(
                "I write what we agree on into {whys}. So no goal can begin here \
                                yet. Rename one, or open me with --world and the name of a new \
                                folder."
            )
        },
        a_file: "is a file",
        other_files: "holds other files",
        ignored: "is ignored by git",
        whys_same: |first, second, each| format!("{first}/ or {second}/, but each {each}"),
        whys_both: |first, second, why, too| format!("{first}/ or {second}/, but {why} and {too}"),
        whys_one: |at, why| format!("{at}/, but that {why}"),
    },
    rules: Rules {
        full_many: |n| {
            format!(
                "No more rules fit: you keep {n}. Every crew reads all your rules \
                            before it starts. Drop one, and this one can be kept."
            )
        },
        full_long: |n, all| {
            format!(
                "This rule is too long to keep: it takes {n} characters, and all \
                            your rules together may take {all}. Every crew reads all your rules \
                            before it starts. Said in fewer words, it can be kept."
            )
        },
        full_beside: |n, all| {
            format!(
                "This rule does not fit beside {}: together they may take {all} characters. Every crew reads all your rules before it starts. Drop one, or say this one in fewer words.",
                match n {
                    1 => "the one you keep".to_owned(),
                    n => format!("the {n} you keep"),
                }
            )
        },
        mine_back: "Put mine back",
        take_new: "Take the new words",
        leave_page: "Leave the page",
        put_back: "Put it back",
        drop: "Drop the rule",
        hold_fitting: "Hold work to what fits",
        hold: "Hold work to it",
        leave_out: "Leave it out",
        in_all: |line| format!("in all work: {line}"),
        when: |when, line| format!("when {when}: {line}"),
        besides: |page| format!("Besides the rule, {page} says:"),
        and_more: |page| format!("… and more in {page}"),
        and_lines: |n, page| format!("… and {} in {page}", many(n, "more line", "more lines")),
        header: |page, more| format!("The header of {page} holds more: {more}."),
        header_unsaid: |page| {
            format!("The header of {page} holds more, which I cannot put in words.")
        },
        goes_if_held: "That goes from the page if you hold work to it, and git keeps it.",
        goes_unless_left: |leave| {
            format!(
                "That goes from the page with any pick but “{leave}”, and \
                                   git keeps it."
            )
        },
        if_yours_back: "If you put yours back, git keeps the page as it is now.",
        if_new_words: "If you take the new words, that stays under them. If you put yours back, \
                       git keeps the page as it is now.",
        if_back_or_drop: "If you put it back or drop the rule, git keeps the page as it is now.",
        kept_in_git: "A change to its page is kept in git, so it can be undone.",
        commits_branch: |branch| {
            format!(
                "A change to its page is committed to the branch you are on, \
                                 {branch}."
            )
        },
        commits_adrift: "A change to its page is committed to no branch: you have a single \
                         commit checked out.",
        commits_here: "A change to its page is committed to what you have checked out.",
        not_picked: |n| match n {
            1 => "This project has a rule that you did not pick here".into(),
            n => format!("This project has {n} rules that you did not pick here"),
        },
        stays_on_page: "If you hold work to it, all of that stays on the page.",
        somebody_else: "Somebody else may have written this. No work is held to it unless you \
                        pick that.",
        is_held: "Work is held to this rule.",
        page_changed: |rule| {
            format!(
                "Somebody changed this page. Work is held to what you picked: \
                               {rule}"
            )
        },
        not_held: "You did not pick this rule here, so no work is held to it.",
        page_gone: "The page of a rule you keep is gone",
        page_was_changed: "Somebody changed the page of a rule you keep",
        still_held: "Work is still held to what you picked.",
        you_picked: |rule| format!("You picked: {rule}"),
        page_says: |rule| format!("The page says: {rule}"),
        now_in: |page| format!("What it says now is in {page}"),
    },
    act: Act {
        start_it: "Start it",
        not_yet: "Not yet",
        approve: "Approve",
        reject: "Reject",
        try_again: "Try again",
        read_it: "Read it",
        why: "Why",
        talk_over: "Talk it over",
        why_it_asks: "Why it asks",
        write_answer: "Write an answer…",
        in_words: "Answer in words…",
        something_else: "Something else…",
        change_it: "Change it",
        just_talking: "Just talking",
        answer_with_this: "Answer with this",
        reject_saying: "Reject, and say this",
        say_why_not: "Say why not…",
        reject_it: "Reject it",
        keep_waiting: "Keep it waiting",
        approve_word: "approve",
        reject_word: "reject",
        continue_it: "Continue",
        stop_it: "Stop it",
        start_again: "Start it again",
        show_changes: "Show changes",
        yes: |word| format!("Yes, {}", lower(word)),
        start: |title| format!("Start “{title}”"),
        resend: "Send it again",
        all_help: "Every command, view and key",
        show_parts: "Show its parts",
    },
    ask: Ask {
        enter_picks: |button| format!("Enter picks “{button}” · Esc leaves it"),
        pick_with_arrows: |first| {
            format!(
                "Pick “{first}” with ← → and Enter: words alone decide \
                                   nothing"
            )
        },
        sent_as_talk: "Sent as talk · the question still waits for your pick",
        has_answer: "That question has its answer · your words are back in the box",
        settled: "What your draft was for is settled · your words are back in the box",
        waits_for_answer: |title| format!("“{title}” waits for your answer"),
        yes_or_no: |words| format!("Is “{words}” a yes or a no?"),
        answer_this: |words| format!("Answer “{words}”?"),
        not_sent: |words| format!("“{words}” was not sent"),
        until_you_pick: |question| {
            format!("Nothing is sent until you pick. The question: {question}")
        },
        answered_already: |question| format!("This question has its answer: {question}"),
        none_of_its: "These words are none of its choices. The work gets them as they are.",
        shall_start: |role, title, why| format!("Shall the {role} start on “{title}”? {why}"),
        asked_to_check: "You asked me to check with you before any work starts.",
        goal_is_over: |goal| {
            format!(
                "It serves “{goal}”, which was reached or dropped, so I ask \
                               first."
            )
        },
        goal_not_agreed: |goal| {
            format!(
                "It serves “{goal}”, which is not part of a plan you agreed \
                                  to, so I ask first."
            )
        },
        exam: |score, before| format!("exam {score}, baseline {before}"),
        no_exam: "no exam",
        on_branch: |branch, commit, line| {
            format!(" It is branch {branch} ({commit}); approving lands it on {line}.")
        },
        passed: |layer, id, title, exam, place, expected| {
            format!(
                "{layer} change {id} \"{title}\" passed its gates ({exam}).{place} \
                         Expected: {expected} Answer `approve` to apply it."
            )
        },
        regressed: |layer, id, title| {
            format!(
                "{layer} change {id} \"{title}\" regressed on real runs. Answer \
                            `approve` to roll it back."
            )
        },
        hull_mode: |mode, why| {
            format!(
                "Theseus asks to switch the hull mode to {mode}. {why} Answer \
                            `approve` to switch."
            )
        },
        leaked: |item, id, title| {
            format!(
                "The canary of exam item {item} appeared in {id} \"{title}\", which is \
                         quarantined. The item may have leaked; answer `approve` once it is \
                         replaced."
            )
        },
    },
    change: Change {
        pick_first: "pick with ← → first",
        one_as: "/proposals opens the first; name another as proposal/3",
        none_waits: "No changes are waiting for you.",
        no_such: |id| format!("there is no {id}"),
        no_line_yet: |id| format!("{id} is decided, but no line of the log says so yet"),
        add: |title| format!("Add “{title}”"),
        retire: |title| format!("Retire “{title}”"),
        change: |title| format!("Change “{title}”"),
        being_written: "You approved it. It is being written into the World",
        not_in_yet: "You approved it, but it is not in the World yet",
        only_you: "Only you can change this",
        more_wait: |n| match n {
            1 => "1 more change waits".into(),
            n => format!("{n} more changes wait"),
        },
        tag_written: "Being written into the World · ",
        tag_only_you: "Only you decide · ",
        reject_bare: "Reject it, without a reason? It is final.",
        reject_because: |why| format!("Reject it, because “{why}”? It is final."),
        was_rejected: |title| format!("rejected · {title}"),
        altered: " · not word for word: a git hook or filter changed it",
        is_in: |but, title| format!("in the World{but} · {title}"),
        not_applied: |why, title| format!("not applied: {why} · {title}"),
        all_read: " ↑ all read · ",
        more_below: |n| format!(" ↓ {n} more · "),
        replaced_by: |page| format!("replaced by {page}"),
        stands_on_it: "The project stands on this, and only you can change it",
        writing: "You approved it, and it is being written into the World. The hooks of its git \
                  may take a while.",
        failed: |why| format!("✗ Approved, but not in the World yet: {why}"),
        baseless: "It is from before Theseus kept the text a change was made against, so nobody \
                   can tell whether the file changed since. It can only be rejected; have it \
                   proposed again.",
        stale: "The file changed after this was proposed, so approving it will be refused. \
                Reject it, and ask for it again.",
        by_you: "You asked for this",
        by_theseus: "Theseus proposed this in your talk",
        by_dream: "Theseus thought of this while you were away",
        by_crew_at: |title| format!("The crew at work on “{title}” proposed this"),
        by_crew: "A crew proposed this",
        unreadable: "the change cannot be read",
        new_file: " · a new file",
        same_said: "It is written differently, and says the same. Why shows how.",
        about_page: "About the page",
        its_header: "Its header, which I cannot put in words",
        what_changes: "What changes ",
        as_they_were: |n| format!("⋯ {n} lines as they were"),
        op_add: "create",
        op_retire: "deprecate",
        op_change: "update",
    },
    keys: Keys {
        other_talk: "Other talk",
        other_result: "Result from another talk",
        original_talk: "open original talk",
        report_missing: "No report was left.",
        report_error: "Could not read the report. Try again.",
        read_it: "read it",
        approve: "approve · it is final",
        try_again: "try again",
        reject_read: "read it once more, then reject",
        reject: "reject · it is final",
        write: "write",
        leave_it: "leave it",
        its_page: "its page",
        the_list: "back to the list",
        why: "why",
        choose: "choose",
        read: "read",
        go: "move",
        back: "back",
        where_to_go: "↑ goes to a step to open, ← → to what can be done",
        show_it: "show it",
        answer_final: "answer · it is final",
        do_it: "do it",
        fold: "fold",
        show_all: "show all of it",
        open_part: "open the part",
        clear: "clear",
        aside: "set aside",
        run: "run",
        on_card: "put it on the card",
        decides_nothing: "send · it decides nothing",
        send: "send",
        new_line: "new line",
        stays_open: "send · it stays open",
        read_send: "read it once more, then send",
        correct_it: "append a correction · the entry stays as written",
        examples: "examples",
        commands: "commands",
        stop: "stop",
        pick: "pick",
        answer_flag: "answer ⚑",
        scroll: "scroll",
        unfold: "unfold",
        open: "open",
        read_first: "read it first",
        which_record: "which record",
        correct: "correct",
        day: "day",
        latest: "latest",
        views: "views",
        quit: "quit",
        what_changed: "what changed",
        goes_with: "what it goes with",
        open_it: "open it",
    },
    page: Page {
        serves: |to| format!("It serves {to}"),
        served_by: |to| format!("It is served by {to}"),
        part_of: |to| format!("It is part of {to}"),
        has_part: |to| format!("A part of it is {to}"),
        is_a: |to| format!("It is a kind of {to}"),
        depends_on: |to| format!("It depends on {to}"),
        blocks: |to| format!("It blocks {to}"),
        grounded_in: |to| format!("It rests on {to}"),
        grounds: |to| format!("It is the ground for {to}"),
        derived_from: |to| format!("It comes from {to}"),
        embodies: |to| format!("It puts into practice {to}"),
        extends: |to| format!("It extends {to}"),
        evidences: |to| format!("It is evidence for {to}"),
        contradicts: |to| format!("It contradicts {to}"),
        produces: |to| format!("It produces {to}"),
        governed_by: |to| format!("It keeps to {to}"),
        is_called: |title| format!("It is called “{title}”"),
        is_described: |about| format!("It is described as “{about}”"),
        remark: |remark| format!("It has a remark: “{remark}”"),
        also_says: |name, value| format!("It also says {name}: {value}"),
        is_an: |ty| format!("It is an {ty}"),
        is_a_type: |ty| format!("It is a {ty}"),
        holds_once_agreed: "It holds from now on, once you agree",
        draft: "It is a draft",
        settled: "It counts as settled",
        no_longer: "It no longer holds",
        takes_its_place: |to| format!("{to} takes its place"),
        vouched: |by, at| format!("It says that {by} vouched for it at {at}"),
        wrote: |by, at| format!("It says that {by} wrote it at {at}"),
        goes_with: "it goes with",
        goes_as: |to, rel| format!("It goes with {to}, as “{rel}”"),
        vision: "Everything else is for this",
        epoch: "It is for the long run",
        voyage: "It is for the near future",
        project_for: |words| format!("The project is for this: “{words}”"),
        due: |day| format!("It is due on {day}"),
        measured_by: "it is measured by",
        measured: |name, now, aim, unit| {
            format!("It is measured by {name}: {now} now, {aim}{unit} wanted")
        },
        holds_to: |words| format!("The words it holds to: “{words}”"),
        taken_as: |words| format!("Theseus takes it as: {words}"),
        all_work: "It holds for all work",
        holds_when: |when| format!("It holds when: {when}"),
        role_model: |model| format!("Its crews think with {model}"),
        role_fallback: |models| format!("Where that model fails, with {models}"),
        role_all: "Its crews may do everything that crews can do",
        role_grant: |what| format!("Its crews may use {what}"),
        role_turns: |n| format!("Its crews may ask their model at most {n} times"),
        role_words: |words| format!("Work goes to it by these words: {words}"),
        role: |name| format!("role {name}"),
        outside: |to| format!("“{to}” (outside the World)"),
        no_page: |id| format!("“{id}” (no such page)"),
        person: |who| format!("{who}, a person,"),
        days: "for the next days · ",
        long_term: "long-term · ",
        confirmed: |by, day| format!("confirmed by {by} on {day}"),
        unconfirmed: "not confirmed by anybody yet",
    },
    record: Record {
        answered: |question, answer| format!("You answered “{question}”: {answer}"),
        agreed_add: |page, rest| format!("You agreed to add {page}{rest}"),
        agreed_retire: |page, rest| format!("You agreed to retire {page}{rest}"),
        agreed_change: |page, rest| format!("You agreed to change {page}{rest}"),
        retried_add: |page, rest| format!("You had it tried again to add {page}{rest}"),
        retried_retire: |page, rest| format!("You had it tried again to retire {page}{rest}"),
        retried_change: |page, rest| format!("You had it tried again to change {page}{rest}"),
        refused_add: |page, rest| format!("You said no to adding {page}{rest}"),
        refused_retire: |page, rest| format!("You said no to retiring {page}{rest}"),
        refused_change: |page, rest| format!("You said no to changing {page}{rest}"),
        failed_add: |page, why| format!("{page} was not added{why}"),
        failed_retire: |page, why| format!("{page} was not retired{why}"),
        failed_change: |page, why| format!("{page} was not changed{why}"),
        came_add: |page, rest| format!("{page} {rest}"),
        came_retire: |page, rest| format!("The retiring of {page} {rest}"),
        came_change: |page, rest| format!("The change to {page} {rest}"),
        goal_set: |goal| format!("The goal you set, {goal}"),
        goal_reached: |goal| format!("The goal you said is reached, {goal}"),
        goal_dropped: |goal| format!("The goal you dropped, {goal}"),
        goal_reopened: |goal| format!("The goal you took up again, {goal}"),
        you_set: |goal| format!("You set a goal: {goal}"),
        you_reached: |goal| format!("You said a goal is reached: {goal}"),
        you_dropped: |goal| format!("You dropped a goal: {goal}"),
        you_reopened: |goal| format!("You took up a goal again: {goal}"),
        put_back: |page| format!("You had the page of {page} put back"),
        it_is_in: "It is in the World",
        is_in: "is in the World",
        not_applied: "was not applied",
        not_in_yet: "is not in the World yet",
        altered: "It is not word for word what was approved: a git hook or filter changed it on \
                  the way, so read it as it is now",
    },
    picture: Picture {
        again_one: |tag, n| {
            format!(
                "{tag}, sent earlier, goes along again: a picture goes with the {n} \
                            messages after its own"
            )
        },
        again_many: |all, n| {
            format!(
                "{all} pictures sent earlier go along again: a picture goes with \
                             the {n} messages after its own"
            )
        },
        gone_one: |tag, why| format!("{tag}, sent earlier, is not shown again: {why}"),
        gone_many: |all, why| format!("{all} pictures sent earlier are not shown again: {why}"),
        without: |tag, why| format!("without {tag}: {why}"),
        with: |tags| format!("with {tags}"),
        with_if: |tags| format!("with {tags}, if its model takes pictures"),
        old: "only the latest pictures are sent again",
        spent: |n| format!("a picture goes only with the {n} messages after its own"),
        past: "that part of the conversation is not sent any more",
        unasked: "it was started by itself, on a provider that was not sent it before",
        blind: |name| format!("{name} takes no pictures"),
    },
    why: Why {
        standing: |mode, at, how, id| format!("you set {mode} at {at} with {how} ({id})"),
        started_part: |work, at| format!("you started this part of {work} at {at}"),
        started_plan: |work, at| format!("you started {work} and what it plans at {at}"),
        gone_since: "it is gone since",
        dropped_since: "it was dropped since",
        called_now: |title| format!("it is called “{title}” now"),
        unreadable: |cite| format!("{cite} — the records cannot be read"),
        records_behind: "The records behind it",
        you_said: "you said",
        reached: "reached",
        dropped: "dropped",
        open: "not decided yet",
        not_here: |id| format!("{id} — not on record here"),
        no_record: |id| format!("{id} — not a record kept here"),
        answered: |at| format!("answered {at}"),
        needs_you: "needs you",
        question: "question",
        answer: "answer",
        asked_by: |exec, seq| format!("asked by {exec}#{seq}"),
        proposed_by: |exec, seq| format!("proposed by {exec}#{seq}"),
        said_at: |id, at| format!("{id} · you said it at {at}"),
        words: "words",
        in_briefing: "in its briefing",
        before_step: |step| format!("before step {step}"),
        heard_by: |run, task, how, at| format!("by {run} of {task} {how}, {at}"),
        heard: "heard",
        it_said: "it said",
        then_ran: |exec| format!("then it ran {exec}"),
        theseus_as: |message| format!("Theseus, as {message}"),
        went_to: "went to",
        said_to: |task| format!("said to {task}"),
        above: |id| format!("{id} (above)"),
        night_watch: "night watch",
        day_watch: "day watch",
        text: "text",
        corrects: "corrects",
        cites: |cite| format!("cites {cite}"),
        rejected: "rejected",
        in_world: "in the World",
        then_refused: "approved, then refused",
        not_in_yet: "approved, not in the World yet",
        because: "because",
        you: "you",
        decided_by: |verdict, by, at, why| format!("{verdict} by {by} {at}{why}"),
        decided: "decided",
        commit: "commit",
        stopped: "stopped",
        header: "header",
        before: "before",
        held: "held until you answer; it has not run",
        never_answered: "never answered; the work was stopped",
        runs_later: "answered; it runs when the step goes on",
        not_in_journal: "not in the journal yet",
        of_dream: " · ☾ dream",
        of_gate: " · gate",
        since: |at| format!("since {at}"),
        exec: "exec",
        outcome: "outcome",
        planks: "planks",
        more: |n| format!(" · {n} more"),
        journal: "journal",
        no_calls: "no calls yet",
        calls: |n, those| format!("{} · {those}", many(n, "call", "calls")),
        card: "card",
        ended_as: |how| format!("ended ({how})"),
        ended: "ended",
        running: "running",
        answers: "answers",
        world: "world",
        other_world: |world, shown| format!("the run read {world}; shown against {shown}"),
        no_run: |id| {
            format!("{id} ran outside a run: it serves no Task, and the thread stops here")
        },
        task: |title, how, id| format!("Task {title} · {how} · {id}"),
        role: "role",
        held_to: "held to",
        as_of: |commit| format!("as of commit {commit}"),
        order: "order",
        started: "started",
        since_then: "since",
        serves: |goal| format!("serves {goal}"),
        names_today: "by today's names: git no longer has that commit",
        names: "names",
        asked: "asked",
        offered: "offered",
        added: "added",
        planned: "planned",
        not_yet: "not yet",
        standing_order: "a standing order",
        talk_by: |message, at, by| format!("talk/{message} · {at} · by {by}"),
        by_you: |at| format!("{at} · by you"),
        tries: "tries",
        again: |of| format!("{of} again"),
        part_of: "part of",
        spend: "spend",
        no_goal_yet: "there is no goal yet",
        no_concept: |id| {
            format!(
                "{id} is not a concept in this World: the thread breaks at its \
                             first knot"
            )
        },
        breaks: |top, visions| {
            format!("the thread breaks: nothing above {top} leads to the Vision ({visions})")
        },
        no_vision: |top| format!("there is no Vision yet: the thread stops at {top}"),
        tokens_out: |budget, spent, limit, turns| {
            format!(
                "the {budget} token budget ran out: {spent} of {limit} tokens, \
                             after {turns} turns"
            )
        },
        cost_out: |budget, spent, limit, turns| {
            format!(
                "the {budget} cost budget ran out: {spent} of {limit}, after {turns} \
                           turns"
            )
        },
        spend_out: |turns, spend| format!("a spend budget ran out after {turns} turns: {spend}"),
        tokens_of: |spent, limit, percent| format!("{spent} / {limit} tokens ({percent}%)"),
        tokens: |n| format!("{n} tokens"),
        no_price: "no price",
        unpriced: |cost, n| format!("{cost} + {n} unpriced"),
        requests: |n| many(n, "request", "requests"),
        report: |status, summary| format!("report {status} — {summary}"),
        returned: |value| format!("returned {value}"),
        approved: "approved",
        usage: "/why <exec/N | petition/N | proposal/N | log/N | task/N | plank@vN | concept>",
        end_stop: "stop",
        end_concluded: "concluded",
        end_budget: "budget",
        end_aborted: "aborted",
        end_error: "error",
        sent_at: |id, at| format!("{id} · you sent it from a talk at {at}"),
        picked_on: |card, exec| format!("picked on {card}: offered by {exec}"),
        pasted_words: |words, message| format!("“{words}” (pasted) · {message}"),
        shield: "shield",
    },
    ended: Ended {
        no_reason: "it gave no reason",
        last_words: |last| format!("it ended without a report. Its last words: “{last}”"),
        last_step: |error| format!("it ended without a report. Its last step failed: {error}"),
        without_a_word: "it ended without a report, and without a word",
        budget_out: "a budget ran out",
        stays_and_goes_on: |task| {
            format!(
                "What it did stays: /again {task}, or a word to Theseus, \
                                    takes it up from there."
            )
        },
        stays: "What it did stays.",
    },
    card: Card {
        nobody_knows: "nobody knows how it went",
        refused: |why| format!("it was refused: {why}"),
        was_done: "it was done",
        to_look_at: "to look at",
        you_chose: |button, line, came| format!("you chose “{button}” ({line}) · {came}"),
        you_said_not_now: "you said not now",
        undecided: "not decided",
        open_it: "Open it",
        not_now: "Not now",
        pick_one: "Pick one",
        passed: "you were offered something else since",
        declined: "you said not now · ask me if you want it after all",
        done: "done",
        under_way: "under way",
        cut_off: "you chose this, but I stopped before I could say how it went. Look before you \
                  choose it again",
        elsewhere: "another Theseus window is answering this",
        plans: "it plans the work, and starts what it plans",
        said_pasted: |words| format!("“{words}” (pasted)"),
        said: "you said",
        added: "Theseus also tells the crew",
        you_stopped: "you stopped it; what it did until then stays",
        replaced_below: "replaced by the card below",
        replaced_later: |title| format!("replaced by “{title}”, in a later talk"),
        serves: |goal| format!("serves {goal}"),
        put_off: " · you said not yet",
        by_yolo: " · started by yolo",
        comes: |after| format!("comes {after}"),
        waits_answer: "waits for your answer",
        at_work: |oars| format!("{oars} at work"),
        who_does: |who| format!("{who} does it"),
        report_below: |status| format!("{status} · its report is below"),
        other_goal: |goal| format!(" · for another goal: {goal}"),
        starts_again: |how| format!(" · {how}, starts again"),
        after: |title, how| format!(" · after “{title}”, which {how}"),
        one_part: |title| format!("“{title}” was split up, and one part waits for you"),
        more_parts: |title, n| format!("“{title}” was split up, and {n} parts wait for you"),
        start_line: |id| format!("/start {id} starts it"),
        you_chose_it: |button, came| format!("you chose “{button}” · {came}"),
    },
    budget: Budget {
        daily_tokens: |spent, limit| {
            format!("the daily token budget ran out: {spent} of {limit} tokens spent")
        },
        task_tokens: |spent, limit| {
            format!("the task token budget ran out: {spent} of {limit} tokens spent")
        },
        run_tokens: |spent, limit| {
            format!("the run token budget ran out: {spent} of {limit} tokens spent")
        },
        daily_cost: |spent, limit| {
            format!("the daily cost budget ran out: ${spent:.4} of ${limit:.4} spent")
        },
        task_cost: |spent, limit| {
            format!("the task cost budget ran out: ${spent:.4} of ${limit:.4} spent")
        },
        run_cost: |spent, limit| {
            format!("the run cost budget ran out: ${spent:.4} of ${limit:.4} spent")
        },
        daily: "daily",
        task: "task",
        run: "run",
        no_day_limit: "A day has no limit in dollars now.",
        day_limit: |most, spent| {
            format!("The limit is ${most:.2} a day now. Spent today: {spent}.")
        },
        spent_today: |spent| format!("Spent today: {spent}"),
        left_none: "Left today: no limit is set",
        left: |left| format!("Left today: {left}"),
        who_spent: "Who spent it",
        of_dreams: |used| format!("\x20 of it dreams: {used}"),
        limits: "Limits",
        a_day: |most| format!("\x20 a day: {most}"),
        a_task: |most| format!("\x20 a task: {most}"),
        a_run: |most| format!("\x20 a run: {most}"),
        day_begins: |at| format!("A day begins at {at} on your clock."),
        picked: "You set the limit of a day here. To change it, say so.",
        other_limits: |file| format!("For a task or a run, write one under [budget] in\n{file}"),
        to_limit: |file| format!("To set a limit, write it under [budget] in\n{file}"),
        limits_in: |files| format!("The limits are under [budget] in\n{files}"),
        over: |first, rest| format!("{first} over {rest}"),
        nothing: "nothing",
        tokens_cost: |tokens, cost| format!("{tokens} tokens, ${cost:.2}"),
        tokens_at_least: |tokens, cost| format!("{tokens} tokens, at least ${cost:.2}"),
        tokens_unpriced: |tokens| format!("{tokens} tokens, price not known"),
        tokens: |n| format!("{n} tokens"),
        tokens_or: |n, cost| format!("{n} tokens or ${cost:.2}"),
        tokens_and: |n, cost| format!("{n} tokens · ${cost:.4}"),
        mend: |why| format!("I can't read {why}\nMend it there, then try again."),
        turns_set: |turns, by| {
            format!(
                "it took all {} that {by} allows; raise that or take it out to allow more",
                many(turns, "turn", "turns")
            )
        },
        turns_old: |turns| {
            format!(
                "it was cut off after {}, by a limit that Theseus had then and has no more",
                many(turns, "turn", "turns")
            )
        },
        turns: |n| many(n, "turn", "turns"),
        either: |cap, turns| format!("{cap} or {turns}"),
        within: |spent, cap| format!("{spent} of {cap} tokens"),
        they_may_use: |used, most| format!("{used} of the {most} they may use"),
        none: "no limit",
    },
    model: Model {
        refused: "the model refused the request",
        aborted: "aborted",
        auth: |said| format!("authentication failed: {said}"),
        rate_limited: |said| format!("rate limited: {said}"),
        http: |status, said| format!("http {status}: {said}"),
        provider: |said| format!("provider error: {said}"),
        protocol: |said| format!("protocol error: {said}"),
        transport: |said| format!("transport error: {said}"),
        config: |said| format!("config error: {said}"),
    },
    can: Can {
        goal_first_button: "Start with this",
        goal_first_says: |goal| format!("Your first goal: {goal}"),
        goal_first_note: "Three short questions come first. Nothing is written into the \
                          project, and no work starts, until you agree to what I understood.",
        goal_button: "Set the goal",
        goal_says: |goal| format!("Make {goal} a goal of the project"),
        goal_note: "Work can serve it from then on. It is written into the project and saved.",
        goal_soon_says: |goal| format!("Make {goal} the goal for the next days"),
        goal_soon_note: "It is written into the project and saved. When crews are sent, work \
                         for it goes without asking you again, unless the mode is ask.",
        goal_done_button: "It is reached",
        goal_done_says: |goal| format!("Mark the goal {goal} as reached"),
        goal_done_note: "Work under way goes on, and no new work is for it. It stays on record, \
                         and can be taken up again.",
        goal_drop_button: "Drop the goal",
        goal_drop_says: |goal| format!("Drop the goal {goal}"),
        goal_drop_note: "Work under way goes on, and no new work is for it. It stays on record, \
                         and can be taken up again.",
        goal_reopen_button: "Take it up",
        goal_reopen_says: |goal| format!("Take up the goal {goal} again"),
        goal_reopen_note: "Work can serve it again.",
        keep_button: "Always",
        keep_says: |rule| format!("Always, {rule}"),
        keep_note: "Nothing starts now. Work that starts after your pick is held to it.",
        forget_button: "Drop it",
        forget_says: |rule| format!("No longer hold work to {rule}"),
        forget_note: "Work under way still follows it.",
        open_it: "Open it",
        open_proposal_says: |change| format!("The change to {change}, to read and decide on"),
        open_them: "Open them",
        open_proposals_says: "The changes that wait for your yes or no",
        answer_button: "Answer with this",
        answer_says: |answer| format!("Answer {answer}"),
        answer_note: "The work that asked goes on with it. An answer stays as it is.",
        dispatch_button: "Send crews",
        dispatch_says: "Send crews to the tasks that are ready",
        dispatch_note: "Work offered in a talk still waits for your own choice.",
        start_button: "Start it",
        start_says: |work| format!("Start {work}"),
        start_note: "A crew takes it up at once, and tells you here how it went.",
        start_parts_button: "Start them",
        start_parts_says: |parts| format!("Start the parts of {parts}"),
        start_parts_note: "Crews take them up at once, as many as may work side by side.",
        task_button: "Start now",
        task_says: |work| format!("Start a crew on {work} right away"),
        tell_button: "Tell it",
        tell_says: |told| format!("Tell {told}"),
        tell_note: "It hears this after the step it is on, and answers on the page of the work.",
        stop_button: "Stop it",
        stop_says: |work| format!("Stop {work}"),
        stop_note: "What it did so far stays. It cannot go on later, only start again.",
        stop_all_button: "Stop all",
        stop_all_says: "Stop all work, also what waits for an answer",
        stop_all_note: "Nothing goes on until you say so. What was done so far stays. Work that \
                        had begun cannot go on later, only start again; the rest waits for you \
                        to start it. If yolo is on, it ends too.",
        resume_button: "Go on",
        resume_says: "Go on with the work that was cut off",
        resume_note: "It goes on from where it was.",
        again_button: "Try again",
        again_says: |work| format!("Try {work} once more"),
        again_note: "It starts over, or goes on from where a limit ended it. What was done \
                     before stays.",
        show_it: "Show it",
        show_budget_says: "What was spent today, and the limits",
        budget_day_button: "Set the limit",
        budget_day_says: |most| format!("Spend at most {most} a day"),
        budget_day_note: |midnight| {
            format!(
                "At the limit all work stops, and my answers too, until \
                                  {midnight}, when a new day is counted, or until you set a \
                                  higher one with /budget day. A model whose price I do not \
                                  know is not counted."
            )
        },
        budget_none_button: "No limit",
        budget_none_says: "Spend as many dollars a day as the work takes",
        open_models_says: "Connect a model or an account, or choose another model",
        show_crew_says: "Who does the work, and what each may do",
        autonomy_ask_button: "Switch to ask",
        autonomy_ask_says: "Wait until you start each piece of work, the parts of a plan too",
        autonomy_ask_note: "Work under way goes on.",
        autonomy_pilot_button: "Switch to pilot",
        autonomy_pilot_says: "Wait until you start what I offer; the parts of its plan for the \
                              same goal follow by themselves",
        autonomy_pilot_note: "Parts for another goal wait for you.",
        autonomy_auto_button: "Switch to auto",
        autonomy_auto_says: "As in pilot, and /dispatch sends out all ready work without a \
                             question",
        autonomy_auto_note: "What I offer still waits for you. The limits on what it may use \
                             stay.",
        autonomy_yolo_button: "Switch to yolo",
        autonomy_yolo_says: "Start all work, also whatever I offer in a talk, without asking you",
        yolo_asks: "I still ask when work has a question, and before changing what the project \
                    knows or is for, my core rules, or a spending limit. To leave: Shift+Tab, \
                    or /autonomy pilot.",
        autonomy_show_says: "How much I may do by myself",
        improve_auto_button: "Apply them",
        improve_auto_says: "Change my own program by myself once the tests pass",
        improve_auto_note: "Every change is on record and can be taken back.",
        improve_ask_button: "Ask me first",
        improve_ask_says: "Change my own program only when you approve it",
        improve_ask_note: "What was changed so far stays.",
        improve_show_says: "How I may change my own program",
        dream_now_button: "Dream now",
        dream_now_says: "Look back over the finished work now, and write down what can be done \
                         better",
        dream_now_note: "It uses the model, within the limit set for it, and gives way when you \
                         write to me.",
        dream_off_button: "Stop dreaming",
        dream_off_says: "Stop looking back over finished work while you are away",
        dream_off_note: "What was learned stays.",
        dream_on_button: "Dream again",
        dream_on_says: "Look back over finished work while you are away, and learn from it",
        dream_on_note: "It uses the model, within the limit set for it.",
        log_seal_button: "Close the day",
        log_seal_says: "Close the newest day of the logbook and save it as a page of the project",
        log_seal_note: "A day is closed once; this cannot be undone.",
        new_button: "Start fresh",
        new_says: "Begin a new conversation",
        new_note: "This one is kept on record, but I start without it.",
        back_button: "Go back",
        back_says: |talk| format!("Go back to the talk that began with {talk}"),
        back_note: "This one is kept too.",
        open_knowledge_says: "What I know and believe about the project",
        open_goals_says: "The goals, and the work that serves each",
        open_work_says: "What needs you, and what the crews are doing",
        open_history_says: "What happened, and when",
        read_says: |page| format!("{page}, in full"),
        history_says: |page| format!("How {page} changed, and why"),
        fonts_install_button: "Install fonts",
        fonts_install_says: "Install the fonts that are missing here, so that Korean text and \
                             every sign show",
        fonts_install_note: "At most 5 MB, into your own font folder. The settings of the \
                             terminal stay as they are.",
        fonts_show_says: "Which characters have no font here, and what to do about boxes \
                          instead of letters",
        fonts_korean_button: "Show the change",
        fonts_korean_says: "How to bring Korean letters closer together in this terminal, when \
                            they stand too far apart",
        fonts_korean_note: "It shows the exact change to the settings, and makes it only when \
                            that is picked.",
        fonts_undo_button: "Take it back",
        fonts_undo_says: "Take back what Theseus changed for Korean letters",
        fonts_undo_note: "The fonts made for it go too. What you changed yourself stays.",
        changes_button: "Show changes",
        changes_says: |work| format!("The files {work} changed, line by line"),
        why_says: |what| format!("The reason behind {what}"),
        why_note: "Work that was split up also shows its parts, and what each one waits for.",
        crew_of: |title| format!("the crew of “{title}”"),
        parts_of: |title, parts| format!("“{title}”: {parts}"),
        once_more: "once more",
        for_goal: |goal| format!("for another goal: {goal}"),
        answer_to: |answer, question| format!("“{answer}” to “{question}”"),
        none_of_its_choices: "These words are none of its choices. The work gets them as they \
                              are. An answer stays.",
        you_pasted: |words| format!("You pasted “{words}”."),
        pasted_this: "You pasted this.",
        by: |day| format!("by {day}"),
        done_when: |words| format!("done when “{words}”"),
        in_all_work: |words| format!("in all work: “{words}”"),
        when: |when, words| format!("when {when}: “{words}”"),
        i_take_it: |means| format!("I take it as: {means}"),
        takes_place: |old| format!("It takes the place of: {old}"),
        also_pasted: "Some of these words also stand in what you pasted that I read in this talk.",
        also_in_file: "Some of these words also stand in a file that I read in this talk.",
        also_in_page: "Some of these words also stand in a page of the project that I read in \
                       this talk.",
        kept_in_git: |world| {
            format!(
                "Your pick is written to {world}/always/ and kept in git, so it \
                              can be undone."
            )
        },
        committed_to: |world, branch| {
            format!(
                "Your pick is written to {world}/always/ and committed to the \
                               branch you are on, {branch}."
            )
        },
        committed_loose: |world| {
            format!(
                "Your pick is written to {world}/always/ and committed to no \
                                  branch: you have a single commit checked out."
            )
        },
        language_ko_button: "Use Korean",
        language_ko_says: "Show my buttons and notices in Korean",
        language_note: "It stays so until you change it. You can go on writing in any language.",
        language_en_button: "Use English",
        language_en_says: "Show my buttons and notices in English",
        language_auto_button: "Follow my words",
        language_auto_says: "Show my buttons and notices in the language you write in",
        language_auto_note: "One line in another language changes nothing.",
        language_show_says: "Which language my buttons and notices are in, and why",
        talk_says: |work| format!("The talk that {work} came from"),
        shield_on_button: "Turn it on",
        shield_on_says: "Keep what crews run from changing my records, settings and program, \
                         and from reading your sign-ins",
        shield_on_note: "It is so for all your projects until you turn it off. What runs now \
                         goes on as it began. sudo and your desktop session are out of their \
                         reach then; files, builds and the network stay as they are.",
        shield_off_button: "Turn it off",
        shield_off_says: "Let what crews run change whatever you can, my records and settings too",
        shield_off_note: "It is so for all your projects. What runs now goes on behind it until \
                          it is done.",
        shield_show_says: "Whether crews are kept from what is mine, and what stays open",
        panel_hide_button: "Hide it",
        panel_hide_says: "Hide the panel beside the talk that shows what is under way",
        panel_hide_note: "A line above the box tells it in short instead. This lasts until you \
                          close Theseus.",
        panel_show_button: "Show it",
        panel_show_says: "Show what is under way beside the talk again, where the window is \
                          wide enough",
        panel_show_note: "This lasts until you close Theseus.",
    },
    talk: Talk {
        picture_waits: |blind| {
            format!(
                "your message has a picture, and {blind}; it is answered once a \
                                model that does is connected"
            )
        },
        picture_not_sent: |blind| format!("{blind}, and this message has one"),
        no_model: |why| format!("no model is connected. {why}"),
        no_task: |id| format!("there is no {id}"),
        ended_already: |title| format!("“{title}” has ended already"),
        ended_itself: |title| format!("“{title}” has just ended on its own"),
        not_work: "that is a conversation, not work; /stop alone stops an answer",
        dreaming: "that is Theseus dreaming; /dream off stops it",
        nothing_to_stop: |title| format!("“{title}” has not started, so there is nothing to stop"),
        never_started: |title| format!("“{title}” never started: a newer card took its place"),
        stopped_already: |title| format!("“{title}” is stopped already"),
        ended_how: |title, how| format!("“{title}” has ended already: {how}"),
        worked_on: |id, who| format!("{id} is being worked on by {who}"),
        waits_first: |id, before, title, how| {
            format!(
                "{id} waits for {before} \"{title}\", which is {how}; that has to \
                              be done first"
            )
        },
        waits_on: |id, before, title, how| {
            format!("{id} waits for {before} \"{title}\", which is {how}")
        },
        cannot_start: |title, why| format!("“{title}” cannot start: {why}"),
        parts_apart: "they are parts of different work; start those of one at a time",
        newer_card: |title, newer, id| {
            format!(
                "“{title}” was replaced by the newer card “{newer}” ({id}), so \
                             it does not start"
            )
        },
        newer: |title| format!("“{title}” was replaced by a newer card"),
        not_offered: |title| {
            format!(
                "“{title}” was not offered in a conversation; /task {title} \
                              gives it to a crew anew"
            )
        },
        not_started: |title, id| format!("“{title}” has not started yet; /start {id} starts it"),
        not_ended: |title| format!("“{title}” has not ended yet"),
        not_again: |title, why| format!("“{title}” cannot be tried again: {why}"),
        started_already: "they have started already, or do not wait",
        comes_after: |part, title, how, then| {
            format!("“{part}” comes after “{title}”, which {how}; {then}")
        },
        once_done: "it can start once that is done",
        start_again_first: |ids| format!("/start {ids} starts that again first"),
        ended_status: |status| format!("ended {status}"),
        role: |name, why| format!("role {name}: {why}"),
        model: |spec, why| format!("model {spec}: {why}"),
        goal_over: |id| {
            format!(
                "--serves {id}: this goal was reached or dropped; `/goal reopen \
                            {id}` takes it up again"
            )
        },
        yours: "Your talk with Theseus",
        kept_here: "I keep this talk on this computer, in the folder .theseus/, which git \
                    skips. Nothing else here changes until you agree to a goal.",
        a_change: "change",
        a_work: "work",
        a_question: "question",
        to_crew: |title| format!("to the crew of “{title}”, which ended before it answered"),
        about: |what, title| format!("about the {what}: {title}"),
        nothing_to_say: "I had nothing to say to that. Try asking it another way",
        no_answer: "No answer",
        broke_off: "The answer broke off here",
        stopped_before: "You stopped it before it answered.",
        stopped_here: "You stopped it here.",
        looking: "looking it up",
        thinking: "thinking",
        answering: "answering",
        to_go_on: "not finished · it goes on when Theseus next answers",
        waits_turn: "waits its turn",
        card_below: |title| format!("{title} · its card is below"),
        tending: "Tend Theseus",
    },
    status: Status {
        proposed: "proposed",
        active: "active",
        done: "done",
        partial: "partial",
        blocked: "blocked",
        failed: "failed",
        replaced: "replaced",
        parked: "parked",
        diverged: "diverged",
    },
    sent: Sent {
        stopped_above: |above| format!("the sovereign stopped {above}, which it is part of"),
        was_stopped: |id, title| format!("{id} \"{title}\", which was stopped"),
        ended_as: |id, title, status| format!("{id} \"{title}\", which ended {status}"),
        waits_undone: |those| format!("it waits for {those}, and will not be done"),
        by_name: |id, title, more| {
            format!("the sovereign started it by name, as a part of {id} “{title}”{more}")
        },
        with_plans: |id, title, more| {
            format!(
                "the sovereign started {id} “{title}” and what it plans, and this \
                             serves the same goal{more}"
            )
        },
        in_voyage: |goal, voyage, level, more| {
            format!(
                "it serves {goal} inside the Voyage {voyage}, and {level} dispatches \
                            Tasks inside a Voyage{more}"
            )
        },
        no_voyage: |goal, voyage, more| {
            format!(
                "it serves {goal}, which is in no Voyage; L2 dispatches it, and its \
                            gate proposes the Voyage {voyage}{more}"
            )
        },
        not_independent: |role, work, all| {
            format!(
                "the {role} must run on a provider other than the work it \
                                  reviews ({work}), and none of its models does: {all}"
            )
        },
        run_on: |run, provider| format!("{run} on {provider}"),
        independent: |work, on| format!("; independent of {work}, it sails on {on}"),
        asks: |question| format!("its gate asks the sovereign: {question}"),
        no_answer: |gate, how| format!("the gate {gate} ended without an answer: {how}"),
        answered: |answer, petition, more| {
            format!("the sovereign answered {answer} to {petition}{more}")
        },
        approved: |petition, more, and| {
            format!("the sovereign approved it in {petition}{more}{and}")
        },
        and_said: |words| format!(", and said {words}"),
        the_petition: "the petition",
    },
    story: Story {
        unfinished: "The work is not finished",
        waits_for_you: "It waits for your answer",
        was_under_way: |title| format!("“{title}” was under way"),
        no_step: "It took no step after that",
        one_more_step: "It took one more step after that",
        more_steps: |n| format!("It took {n} more steps after that"),
        said_to_it: |words, when| format!("You said to it: “{words}” · {when}"),
        it_answered: |said| format!("It answered: “{said}”"),
        passed_on: "The work ended before that was answered, so Theseus took it",
        heard: "It has heard that",
        will_hear: "It hears that after the step it is on",
        offered: |title| format!("Theseus offered: “{title}”"),
        said_before: |n| format!("You said {n} more to it before"),
        stopped_it: |when| format!("You stopped it · {when}"),
        you_said: |words| format!("You said: “{words}”"),
        tried_again: |title, ended, when| format!("You had “{title}” tried again{ended}{when}"),
        had_stopped: ", which you had stopped",
        had_ended: |how| format!(", which ended {how}"),
        asked_yourself: |title| format!("You asked for it yourself: “{title}”"),
        lost_before: "What you said before it is not on record",
        started_it: |when| format!("You started it · {when}"),
        started_by_order: |when| {
            format!(
                "Theseus started it, as you had told it to do without asking \
                                   · {when}"
            )
        },
        said_not_yet: |when| format!("You said not yet · {when}"),
        waits_to_start: "It waits for you to start it",
        proposed: |title| format!("Theseus proposed “{title}” during other work"),
        took_up: |title| format!("Theseus took up “{title}” in a dream"),
        begun_directly: |title| format!("“{title}” was begun directly, not from the talk"),
        split_off: |title| format!("“{title}” was split off as a part of it"),
        put_on_card: |goal, id| format!("Theseus put it on a card: “{goal}” · /why offer/{id}"),
        picked_first: "You picked it as your first goal",
        changed_to: |goal| format!("You changed it to “{goal}”"),
        left_open: |what| format!("{what}: you left it open"),
        agreed: |when| format!("You agreed to start it · {when}"),
        earlier_questions: |n| {
            format!(
                "You were asked {}",
                many(n, "earlier question", "earlier questions")
            )
        },
        asked: |question| format!("You were asked: “{question}”"),
        answered: |answer| format!("You answered: “{answer}”"),
        stopped_first: "It was stopped before you answered",
        proposed_changes: |targets| format!("It proposed changes to what Theseus knows: {targets}"),
        wrote: |n| format!("It {}", wrote(n)),
        ran: |n| format!("It {}", ran(n)),
        wrote_and_ran: |n, m| format!("It {} and {}", wrote(n), ran(m)),
        no_writing: "It tried to write to a file, and was refused",
        no_running: "It tried to run a command, and was refused",
        neither: "It tried to write to a file and to run a command, and was refused",
        step_done: "This step is done",
        step_cut_short: "This step was cut short by that",
        step_failed: "This step failed",
        step_waits: "This step waits for your answer",
        step_paused: "This step is paused",
        step_at_work: "This step is at work",
        step_cut_off: "This step was cut off; nobody works on it now",
        what_it_did: "What it did until then stays",
        replaced: "It never started: a newer offer took its place",
        replaced_by: |title| format!("It never started: the newer offer “{title}” took its place"),
        work_done: "The work is done",
        work_in_part: "The work is done in part",
        work_blocked: "The work is blocked",
        work_failed: "The work failed",
        serves: |id| format!("It serves {id}"),
        names_of_today: |up| {
            format!("{up}. That is by today's names: git no longer has those of then")
        },
        no_goal_yet: "There is no goal yet for it to serve",
        serves_unknown: |id| format!("It serves {id}, which is not in this World"),
        serves_same_name: "It serves the goal of the same name",
        serves_goal: |title| format!("It serves “{title}”"),
        not_decided_yet: "; what that is for is not decided yet",
        which_is_for: |title| format!(", for “{title}”"),
        the_purpose: ", the purpose of this project",
        nothing_says: ", and nothing says yet what that is for",
        passed_to_it: |words, when| {
            format!("You had this passed on to it from the talk: {words} · {when}")
        },
    },
    note: Note {
        changed_now: "that changed just now · press it again",
        broke: "the part of me that does this broke. Open Theseus again",
        no_record: "there is no record of it",
        unread: "it could not be read. Try again",
        cannot_read: |why| format!("it cannot be read: {why}"),
        part_broke: |part| {
            format!(
                "the part of the bridge that is for the {part} broke; open Theseus \
                             again"
            )
        },
        no_shell: "there is no shell here to go back to · Ctrl+C quits",
        stands_still: "Theseus stands still, and so does all it was doing. `fg` goes on.",
    },
    work: Work {
        went_on: |was, why, now| format!("{was} could not go on: {why}. {now} went on"),
        began_again: |why| format!("It broke off: {why}. It began once more"),
        taken_over: |now| format!("{now} went on with it"),
        by_day: |day| format!("by {day}"),
        done_when: |what| format!("done when {what}"),
        own_script: "A script of its own",
        stops: "stopping…",
        needs_you: "needs you",
        waits_parts: "waits for its parts",
        cut_off: "cut off",
        not_started: "not started",
        waiting: "waiting",
        not_repeated: "did not repeat as recorded",
        quiet: |stand, time| format!("{stand} · quiet {time}"),
        nothing_for_it: " · nothing was started for it yet",
        other: " Other work",
        older: " Older work is in History",
        work_on_it: "The work on it",
        nothing_ran: "Nothing ran for it yet",
        what_ran: "What ran",
        until: |time| format!(" to {time}"),
        more_before: |n| format!("  {n} more before"),
        steps_before: |n| format!("{n} steps before"),
        step_at: |time, stand| format!("step at {time} · {stand}"),
        more_parts: |n| many(n, "more part", "more parts"),
        more_waiting: |n| many(n, "more part waits", "more parts wait"),
    },
    step: Step {
        may_not: "it may not",
        too_long: "it took too long",
        ended_with: |n| format!("ended with {n}"),
        cut_short: "it was cut short",
        script_failed: "its script failed",
        running: |command| format!("Running {command}"),
        running_one: "Running a command",
        reading: |file| format!("Reading {file}"),
        reading_one: "Reading a file",
        looking: "Looking through the files",
        changing: "Changing a file",
        waiting: "Waiting a moment",
        asking: "Asking you",
        at_work: "Working",
        file: "a file",
        files: |n| format!("{n} files"),
        and_files: |names, n| format!("{names} and {}", many(n, "more file", "more files")),
        read: |files| format!("read {files}"),
        looked: "looked through the files",
        changed: |files| format!("changed {files}"),
        changed_more: |files, n| format!("changed {files} and {n} more"),
        knowledge: "looked up what I know about the project",
        proposed: "proposed a change to what I know",
        noted: |text| format!("noted: {text}"),
        no_read: |why| format!("could not read a file: {why}"),
        no_look: |why| format!("could not look through the files: {why}"),
        no_change: |why| format!("could not change a file: {why}"),
        no_run: |why| format!("could not run a command: {why}"),
        failed: |why| format!("its script failed: {why}"),
        worked_out: "worked something out",
        command: "a command",
        ran: |command| format!("ran {command}"),
        ran_until: |command, end| format!("ran {command}: {end}"),
        it_ended: |n| format!("it ended with {n}"),
        talk_doing: "Looking up the talk it came from",
        talk: "looked up the talk it came from",
    },
    pic: Pic {
        cannot_send: |why| format!("cannot be sent: {why}"),
        unreadable: "cannot be read",
        note: |name, note| format!("{name}: {note}"),
        refused: |name, why| format!("{name} {why}"),
        too_many: |most| format!("{most} pictures go with one message at most"),
        blind: |model| format!("{model} takes no pictures · Enter shows what you can do"),
        not_sendable: |name| format!("{name} cannot be sent"),
        goes_with: "It goes with your message · Backspace takes it out",
        pasted: "pasted picture",
        goes_along: "It goes along as a picture · Enter sends · Backspace takes it out",
        message_only: "✗ a picture goes with a message only: take it out, or say it in words",
        goal_first: "✗ first tell me the goal in words; pictures can go with what you say after",
        making: |name| format!("making {name} ready to send…"),
        too_heavy: "✗ these pictures are too heavy for one message: take one out",
        pick_waits: "✗ your message above still waits for your pick",
        not_ready: |name| format!("{name} is not ready yet"),
        no_others: |model| {
            format!(
                "{model} takes no pictures. Nothing was sent. None of your other \
                            models does either; /models connects one."
            )
        },
        others: |model| format!("{model} takes no pictures. Nothing was sent."),
        ask_once: |model| format!("Ask {model}, this once"),
        without: "Send it without the picture",
        change: "Change it",
        moves: "it moves, and only its first picture is sent",
        drawing: "it is a drawing, and a picture of it is sent",
        scaled: |from, to| {
            format!("scaled from {from} to {to}; if it has small text, a cut-out reads better")
        },
        kind: |what| format!("is {what}; pictures can be sent as png, jpeg, gif, webp or svg"),
        no_kind: "is not a picture I can send; png, jpeg, gif, webp and svg are",
        too_large: "is too large to read as a picture",
        not_read: |why| format!("cannot be read as a picture: {why}"),
        pdf: "a PDF",
        bmp: "a BMP",
        avif: "an AVIF",
        heic: "a HEIC or a video",
        svg: "an SVG",
        no_file: "no such file",
        outside: "outside the project",
        cannot_read: "it cannot be read",
        not_a_file: "not a file",
        too_large_to_draw: "too large to draw",
        no_picture: "not a picture that can be drawn here",
        empty: "it is empty",
        cannot_draw: "it cannot be drawn",
        too_slow: "it takes too long to draw",
        being_drawn: "drawing…",
        on_the_web: "on the web",
        picture: |at| format!("picture · {at}"),
    },
    conn: Conn {
        no_key: |name| format!("{name} needs no key"),
        no_answer: |name| format!("{name} does not answer. Start it, then choose it again"),
        needs: |name, what| format!("{name} needs {what}"),
        nothing_typed: "nothing typed yet",
        mend: "Mend it there and I go on. I never write over a file I can't read.",
        unreadable: |why| format!("✗ I can't read {why}"),
        thinks_with: |model| format!("thinks with {model}"),
        both: |alone, fast| format!("{alone} · {fast} for short jobs"),
        see_wrong: "see what is wrong",
        connect: "connect a model",
        unreadable_file: " ✗ models.toml unreadable ",
        nothing_yet: "Nothing to choose from yet",
        reading: "Reading the models…",
        no_match: "Nothing matches",
        next: "next",
        store: "store it",
        answer: "answer",
        cancel: "cancel",
        close: "close",
        again: "new key or sign-in",
        which_alias: "Which one gets a model? deep does the thinking, fast the short jobs.",
        whose_first: "Whose model shall I think with? Pick one you have an account with, or \
                      that runs on this machine.",
        whose: "Whose model? Those that are ready come first.",
        two_ways: |name| format!("{name} can be reached in two ways."),
        beside_key: |name| format!("{name} needs this beside the key."),
        type_key: "Type or paste the API key. It stays hidden, and is kept for you alone.",
        storing: "Storing the key…",
        enter_code: "Open this page on any device and enter the code.",
        open_page: "Open this page in a browser and sign in there.",
        starting: "Starting the sign-in…",
        which_first: "Which model? It takes both jobs: deep, the thinking, and fast, the short \
                      ones. /models can split them later.",
        which: |alias| format!("Which model is `{alias}`?"),
        connect_title: "Connect a model",
        choose_above: "Choose above",
        find_provider: "Find a provider",
        type_name: "Type a part of its name",
        find_model: "Find a model",
        type_it: "Type or paste it",
        api_key: "API key",
        storing_it: "Storing it…",
        your_answer: "Your answer",
        sign_in: "Sign in",
        waiting: "Waiting…",
        code: |code| format!("code  {code}"),
        waiting_for: "Waiting for the sign-in…",
        sign_in_to: |name| format!("Sign in to {name}"),
        use_key: "Use an API key",
    },
    pages: Pages {
        changes: "Show which files the last work changed, line by line",
        changes_of: "The same for other work, such as /changes task/4",
        read: "Read something Theseus knows, such as /read charter",
        history: "Show how something Theseus knows has changed, such as /history charter",
        not_here: |id| format!("{id} is not written down here: nothing to open"),
        nothing_yet: "nothing is written here yet; say what you want first",
        say_what: |command| format!("say what, such as {command} charter, or choose it first"),
        none_called: |name| format!("nothing called {name} is in this World"),
        no_git: "this World is not in a git repository, so nothing remembers how it changed",
        several: |name, ids| format!("{name} could be several things; name one: {ids}"),
        due: "due",
        measures: "measures",
        more: |n| format!(" +{n} more"),
        by: |author| format!("by {author}"),
        its_parts: "Its parts",
        history_of: |title| format!("History of {title}"),
        changed_in: |id| format!("what it changed in {id}"),
        changed_in_world: "what it changed in the World",
        reading_change: "Reading the change…",
        cut_here: |command| format!("Cut here: it is long. {command} shows all of it."),
        why: |cite| format!("Why · {cite}"),
        what_changed: "What it changed",
        why_of: |plank| format!("Why {plank}"),
        gone: |id| format!("{id} is not in this World any more"),
        what_for: "What it is for",
        nothing_more: "Nothing more is written here.",
        goes_with: "What it goes with",
        missing: |id| format!("✗ {id} (missing)"),
        reading_history: "Reading its history…",
        too_slow: "git took too long to read this history, and was stopped.",
        no_commit: |id| format!("No commit has changed {id} yet: git does not have it."),
        never: |id| format!("{id} is not in this World, and no commit ever changed it."),
        as_was: |path| format!("  as {path}"),
        older: "Older changes are not shown.",
        new: "new",
        removed: "removed",
        was: |name| format!("was {name}"),
        binary: |note| format!("{note} binary"),
        nothing_here: "It changed nothing here.",
        did_close: |day| format!("Closed the logbook {day}"),
        did_add: |names| format!("Added {names}"),
        did_change: |names| format!("Changed {names}"),
        did_retire: |names| format!("Retired {names}"),
        did_confirm: |names| format!("Confirmed {names}"),
        did_withdraw: |names| format!("No longer confirmed: {names}"),
        did_restore: |names| format!("Put back {names}"),
        did_keep: |names| format!("Kept as somebody wrote it: {names}"),
        then: |list, next| format!("{list}, {}", lower(next)),
        you_stopped: |title| format!("You stopped “{title}”"),
        in_part: |title| format!("Finished in part: “{title}”"),
        blocked: |title| format!("Could not go on with “{title}”"),
        failed: |title| format!("Could not finish “{title}”"),
        finished: |title| format!("Finished “{title}”"),
        talk: "Show the talk that work came from, such as /talk task/4",
    },
    waits: Waits {
        nothing_runs: |why| format!("nothing runs now: {why}"),
        nobody_works: "nobody works on it now",
    },
    sign: Sign {
        expired: "the code expired before the sign-in was finished",
        wrong_issuer: |name, was, expected| {
            format!(
                "the stored {name} sign-in is from {was}, not {expected}: sign in \
                               again"
            )
        },
        how: |name| format!("How do you want to sign in to {name}?"),
        no_code: |name| format!("{name} gave no code"),
        refused: |name| format!("{name} did not sign you in"),
        openai_no_code: "OpenAI gave no code (try the browser)",
        none_offered: |name| format!("{name} has no sign-in to offer"),
        google_terms: "Requests on the Google AI Ultra plan follow Google's Unpaid Services \
                       terms: Google may log and review prompts and responses. \
                       https://ai.google.dev/gemini-api/terms#unpaid-services",
        finish: "Finish in the browser. If it runs on another machine, paste the address it \
                 ends on here:",
        too_late: "the browser did not come back in time",
        paste_after: "Sign in, then paste the code the page shows.",
        paste: "Paste the code here:",
        no_account: "OpenAI's token names no ChatGPT account",
        not_renewed: |name| format!("the {name} sign-in could not be renewed"),
        enterprise: "Your GitHub Enterprise address, or nothing for github.com:",
        not_github: "sign-in: that is not the address of a GitHub server",
        no_copilot: "GitHub gave no Copilot token",
        copilot_unlisted: "Copilot did not list its models, so none was switched on. Some may \
                           have to be switched on at github.com.",
        copilot_left: |models| {
            format!(
                "Copilot did not switch on {models}. Accept their terms at \
                               github.com to use them."
            )
        },
        no_meta: "Meta gave no key",
        google_needs: |what, name| format!("Google AI Ultra needs a {what} of your own ({name})"),
        google_no_ultra: "Google did not grant access to the Google AI Ultra plan",
        google_other: "Google's ID token is not for this sign-in",
        in_browser: "Sign in with a browser on this machine",
        on_device: "Enter a code on another device",
        copy_code: "Copy a code from the browser",
        no_meta_yet: |url| format!("Meta gave no key: finish the setup at {url}"),
        client_id: "client id",
        client_secret: "client secret",
        google_client: |what, name| {
            format!(
                "The {what} of your own Google desktop app, approved for the AI \
                                Ultra plan ({name}):"
            )
        },
        incomplete: |refused| format!("{refused}: the stored one is incomplete"),
        turned_down: |why| format!("the provider turned the sign-in down: {why}"),
        other_sign_in: "the pasted address belongs to another sign-in",
        full_address: "paste the full address from the browser",
        holds_no_code: "the pasted text holds no code",
        signed_in: "signed in",
        stored_key: "stored key",
        connects: |why, provider| format!("{why}; `theseus login {provider}` connects it"),
        unfinished: "looking up the credential did not finish",
        no_key_needed: "no key needed",
        not_accepted: "the provider no longer accepts the stored sign-in",
        empty_key: "the key is empty",
        no_sign_in: "this provider has no sign-in",
        nothing_stored: "nothing is stored for this provider",
        unset: |name| format!("environment variable {name} is not set"),
        none_set: |names| format!("none of the environment variables {names} is set"),
        held: |path| format!("another process has held {path} for too long"),
        not_written: "writing the credential store did not finish",
        broken_store: |path, line, column| {
            format!(
                "{path} is not a credential store (line {line}, column {column}); \
                               repair it or move it away"
            )
        },
        aws_no_profile: |source| format!("{source} is not in ~/.aws/config or ~/.aws/credentials"),
        aws_web: "a web identity role",
        aws_container: "a container role",
        aws_none: "no AWS credentials: set AWS_BEARER_TOKEN_BEDROCK, or AWS_ACCESS_KEY_ID and \
                   AWS_SECRET_ACCESS_KEY, or AWS_PROFILE (EC2 instance roles are not supported)",
        aws_role: "an assumed role (role_arn)",
        aws_sso: "an SSO sign-in (sso_session)",
        aws_sso_url: "an SSO sign-in (sso_start_url)",
        aws_console: "a console sign-in (login_session)",
        aws_no_keys: |source| {
            format!(
                "{source} has no aws_access_key_id with aws_secret_access_key, and \
                              no credential_process"
            )
        },
        aws_unsupported: |source, what| {
            format!(
                "{source} uses {what}, which Theseus does not support; give it \
                                  keys instead, for example with `aws configure \
                                  export-credentials --format env`"
            )
        },
        aws_process_failed: |source, status| {
            format!(
                "credential_process of {source} failed with {status}; run \
                                     it by hand to see why"
            )
        },
        aws_process_other: |source| {
            format!(
                "credential_process of {source} did not print version 1 \
                                    credentials"
            )
        },
        gcp_none: "no Google Cloud credentials: set GOOGLE_CLOUD_API_KEY, or run `gcloud auth \
                   application-default login`",
        gcp_not_json: |path| format!("{path} is not valid JSON"),
        gcp_lacks: |path, name| format!("{path} has no {name}"),
        gcp_other_cloud: |path| format!("{path} is for a cloud other than googleapis.com"),
        gcp_other_file: |path| {
            format!("{path} is neither a service_account nor an authorized_user file")
        },
        no_account_id: "no ChatGPT account id came with the credential; sign in again",
        unknown_model: |name| format!("unknown model or alias `{name}`"),
    },
    view: View {
        too_small: "theseus: window too small (40×12 or larger)",
        no_records: |why| format!("the records cannot be read: {why}   "),
        no_world: |why| format!("the World cannot be read: {why}"),
        and_more: |n| format!(" (and {n} more)"),
        out: "budget ran out",
        more_work: |n| format!(" and {n} more"),
        aims: |goal| format!("  for {goal}"),
        no_work: "No work yet. What Theseus does for you will be listed here, and you can open \
                  it to see into it.",
        no_history: "Nothing happened yet. What Theseus does, and why, is written here.",
        no_knowledge: "Nothing is written down about this project yet.",
        no_past: |why| format!("What happened cannot be read now: {why}."),
        no_changes: |why| format!("What changed in the World cannot be read: {why}"),
        reading: "Reading what changed in the World…",
        world_intro: "What Theseus knows about this project. Enter opens one to read it.",
        folded: " · folded",
        work_intro: "Your goals, and what Theseus does for each. Enter opens one to see into it.",
        needs_you: "Needs you ",
        f1_shows: |said| format!("{said} … F1 shows all"),
        answered: |answer, question| format!("answered “{answer}” · {question}"),
        history_intro: "What happened, the newest last. Enter opens one to see how it came about.",
        new: |n| format!("{n} new"),
        latest: " latest",
        night: "night",
        day: "day",
        changes_unread: |why| format!(" · changes of the World cannot be read: {why}"),
        changes_older: " · older changes of the World are not shown",
        correction: "correction ",
        corrected: |ids| format!("  → correction {ids}"),
        why: "[why]",
        by_you: "— you",
        records: |n| format!("{n} records"),
        record_at: |k, n| format!("record {k} of {n}"),
        working: |n| format!("{n} working"),
        wants_you: |n| format!("{n} {}", if n == 1 { "needs you" } else { "need you" }),
        say_work: "Tell Theseus what you want done, such as “Sum up what is in this folder”.",
        say_something: "Give it something to do, such as “Sum up what is in this folder”.",
        say_read: "Tell Theseus “Read this project and write down what matters”.",
        below: |n| format!("↓ {n} more"),
    },
    spend: Spend {
        today: "today  ",
        nothing: "nothing spent",
        tokens: |n| format!("{n} tokens"),
        no_cap: "   no daily cap",
        ran_out: "  ran out",
        runs_stop: " · runs stop",
        since: |from| format!("  since {from}"),
    },
    open: Open {
        stuck: "stuck",
        took: |stand, at, time| format!("{stand} {at} · took {time}"),
        you: |words| format!("You: {words}"),
        you_to_all: |title, words| format!("You, to all of “{title}”: {words}"),
        lines_cut: |n| format!("⋯ {n} lines, not shown here"),
        heard_when: |by, when, end| format!("{by} {when}{end}"),
        to_crew: |title| format!("To the crew of “{title}”"),
        to_theseus: |title| format!("To Theseus, about “{title}”"),
        theseus_to: |words| format!("Theseus, to “{words}”"),
        you_chose: "you chose it",
        needs_you: "⚑ needs you",
        not_started: |waits| format!("not started · {waits}"),
        newer_offer: "a newer offer took its place",
        did_not_work: "✗ did not work out",
        before: "↑ what came before",
        heard: "heard",
        heard_by: |title| format!("heard by “{title}”"),
        at_start: "when it began",
        at_step: |n| format!("at step {n}"),
        so_i_answer: " · it ended without an answer, so Theseus answers",
        had_stopped: "you had stopped it",
        had_ended: "it had finished",
        i_answer: ". Theseus answers",
        not_heard: |why, next| format!("not heard: {why}{next}"),
        sent: |when| format!("sent · {when}"),
        once_answered: "it hears this once you have answered its question",
        parts_hear: "its parts hear this, each after the step it is on",
        goes_on: "it hears this when it goes on",
        after_step: "it hears this after the step it is on",
        broke_off: |why| format!("the answer broke off: {why}"),
        crew_deaf: "Theseus answers. Its crew does not hear this",
        you_stopped: "you stopped the answer here",
        waits_answer: "waits for its answer",
        offered: "offered",
        you_started: "you started it",
        has_ended: "it has ended",
        stopped_first: "it was stopped before you answered",
        part: "▸ Part  ",
        adds: "the work it is a part of adds",
        only_title: "Its title is all that was agreed about it",
        nothing_done: "Nothing was done for it yet",
        held: |words| format!("Your answer: “{words}”. It is not sent until you pick."),
        thinks_next: "Thinking about the next step",
    },
    greet: Greet {
        hello_in: |name| format!("I'm Theseus. What shall we work on in {name}?"),
        hello: "I'm Theseus. What shall we work on?",
        opens: |key, name| format!("{key} opens {name}, where you answer"),
        mend_page: |path| format!("Mend {path}, or bring it back from git."),
        no_model: "I need a model to think with. Press Enter to connect one.",
        or_goal: "Or tell me your first goal now: shaping it needs no model.",
        blank: "Ask me anything about this project, or tell me your first goal.",
        yolo: "Ask me anything, or say what you want done. Work I offer starts by itself.",
        usual: "Ask me anything, or say what you want done. Work starts when you say so.",
        ask_what_needs: "Tell me what needs work here",
        ask_what_for: "What is this project for?",
        ask_what_can: "What can you do?",
        ask_easier: "Make this easier to use",
        ask_booking: "Build a booking app for salons",
    },
    input: Input {
        say: " Talk to Theseus ",
        say_beside: |n| format!(" Talk to Theseus · {n} at work beside it "),
        say_asked: |n| {
            format!(
                " Talk to Theseus · {} for you ",
                many(n, "question", "questions")
            )
        },
        discuss: |what| format!(" Talk it over: {what} "),
        answer: |what| format!(" ⚑ Your answer to: {what} "),
        why_not: |what| format!(" ⚑ Why not: {what} "),
        correct: |when| format!(" Correct the entry of {when} "),
        not_kept: |why| format!("Nothing is kept now: {why}"),
        type_here: "Type here",
        first_goal: "Type your first goal",
        unread: "I can't read models.toml · /models says why",
        no_model: |how| format!("No model · {how} connects one"),
        short: "Type, or / for commands",
        usual: "Type a message, or / for commands",
        go_on: "Go on talking, the work goes on. / for commands",
        about_work: "Ask about it, or say what should be different",
        about_it: "Ask about it, or say what you think",
        type_answer: "Type your answer",
        what_wrong: "What is wrong with it?",
        new_words: "Type the new wording",
        should_say: "What should it say?",
        drafts: |n| format!(" · {} set aside", many(n, "draft", "drafts")),
        up: |n| format!("↑ {n} more"),
        down: |n| format!("↓ {n} more"),
        to_find: |n| format!("type a letter to find {n} more"),
        cleared: "cleared",
        cleared_back: "cleared · ↑ brings it back",
    },
    cmd: Cmd {
        models: "Connect a model, or choose another",
        help: "Say what you can do here",
        help_all: "List every command, view and key",
        why: "Show the reason behind something, such as exec/4",
        proposals: "Look at the changes to the World that wait for you",
        open: "Open work, history or knowledge",
        task: "Give a crew a task now, without talking it through",
        goal: "Set a goal; done, drop or reopen ends or resumes one",
        always: "Say how work is to be done from now on",
        forget: "Stop holding work to that, such as always/rule-2.md",
        approve: "Say yes to a change to the World, such as proposal/3",
        reject: "Say no to one, with why if you like: proposal/3 too long",
        start: "Start a task Theseus offered, such as task/4",
        later: "Not yet: leave an offered task for later",
        answer: "Answer a question that waits, such as petition/2 yes",
        tell: "Say something to work under way: task/4 make it calmer",
        stop: "Stop the answer Theseus is giving",
        stop_task: "Stop a task that is at work, such as task/4",
        stop_all: "Stop all work: nothing goes on until you say so",
        resume: "Go on with work that was cut off",
        again: "Try work once more that did not work out, such as task/4",
        new: "Begin a new conversation",
        back: "Go back to the conversation before this one",
        dispatch: "Send crews to the tasks that are ready",
        autonomy: "Show how much Theseus may do by itself",
        ask: "You start each piece of work, parts of a plan too",
        pilot: "You start work, and the parts of its plan follow",
        auto: "As pilot, and ready work is sent out without a question",
        yolo: "What Theseus offers starts by itself",
        dream: "Show whether Theseus is dreaming, and what it may spend",
        dream_now: "Let Theseus review its work now",
        dream_off: "Stop dreaming",
        dream_on: "Dream again",
        genesis: "Go on with the first goal, if its start was interrupted",
        seal: "Close the newest day of the logbook",
        budget: "Show what was spent today, and the limits",
        budget_day: "Spend at most so many dollars a day",
        crew: "Show who does the work, and what each may do",
        crew_one: "Show one of them, such as scout",
        improve: "Show how Theseus may change its own program",
        hull_auto: "Apply tested program changes by themselves",
        hull_sovereign: "Approve every program change myself",
        fonts: "Show whether every character has a font here",
        fonts_install: "Install the fonts that are missing",
        fonts_set: "Bring Korean letters closer together: shows the change first",
        fonts_undo: "Take back what was changed for Korean letters",
        language: "Show which language the bridge speaks, and why",
        language_ko: "Show my buttons and notices in Korean",
        language_en: "Show my buttons and notices in English",
        language_auto: "Follow the language you write in",
        shield: "Show whether crews are kept from what is Theseus's own",
        shield_on: "Keep crews' commands from its records, settings and sign-ins",
        shield_off: "Let crews' commands change all that you can",
        panel: "Show whether what is under way stands beside the talk",
        panel_off: "Hide it: a line above the box tells it in short",
        panel_on: "Show it again, where the window is wide enough",
    },
    app: App {
        theme: |name| format!("theme {name} · Ctrl+T for the next"),
        explains: |said| format!("{said} · /autonomy explains"),
        again_to_quit: |what| format!("{what} · Ctrl+C again to quit"),
        not_sent: |words| format!("“{words}” is not sent yet"),
        not_saved: |words| format!("“{words}” is not saved yet"),
        typed_not_sent: "What you typed is not sent yet",
        stops_answering: "If you quit, I stop answering",
        pauses: |title| format!("If you quit, “{title}” pauses until you are back"),
        one_pauses: "If you quit, the work under way pauses until you are back",
        many_pause: |n| format!("If you quit, {n} pieces of work pause until you are back"),
        type_first: "type a message first",
        pick_first: "pick with ← → first, or type a message",
        opened_for_you: "opened for you · Esc goes back to the talk",
        enter_runs: |name| format!("Enter again runs {name}"),
        nothing_to_send: "nothing to send yet",
        waits_file: "Your message waits until you quit, and goes out once the file is mended",
        waits_model: "Your message waits until you quit, and goes out once a model is connected",
        sent_waits: "Sent · its question still waits for your pick",
        ledger_broke: "the part of me that reads them broke. Open Theseus again",
        left_out: |id, why| format!("{id} is left out: {why}"),
        open_what: "/open work, history or knowledge",
        too_old: |id| format!("there is no {id}, or it is too old to show"),
        no_such: |id| format!("there is no {id}"),
        no_decision: |id| format!("{id} is answered, but no decision cites it"),
        nothing_said: "nothing was said yet",
        not_in_history: |id| format!("{id} is not in History"),
        no_record: |name, usage| format!("{name}: no such record or concept; {usage}"),
        not_an_entry: "this is a change of the World, not an entry of the logbook",
        not_an_entry_work: "this is work that ended, not an entry of the logbook",
        both: |first, second| format!("{first}. {second}"),
    },
    help: Help {
        text: |starts| {
            format!(
                "Say it in your own words, such as “show me what happened” or “stop \
                       dreaming”. What Theseus would do comes on a card, and nothing happens \
                       until you pick a button with ← → and Enter. Typing never \
                       decides.{starts}"
            )
        },
        yolo: " In yolo mode the work it offers starts by itself.",
        work: "your goals, and the work on each: open one to see into it",
        history: "what happened, day by day",
        knowledge: "what Theseus knows and believes about the project",
        commands: "Commands",
        views: "Views (Tab, or F1 to F5)",
        keys: "Shift+Tab changes how much Theseus does without asking: ask, pilot, auto, and \
               yolo once you pick it.\nTo send a picture, drop its file here, paste it with \
               Ctrl+V, or type its path.\nAlt+Enter starts a new line. Ctrl+T changes the \
               theme.\nCtrl+Z goes back to the shell until you type fg. Ctrl+C quits.",
    },
    cannot: Cannot {
        send_pictures: "no picture can be sent here",
        answer: "nothing answers here",
        start: "nothing starts here",
        do_it: "nothing is done here",
        decide_change: "nothing decides proposals here",
        keep_rules: "no rule is kept here",
        talk_over: "nothing can be talked over here",
        set: "nothing to set here",
        first_goal: "this bridge takes no first goal",
        fonts: "no fonts are installed here",
        models: "this bridge names no models",
    },
    records: Records {
        decided: |id| format!("{id} is already decided"),
        newer: |id, newer, title| {
            format!("a newer offer took the place of {id}: {newer} “{title}”")
        },
        not_offered: |id| {
            format!(
                "{id} is not a Task offered in a conversation and waiting to be \
                              started"
            )
        },
        nothing_said: "nothing was said",
        nobody_works: |title| format!("nobody works on “{title}” any more"),
        not_started: |title| format!("“{title}” has not started"),
        has_ended: |title| format!("“{title}” has ended"),
        too_long: |length, most| {
            format!(
                "that is {length} characters, and a crew at work hears at most {most} \
                           at once"
            )
        },
        told_enough: |title| {
            format!(
                "“{title}” was told as much as a crew can keep in mind while it \
                              works. Stop it, and offer it anew with what holds now"
            )
        },
        no_part: |work| format!("no part of {work} named here waits to be started"),
        changed_picture: |hash| format!("the picture {hash} is not what it was; it is not sent"),
        answered: |id| format!("{id} is already answered"),
        yes_or_no: |id| {
            format!(
                "{id} takes a yes or a no: answer `approve` or `reject`. Words may \
                            follow a colon, as in `reject: not this week`"
            )
        },
        newer_build: |found, ours| {
            format!(
                "a newer Theseus wrote it (version {found}, and this one knows \
                              {ours}). Update Theseus to open it"
            )
        },
        older_build: |found, ours| {
            format!(
                "an older Theseus wrote it (version {found}, and this one reads \
                              {ours}). Open Theseus there once, and it is brought up to date"
            )
        },
        held: "another program is using it and does not let go of it",
        read_only: "it is read-only, so nothing can be written down",
        full: "the disk is full, so nothing can be written down",
        no_file: "its file is not there, or cannot be opened",
        busy: "another process is still writing it",
        busy_by: |who| format!("another process is still writing it ({who} has it open)"),
        busy_then: |why| {
            format!(
                "{why}. The disk may be very busy. Nothing was changed; try again in \
                            a moment"
            )
        },
        missing: |id| format!("there is no {id}"),
        no_change: |id| format!("there is no {id}; /proposals shows the changes that wait for you"),
        no_question: |id| format!("there is no {id}; Work shows the questions that wait for you"),
        no_picture: |id| format!("there is no {id} here"),
        no_work: |id| format!("there is no {id}; Work shows them all"),
        cannot_use: |why| format!("I cannot use my records: {why}"),
        approved: |id| format!("{id} is already approved"),
        rejected: |id| format!("{id} is already rejected"),
        told_already: "its crew was told this already",
    },
    crew: Crew {
        no_frontmatter: "a role doc starts with `---` frontmatter",
        never_closes: "the frontmatter never closes",
        frontmatter: |why| format!("frontmatter: {why}"),
        grant_is: |value| format!("grant is `all` or a list of host functions, not {value}"),
        grant_names: |name| format!("grant names `{name}`, which is not a host function"),
        needs: |field| format!("a new role needs `{field}`"),
        needs_prompt: "a new role needs a prompt (the doc's body)",
        reserved: |name| format!("`{name}` cannot be a crew role"),
        no_work: |voice, call| {
            format!(
                "a conversation does no work, so {voice} cannot be granted `{call}`; \
                          it offers Tasks to roles that have it"
            )
        },
        only_voice: |voice, name, call| {
            format!("only {voice} talks with you, so {name} cannot be granted `{call}`")
        },
        no_role: |name, crew| format!("`{name}` is not a crew role; the crew is {crew}"),
    },
    git: Git {
        locked: |lock| {
            format!(
                "another git is at work in this project, or one was cut off and left \
                         {lock} behind. If no git is at work, delete that file"
            )
        },
        records_gone: "the git records of this project (its .git folder) are not there",
        no_room: "git has no room to write: the disk is full",
        not_here: |said| format!("git may not write here: {said}"),
        nothing_to_write: "git commit: there is nothing to write",
        not_installed: "git is not installed",
    },
    canon: Canon {
        unknown: |id| format!("no {id}"),
        not_open: |id| format!("{id} is not open"),
        not_approved: |id| format!("{id} is not approved"),
        self_approval: |id| format!("{id}: an author cannot approve their own proposal"),
        needs_human: |id| {
            format!(
                "{id}: Philosophy and Vision change only with a human's approval \
                              (charter article 1)"
            )
        },
        apart: |id| {
            format!(
                "{id} is by somebody else than the others, so it cannot be in one commit \
                        with them"
            )
        },
        not_markdown: |id| format!("{id} is not a markdown path"),
        exists: |id| format!("{id} already exists"),
        missing: |id| format!("{id} is not a concept"),
        deprecated: |id| format!("{id} is deprecated, and deprecation is final"),
        sealed: |id| format!("{id} is a sealed logbook page; sealed pages never reopen"),
        not_draft: |id| {
            format!(
                "{id}: new content must be `status: draft`; only verification makes \
                            it stable"
            )
        },
        not_logbook: |id| format!("{id} is not a `type: Logbook` page"),
        conflict: |id| format!("{id} changed after the proposal was made"),
        self_verification: |id| format!("{id}: its author cannot verify it (charter article 4)"),
        already_verified: |id, by| format!("{id} is already verified by {by}"),
        uncommitted: |id| {
            format!(
                "{id} has uncommitted changes; only committed content can be \
                              verified"
            )
        },
        dirty: |id| format!("{id} has changes that are not committed; commit or undo them first"),
        staged: |id| {
            format!(
                "{id} has text staged in git that its file does not have; commit or \
                         unstage it first"
            )
        },
        meanwhile: |why, id, blob| {
            format!(
                "{why}. Meanwhile {id} was written over, by a commit hook or by \
                            somebody. Git keeps that text: git cat-file -p {blob}"
            )
        },
        pen_held: "another Theseus is writing to this World right now",
        no_status: |id| format!("{id} has no `status: draft` or `status: stable` to verify"),
        breaks: |why| format!("the change would break the bundle: {why}"),
        disk_full: "the disk is full",
        folder_read_only: "the World's folder is read-only",
        seconds: |n| many(n, "second", "seconds"),
        long_minutes: |n| format!("{n} minutes"),
        slow: |what, limit| {
            format!(
                "git {what} took longer than {limit}, so it was stopped. A commit hook \
                       may be slow, or waiting for something"
            )
        },
        unsigned: |said| {
            format!(
                "git could not sign the commit. If the key wants a passphrase, unlock \
                           it first, for instance by signing something in a terminal: nobody \
                           can type one here (git said: {said})"
            )
        },
        terminal: |said| {
            format!(
                "a commit hook wanted the terminal, to ask something or to write \
                           there, and it has none here (git said: {said})"
            )
        },
        no_end: "no closing `---`",
        not_text: "it is not UTF-8 text",
        no_purpose: "it no longer says what this project is for",
        cannot_read: "it cannot be read",
        no_form: "a verification cannot be appended to this form of `verified`",
        no_type: |id| format!("{id}: missing `type`"),
        no_target: |id, rel, to| format!("{id}: {rel} -> {to} does not exist"),
        wordless: |id| format!("{id}: a Way needs `theseus.said`"),
        no_link: |id, target| format!("{id}: link {target} does not resolve"),
        bad_header: |id, error| format!("{id}: bad frontmatter: {error}"),
    },
    dream: Dream {
        begun: "I look back over the finished work now. What I learn goes into the logbook.",
        off_already: "Dreaming was off already.",
        off_ends: "Dreaming is off. The dream under way only writes its report.",
        off: "Dreaming is off. I do not look back over finished work while you are away.",
        on: "Dreaming is on. While you are away I look back over finished work.",
        on_already: "Dreaming was on already.",
        not_switched: |why| format!("the switch was not written: {why}"),
        at_it: "I am looking back over finished work already",
        work_under_way: "work is under way; I look back over it when it is finished",
        is_off: "dreaming is off",
        nothing_yet: "there is no finished work to look back over yet",
        another_process: "another process",
        no_such_model: "I know no such model",
        its_model: |why| format!("the model of [dreaming] in config.toml: {why}"),
        no_role: |role| format!("there is no {role} to dream with"),
        cannot_use: |role, spec, why| format!("the {role} cannot use {spec}: {why}"),
        no_repository: |dir| format!("{dir} is in no git repository"),
        no_exam: |dir| format!("no exam set in {dir} yet"),
        bad_exam: |dir, why| format!("no exam set to gate improvements at {dir}: {why}"),
        no_line: |dir, line| {
            format!(
                "{dir} has no {line} line, so hull changes cannot be gated (git branch \
                          {line} makes one)"
            )
        },
        no_auditor: "no model can check changes to my own program, so they wait",
        no_reader: "no model reads the finished work, so it is only kept",
        no_change: |why| format!("no change to my own program is tried: {why}"),
        looked_back: |run, tokens| {
            format!(
                "I looked back over the finished work. What I learned is in the \
                              logbook. ({run}, {tokens})"
            )
        },
        stopped_at: |phase| {
            format!(
                "I stopped looking back over finished work, at {phase}. I go on \
                             from there the next time you are away."
            )
        },
        cannot_any_more: |why| {
            format!(
                "I cannot look back over finished work any more until you open \
                                  me again: {why}"
            )
        },
        died: "the keeper's thread died",
        not_done: |why| format!("not done: {why}"),
        from_elsewhere: |order, said| format!("/dream {order}, given in another window: {said}"),
        deaf: |why| format!("/dream given in another window does not reach me any more: {why}"),
        first: |steps| {
            format!(
                "I look back over the finished work before more starts ({steps} steps so \
                        far). /dream now (or theseus dream now) does it at once; /dream off \
                        lets work start without it"
            )
        },
        note: |note| format!("note: {note}"),
        gave_way: |phase| format!("the dream gave way at {phase}"),
        took_on: |who, said| format!("{who} looks after this and took it on: {said}"),
        not_taken: |who, secs| {
            format!(
                "{who} looks after this and has not taken it on in {secs}s; it does \
                            so when it looks next"
            )
        },
        nothing_here: "nothing has been started here yet",
        told_off: "Dreaming is off. /dream on turns it on.",
        told_on: "Dreaming is on: while you are away I look back over finished work and note \
                  what is worth keeping.",
        now: "I am at it now.",
        called_away: "I was called away from it, and go on with it next time.",
        next_away: "I do it next when you are away and no work is under way.",
        next_at: |at| format!("I do it next at {at}, or sooner after much new work."),
        looks_after: |who| format!("{who} looks after this."),
        last: |at, n| {
            format!(
                "The last time was {at}, over {} of work.",
                many(n, "step", "steps")
            )
        },
        replay: "replay",
        abstract_: "abstract",
        rehearse: "rehearse",
        anticipate: "anticipate",
        report: "report",
        noted: |note| format!("Note: {note}"),
        left_out: |file, why| format!("left out: {file}: {why}"),
        used_some: |spent| format!("It has used {spent} tokens today"),
        used_of: |spent, cap| format!("It has used {spent} of the {cap} tokens it may use today"),
        and_cost: |cost, most| format!("and cost ${cost:.2} of the ${most:.2} it may"),
        and_no_limit: ", and no limit is set",
        and_no_more: ", so it spends nothing more today",
    },
    helm: Helm {
        task_what: "say what you want done after it, such as: /task Tidy the notes in docs",
        start_what: "say which task after it, such as: /start task/4",
        tell_what: "say which task and what to tell it, such as: /tell task/4 make it calmer",
        later_what: "say which task after it, such as: /later task/4",
        no_budgets: "this bridge was given no budgets",
        first_goal_first: "let us settle the first goal first",
        has_first_goal: "this project has its first goal already; /goal adds another",
        i_take_a_goal: "I take a goal, ask what I need to know, and send a crew to work on it. \
                        Tell me one thing you want done, and we start there.",
        turns_on: |why| format!("{why}; /dream on turns it on"),
        passed_on: |who| format!("I passed it on to {who}, which looks after this."),
        no_dream_here: "dreaming cannot be changed from here",
        no_dream_known: "nothing is known about dreaming from here",
        out_already: "Crews are out already. What is ready goes as soon as one is free.",
        sending: |max| format!("Sending crews to the work that is ready, at most {max} at once."),
        first_elsewhere: "another Theseus is at work on the first goal",
        world_not_written: |why| {
            format!("your World is not written yet: {why}; /genesis tries again")
        },
        no_first_goal: "there is no first goal yet; say what you want done",
        agree_first: "the first goal waits for you to agree to its card",
        first_under_way: "the first goal is under way already",
        first_not_started: |why| format!("work on it could not start: {why}; /genesis tries again"),
        told: "Told. It hears this after the step it is on.",
        new_begins: |why| format!("{why}; /new begins another conversation"),
        asked_finished: "What asked has finished.",
        asked_failed: |name, why| format!("What asked did not work out: {name}: {why}"),
        asked_diverged: |id, step| {
            format!(
                "What asked could not go on: {id} does not match its record at \
                                 step {step}"
            )
        },
        nothing_started: "nothing has been started here yet; tell me what you want done",
        answering_elsewhere: "another Theseus window is answering; stop it there",
        starting: "I am starting what we agreed on. Try again in a moment.",
        new_talk: "This is a new conversation. Tell me your first goal.",
        not_a_command: |line| format!("{line}: not a command; /help lists them"),
        not_for_bridge: "that is not for the bridge to say",
        writing_down: "I am writing down what we agreed on. Tell me again in a moment.",
        nothing_said: |id| format!("nothing was said here yet, so there is no {id} here"),
        not_start: |work| format!("{work} does not start."),
        on_when_free: |work| format!("{work} goes on as soon as a crew is free."),
        starts_now: |work| format!("{work} starts now."),
        on_without: |work| format!("{work} goes on without it."),
        goes_on: |work| format!("{work} goes on."),
        leaves_it: "What asked for it leaves it.",
        asked_goes_on: "What asked goes on now.",
        approved: |comes| format!("You approved it. {comes}"),
        rejected: |comes| format!("You rejected it. {comes}"),
        cannot_answer_yet: |why| format!("I cannot answer yet: {why}"),
        corrected: "Corrected. The entry stays as it was written, with your correction beside it.",
        cannot_dream: |why| format!("I cannot dream while you are away: {why}"),
        when_crew_back: "it goes on when another crew is back",
        deep_from_next: |said| format!("{said}; dreams use it from the next start"),
        cut_off_closed: |work| {
            format!(
                "{work} was cut off when Theseus last closed. It goes on from \
                                 where it stopped."
            )
        },
        cut_off_now: |work| {
            format!("{work} was cut off a moment ago. It goes on from where it stopped.")
        },
        many_cut_off_closed: |work| {
            format!(
                "{work} were cut off when Theseus last closed. They go on \
                                      from where they stopped."
            )
        },
        many_cut_off_now: |work| {
            format!(
                "{work} were cut off a moment ago. They go on from where they \
                                   stopped."
            )
        },
        no_start: |why| format!("it could not start: {why}"),
        no_go_on: |why| format!("it could not go on: {why}"),
        work_no_start: |work, why| format!("{work} could not start: {why}"),
        work_no_go_on: |work, why| format!("{work} could not go on: {why}"),
        plans_first: "It plans the work first. The parts it plans wait for you to start them.",
        when_free: "They start as soon as a crew is free.",
        takes_no_pictures: |name| format!("{name} takes no pictures; nothing was sent"),
        card_silent: |offer, why| format!("{offer} does not say so: {why}"),
        writing: "I am writing it into the World.",
        no_day: "nothing is written down yet, so there is no day to close",
        no_git: "a closed day is kept in git, and this project is not in git yet; `git init` in \
                 its folder starts that",
        stopped_elsewhere: "Everything was stopped in another window, so this one is in pilot \
                            mode now.",
        yolo_cannot: |id, why| format!("yolo cannot start {id}: {why}"),
    },
    came: Came {
        waits: |work| format!("{work} waits for an answer"),
        done: |work| format!("{work} is done"),
        partly: |work| format!("{work} is partly done"),
        stuck: |work| format!("{work} is stuck"),
        not_worked_out: |work| format!("{work} did not work out"),
        ended: |work| format!("{work} has ended"),
        no_report: "without a report",
        no_report_error: |error| format!("without a report: {error}"),
        no_report_words: |words| format!("without a report. Its last words: “{words}”"),
        ended_how: |work, how| format!("{work} ended {how}"),
        after_turns: |why, n| format!("{why}, after {}", many(n, "turn", "turns")),
        stopped: |work, why| format!("{work} stopped: {why}"),
        is_stopped: |work| format!("{work} is stopped. What it did until then stays."),
        was_stopped: |work| format!("{work} was stopped."),
        cannot_start: |work, why| format!("{work} cannot start: {why}."),
        cannot: |work| format!("{work} cannot start."),
        as_you_said: |work| format!("{work} does not start, as you said."),
        go_ahead: |work| format!("{work} needs your go-ahead first."),
        waits_to_start: |work, why| format!("{work} waits to start: {why}."),
        none_ready: "No work is ready to start.",
        cut_off: |work, why| format!("{work} was cut off and cannot go on yet: {why}"),
        it_cut_off: |why| format!("it was cut off and cannot go on yet: {why}"),
        stopped_goes_on: |work, why, then| format!("{work} stopped: {why}. {then}"),
    },
    crews: Crews {
        when_back: |what| format!("{what} goes on when another crew is back"),
        waits_answer: |what| format!("{what} waits for your answer, not for /resume"),
        under_way: |what, who| format!("{what} is under way already, in {who}"),
        not_started: |what, id| format!("{what} has not started yet; /start {id} starts it"),
        replaced: |what| format!("{what} never started: a newer card took its place"),
        not_cut_off: |what| format!("{what} was not cut off; it waits for other work"),
        has_ended: |what, status| format!("{what} has ended: {status}"),
        nothing_cut_off: "Nothing was cut off, so there is nothing to go on with.",
        is_stopped: "it is stopped already",
        has_not_started: "it has not started",
        newer_card: "a newer card took its place",
        is_over: "it is over already",
        so_already: "it is so already",
        none_under_way: "no work is under way",
        none_cut_off: "nothing was cut off",
        tried_again: "it was tried again already",
        is_under_way: "it is under way",
        is_done: "it is done",
        more: |n| format!("{n} more"),
        and: |most, last| format!("{most} and {last}"),
        and_more: |most, n| format!("{most} and {n} more"),
        stopped: |what| format!("{what} is stopped."),
        stopping: |what| format!("Stopping {what}. What it did so far stays."),
        with_it: |parts| format!("With it: {parts}."),
        pilot_now: "This is pilot mode now, so that nothing I offer starts by itself.",
        no_work: "No work is under way.",
        stopping_all: |what| format!("Stopping {what}. What was done so far stays."),
        one_waits: |what| format!("{what} had not started: it waits until you start it."),
        many_wait: |what| format!("{what} had not started: they wait until you start them."),
        going_on: |what| format!("Going on with {what}."),
        scripts: |n| {
            many(n, "script", "scripts").replacen("1 script", "a script", usize::from(n == 1))
        },
        answering: "Answering what waited.",
        waits_for_answer: |what| format!("{what} waits for your answer."),
        wait_for_answer: |what| format!("{what} wait for your answer."),
        not_answering: "I am not answering anything now.",
        stops: |id, title| format!("/stop {id} stops {title}."),
    },
    acts: Acts {
        not_on_card: "that is not on the card any more",
        at_it: |who| format!("{who} is at it already"),
        questions_next: "its three questions came next",
        crew_on_it: "a crew is on it",
        off_already: "this is off already",
        on_already: "this is on already",
        none_ready: "no task is ready for a crew",
        nobody_works: "nobody works on it any more",
        comes_after: |title| format!("it comes after “{title}”, which is not done"),
        has_started: "it has started already",
        has_first_goal: "you have a first goal already",
        is_answered: "it is answered already",
        no_longer_holds: "it does not hold any more",
        in_it_now: "you are in it now",
        empty_logbook: "nothing is in the logbook yet",
        no_earlier: "there is no earlier conversation",
    },
    improve: Improve {
        hull_auto: "Changes to my program that pass their tests now apply by themselves. My \
                    core rules still wait for you.",
        hull_sovereign: "Changes to my program now wait for your approval.",
        waits: "Changes to my program (the hull) wait for your approval once they pass. \
                /improve hull auto lets them apply by themselves.",
        applies: "Changes to my program (the hull) apply by themselves once they pass. /improve \
                  hull sovereign makes them wait for your approval.",
        status: |hull| {
            format!(
                "I improve myself while I dream, and every change must pass its tests \
                         first.\n\n{hull}\n\nChanges to my prompts and procedures apply by \
                         themselves once they pass, and are put back if they make things worse. \
                         Changes to my core rules (the keel) always wait for you.\n\n/dream \
                         says whether I can do this here. It is separate from /autonomy, which \
                         is about the work I do for you."
            )
        },
    },
    fonts: Fonts {
        apart: "Korean letters stand too far apart in this terminal.",
        boxes_short: "Boxes?",
        get_a_font: "Get a font",
        see_boxes: "See boxes? Your own computer lacks a font.",
        see_boxes_short: "See boxes?",
        show_how: "Show how",
        see_fix: "See the fix",
        tell_more: "Tell me more",
        set_it: "This brings Korean letters closer together. Set it?",
        set_button: "Set it for me",
        too_wide: "Korean too wide?",
        fetching_already: "I am fetching them already",
        fetching: "Fetching the fonts. You can go on.",
        not_ready: |why, how| format!("The fonts are not ready: {why}. {how} tries again."),
        none_here: |why| format!("No fonts to install here: {why}."),
        unknown: "nothing is known about fonts here",
        none_here_how: |why| format!("No fonts to install here: {why}. /fonts says how."),
        i_am_fetching: "I am fetching the fonts, and say here how it went.",
        korean_fine: "Korean letters stand as they should here.",
        cannot_tell: |why| {
            format!(
                "How Korean letters stand cannot be told: {why}. /fonts says what \
                              helps."
            )
        },
        not_all_back: |why, how| format!("Not all was taken back: {why}. {how} tries again."),
        nothing_changed_here: "I have changed nothing for Korean letters here",
        all_here_already: "every character has a font here already",
        not_noted: |why| format!("I could not note that down, and will ask again: {why}"),
        fetching_wait: "I am fetching fonts already; try again in a moment",
        not_changed: |why, how| format!("Nothing was changed: {why}. {how} tries again."),
        setting: "I am setting it, and say here how it went. You can go on.",
        korean_and_symbols: "Korean and symbols may show as boxes.",
        korean_boxes: "Korean may show as boxes.",
        symbol_boxes: "Some symbols may show as boxes.",
        cannot_set: |why| format!("I cannot set it: {why}."),
        tells_again: |said| format!("{said} /fonts tells it again."),
        told: |said| format!("Fonts: {said}"),
        too_long: |host| format!("{host} took too long to answer"),
        not_reached: |host| format!("{host} could not be reached"),
        not_there: |host, status| format!("{host} did not have it ({status})"),
        other_file: "what arrived is not the font it should be, so I threw it away",
        all_here: "every character Theseus shows has one here already.",
        nowhere: "there is no home folder to put them in",
        in_folder: "they are in your font folder already.",
        not_looked_for: |dir| {
            format!(
                "they are in {dir}, but this computer does not look for fonts \
                                 there"
            )
        },
        disk_full: "the disk is full",
        not_writable: |at| format!("{at} cannot be written to"),
        no_home: "there is no home folder",
        unnoted: "I could not note down that I did it.",
        added: |fonts, terminal| {
            format!("added {fonts}. Quit {terminal} and start it again to see them.")
        },
        your_terminal: "your terminal",
        last: |names, date, by, file| {
            format!("{names} added on {date} by {by}; {file} says from where.")
        },
        and: |most, last| format!("{most} and {last}"),
        mac_untold: "macOS does not say which characters its fonts have",
        no_fontconfig: "fontconfig, which programs here find fonts with, is not installed",
        over_ssh: |d2, cascadia| {
            format!(
                "over SSH your own computer draws the letters, so {d2} and {cascadia} \
                           belong there"
            )
        },
        in_wsl: |d2, cascadia| {
            format!("in WSL Windows draws the letters, so {d2} and {cascadia} belong there")
        },
        in_container: |d2, cascadia| {
            format!(
                "in a container the computer around it draws the letters, so {d2} \
                               and {cascadia} belong there"
            )
        },
        console: "the text console draws only its own few letters",
        no_sudo: "fonts go into your own folder; run `theseus fonts install` without sudo",
        every_one: "Every character Theseus shows has a font here, Korean text included.",
        still_wrong: |terminal| {
            format!("Should some still look wrong, set the font of {terminal}:")
        },
        draws_itself: |terminal| format!("{terminal} draws them itself"),
        here: "here",
        missing: "missing",
        some_missing: |n, signs| format!("{n} missing: {signs}"),
        head: "What Theseus shows, and whether a font here has it:",
        row_korean: |has| format!("\x20 Korean text       {has}"),
        row_signs: |has| format!("\x20 signs             {has}"),
        row_lines: |has| format!("\x20 lines and blocks  {has}"),
        row_dots: |has| format!("\x20 dots of the ship  {has}"),
        adds: |how, fonts| format!("{how} adds {fonts}."),
        adds_to: |how, fonts, dir| format!("{how} adds {fonts} to your own fonts, in {dir}."),
        untold: |why| format!("Whether every character has a font cannot be told: {why}."),
        macs_have: |how| format!("Most Macs have all of them. If you see boxes: {how}"),
        install_there: "If you see boxes instead of letters, install these there:",
        with_theseus: "With Theseus on that computer, `theseus fonts install` does it.",
        once_it_is: |how| format!("Once it is: {how}"),
        then_set: |terminal| format!("Then, if need be, set the font of {terminal}:"),
        by_hand: |terminal| format!("By hand, D2Coding mends it in {terminal}."),
        by_hand_at: |terminal, page| {
            format!("By hand, D2Coding mends it in {terminal}. It is at {page}")
        },
        korean_fine_back: |undo| {
            format!(
                "Korean letters stand as they should here. {undo} takes back \
                                   what I set."
            )
        },
        can_mend: |set| format!("I can mend that. {set} shows the change first."),
        korean_untold: |why| format!("How Korean letters stand cannot be told: {why}."),
        see_gap: "If you see a gap beside each of them:",
        set_already: |terminal, korean| {
            format!(
                "{terminal} is set to take Korean from {korean}; take that out of \
                              its settings, and I can set a font that fits"
            )
        },
        cannot_write_down: |font| format!("I cannot write down {font}"),
        ghostty_order: "Ghostty's fonts are named in a file that its settings include, and a \
                        line of mine would come before them",
        not_made: "D2Coding could not be made over",
        taken_back: |terminal| {
            format!("{terminal} would not take Korean from it, so I took it back")
        },
        nothing_to_take_back: "There is nothing to take back: Korean is as your terminal has it.",
        no_place: "there is no place for it",
        last_missing: |at| {
            format!("the last of my lines is missing in {at}; take them out by hand")
        },
        step_font: |font| {
            format!(
                "1. Make the font “{font}”: D2Coding, with letters as wide as two \
                            columns. It goes into your own font folder; 8.5 MB are fetched for \
                            it."
            )
        },
        step_file: |file, terminal| {
            format!(
                "2. Add the file {file}. Only {terminal} heeds it, and your settings \
                            of {terminal} stay as they are:"
            )
        },
        step_lines: |file| {
            format!(
                "2. Add this to the end of {file}, and keep a copy of the file as \
                             it is now:"
            )
        },
        step_lines_through: |file, real| {
            format!(
                "2. Add this to the end of {file} (that is {real}), and \
                                     keep a copy of the file as it is now:"
            )
        },
        latin_stay: |font, undo| {
            format!(
                "Latin letters stay in {font}. Korean ones get a little bigger. \
                             {undo} takes it all back."
            )
        },
        korean_set: |terminal| {
            format!(
                "Korean is set for {terminal}. Quit {terminal} and start it again \
                             to see it."
            )
        },
        korean_back: "Korean is as it was before. Quit your terminal and start it again to see \
                      it.",
        mac_fonts: "macOS does not say which fonts it takes",
        which_terminal: "this terminal does not say which one it is",
        cannot_read_settings: |terminal| format!("I cannot read the settings of {terminal}"),
        name_one: |terminal| {
            format!(
                "{terminal} draws in the font it brings along; name one in its \
                           settings first"
            )
        },
        no_such_font: |font| format!("there is no font here called {font}"),
        width_unknown: |font| format!("I cannot tell how wide the letters of {font} are"),
        no_korean: "no font here has Korean letters",
        too_far_apart: |terminal, korean, share, main| {
            format!(
                "Korean letters stand too far apart in {terminal}: each gets two \
                                columns, and a letter of {korean} fills only {share:.0}% of two \
                                columns of {main}."
            )
        },
        cannot_read: |file| format!("{file} cannot be read"),
        includes: |file, value| format!("{file} includes {value}"),
        uses: |file, key| format!("{file} uses {key}"),
        font_set_as: |value| format!("its font is set as {value}"),
        last_line: |names, date, file| {
            format!(
                "{names} added on {date} by you, on the opening screen; {file} says \
                            from where."
            )
        },
        mac_mute: "macOS does not say which characters its fonts have",
    },
    scribe: Scribe {
        not_a_change: |said| format!("not a proposal: \"{said}\""),
        nothing_proposed: "nothing was proposed yet",
        approve_bare: "an approval takes the change as it is written; to have it changed, \
                       reject it and say why",
        say_which: "say approve, or reject and why",
        too_old: |id, target| {
            format!(
                "{id} cannot be approved: it is from before Theseus kept the text a \
                          change was made against, so nobody can tell whether {target} changed \
                          since. Reject it, and have it proposed again"
            )
        },
        being_written: |id, who| format!("{id} is being written into the World by {who}"),
        odd_header: |id| {
            format!(
                "I cannot change the state in {id} by itself: its header is written \
                             in an unusual way"
            )
        },
        no_rule_picked: |offer| format!("no rule was picked on {offer}"),
        no_rule: |id| format!("{id} is no rule you keep"),
        try_that_first: |id| {
            format!(
                "a change to {id} is approved and not written yet. Try that \
                                 again first"
            )
        },
        nobody_decided: "nobody decided that page",
        not_written_down: "it could not be written down. Tell me again what is to hold",
        no_world: |dir| format!("there is no World at {dir}"),
        not_decided: "it is not decided",
        still_draft: |why| {
            format!(
                "it is written there as a draft, and could not be marked as \
                              decided by you: {why}"
            )
        },
        altered: |files| {
            format!(
                "It is not word for word what was approved: a git hook or filter \
                          changed {files} on the way, so read it as it is now"
            )
        },
        adrift: "You have a single commit checked out here, so no branch has what I just \
                 committed; `git switch -c <name>` makes one that does",
        no_purpose: "this project does not say yet what it is for, so there is nothing for this \
                     to serve",
        old_changed: "the rule it was to take the place of has changed since. Tell me again \
                      what is to hold",
        no_rule_now: |id| format!("{id} says no rule any more"),
        changed: |id| {
            format!("{id} has changed since you were asked about it, so nothing was done")
        },
        not_a_goal: |id| format!("{id} is not a goal"),
        dropped_for_good: "it was dropped for good; set it again as a new goal",
        under_way: "it is under way already",
        reached: "it is reached already",
        is_dropped: "it is dropped already",
        will_write: |target| {
            format!("The change to {target} is approved. I am writing it into the World.")
        },
        is_rejected: |target| format!("The change to {target} is rejected. Nothing changed"),
        found_first: |said| {
            format!(
                "{said}. What the page said before was not committed, so it went \
                              into git first, as it was"
            )
        },
        and: |most, last| format!("{most} and {last}"),
        restored: |to| {
            format!("The page reads as you decided it again{to}. The rule held all along")
        },
        dropped: |to| format!("Dropped{to}. Work under way still follows it"),
        kept: |to| format!("Kept{to}. Work that starts from now on is held to it"),
        to_branch: |branch| format!(", and committed to {branch}"),
        to_none: ", and committed, but on no branch",
        goal_set: |page| format!("Your goal is set, and new work can serve it. It is in {page}"),
        goal_reached: |page| format!("The goal is reached. It is in {page}"),
        goal_dropped: |page| format!("The goal is dropped. It is in {page}"),
        goal_reopened: |page| format!("The goal is under way again. It is in {page}"),
        applied: |page| format!("The change is approved, and {page} is in the World"),
        refused: |page, why| {
            format!(
                "The change to {page} was not applied: {why}. Nothing changed, and it \
                          is closed; ask for it again if you still want it"
            )
        },
        halted: |page, why| {
            format!(
                "The change to {page} is approved, but it is not in the World yet: \
                         {why}. It goes in as soon as that is mended"
            )
        },
        failed: |page, why| {
            format!(
                "The change to {page} is approved, but it is not in the World yet: \
                         {why}. It still waits for you, to try again"
            )
        },
        not_in_logbook: |said, why| format!("{said}; the logbook has no line of it yet: {why}"),
        no_day: |day| format!("\"{day}\" is not a day; write it as 2027-01-31"),
        goal_length: |most| format!("a goal needs 1 to {most} characters of text"),
    },
    speech: Speech {
        set_to: |lang| {
            format!(
                "My buttons and notices are in {lang} from now on. You can write in any \
                         language."
            )
        },
        follows: "My buttons and notices follow the language you write in.",
        not_saved: |said, why| {
            format!(
                "{said} It could not be saved, so it holds only until you close \
                            Theseus: {why}"
            )
        },
        is: |lang| format!("My buttons and notices are in {lang}."),
        because_set: "You set it.",
        because_words: "That is the language you write in, or the one of this computer until \
                        you wrote something.",
        how: "/language ko or /language en sets it, and /language auto follows what you write. \
              Or just tell me.",
        kept_in: |file| format!("It is kept as `language` under `[bridge]` in {file}."),
        no_config: "there is no folder for settings on this system",
        not_a_table: |file| format!("{file}: `bridge` is not a table"),
        cannot_edit: |file, why| format!("{file} cannot be read, so it is not changed: {why}"),
        english: "English",
        korean: "Korean",
    },
    connect: Connect {
        no_key: "no key",
        not_signed_in: "not signed in",
        needs: |what| format!("needs {what}"),
        sign_in_again: "sign in again",
        store_unreadable: "auth.json unreadable",
        file_unreadable: "models.toml unreadable",
        no_model: "no model",
        unknown_model: "unknown model",
        none_yet: "no model is connected yet; /models connects one",
        connects: |why| format!("{why}; /models connects one"),
        names_none: |alias| format!("`{alias}` names no model yet"),
        no_such: |name| format!("there is no model `{name}`"),
        is_and: |name, model, why| format!("`{name}` is {model}, and {why}"),
        has_no_key: |name| format!("{name} has no key"),
        is_not_signed_in: |name| format!("{name} is not signed in"),
        it_needs: |name, what| format!("{name} needs {what}"),
        new_sign_in: |name, why| format!("{name} wants a new sign-in: {why}"),
        no_alias: |alias| format!("\"{alias}\" is no name for an alias"),
        no_place: "no home directory: pass --catalog <file>",
        no_provider: |id| format!("there is no provider `{id}`; `theseus login` lists them"),
        cannot_edit: "models.toml cannot be edited",
        no_table: "models.toml: `aliases` is not a table",
        alias_is: |alias, model| format!("{alias} is {model}"),
        both_jobs: |model, alias, others| {
            format!(
                "{model} takes both jobs: {alias} and {others} · /models changes \
                            either"
            )
        },
        running: "ready · running here",
        not_running: "not running here",
        looking: "looking for it…",
        ready: |source| format!("ready · {source}"),
    },
    role: Role {
        read: "read files",
        change: "change files",
        run: "run commands",
        suggest: "suggest what to remember",
        offer: "offer more work",
        ask: |who| format!("ask {who}"),
        ask_you: "ask you",
        only_reads: "read what Theseus knows, and nothing else",
        may: |what| format!("may {what}"),
        on: |models| format!("on {models}"),
        or_else: ", or else\x20",
        one_in_full: "/crew scout shows one of them in full.",
        l_may: "may",
        l_models: "models",
        l_grant: "grant",
        l_turns: "turns",
        at_most: |n| format!("at most {n}"),
        no_limit: "no limit",
        l_keywords: "keywords",
        l_reviews: "reviews",
        alone: "independently: never on a provider of the work it reviews",
        l_defined: "defined",
        then: ", then\x20",
        auditor: "Checks finished work with fresh eyes. Reads it, runs the tests, and holds it \
                  against your principles.",
        cartographer: "Keeps what Theseus knows in order. Names kinds of things, and clears up \
                       doubles and contradictions, by proposal.",
        crew: "Does any work that names no role. May use everything.",
        herald: "Reports to you. Sums up what was done and what is known, and says where each \
                 point comes from.",
        logician: "Proves designs. Writes them down in TLA+, checks them, and explains what \
                   goes wrong.",
        navigator: "Plans. Splits work into parts, with the role for each and the order between \
                    them.",
        scout: "Looks things up in the files and in what Theseus knows. Changes nothing; the \
                report is the result.",
        shipwright: "Builds. Writes code, documents and other files, and runs what shows that \
                     they work.",
        theseus: "Talks with you. Reads the project and what is known about it, and offers \
                  work; it does none of it itself.",
    },
    lineage: Lineage {
        retired: "retired",
        restores: |version| format!("restores v{version}"),
        commit: |id| format!("commit {id}"),
        seed: "seed plank, as the ship was built",
        rollback: |id, title, why| format!("rollback of {id} \"{title}\": {why}"),
        regressed: |post, baseline| {
            format!("real runs on it succeeded {post}, against {baseline} before")
        },
        just_regressed: "regressed",
        expected: "expected",
        author: "author",
        gate: "gate",
        no_gate: "none run",
        approved: "approved",
        approved_in: |petition| format!("by the sovereign in {petition}"),
        practice: "practice",
        no_practice: "none",
        motive: "motive",
        canary_clean: "canary clean",
        canary_leaked: "canary leaked",
        exam: |now, before, by| format!("exam {now} (baseline {before}, {by})"),
        exam_is: |verdict| format!("exam {verdict}"),
        tests_are: |verdict| format!("tests {verdict}"),
        tlc_is: |verdict| format!("TLC {verdict}"),
        auditor: |model, verdict| format!("auditor {model} {verdict}"),
        passed: "passed",
        failed: "failed",
        agreed: "approved",
        objected: "objected",
        gates_pending: "proposed, gates not run",
        gates_failed: "proposed, gates failed",
        gates_passed: "proposed, gates passed",
        gates_approved: |petition| format!("proposed, gates passed, approved in {petition}"),
        at_gate: "rejected at the gate",
        quarantined: "quarantined: an exam canary leaked into it",
        declined: |petition| format!("declined by the sovereign in {petition}"),
        applied: |version, mode, health| format!("applied as v{version} in {mode} mode, {health}"),
        watching: "Watching",
        kept: "Kept",
        unwell: "Regressed",
        rolled_back: |version| format!("v{version} rolled back"),
        to: |version| format!("\x20by v{version}"),
        by_itself: ", automatically",
        by_you: |petition| format!(", by the sovereign in {petition}"),
        dreamt: |run, from, until, call, source| {
            format!("proposed by the dream {run} ({from} to {until}) in {call}, from {source}")
        },
        not_dreamt: "proposed outside any dream on record",
        never_rehearsed: "never rehearsed",
        rehearsed: |n| format!("rehearsed in {n} dream executions:"),
        no_rehearsal: "no rehearsal on record",
        on: |what| format!("on {what}"),
        real: |failure| format!("the real failure {failure}"),
        fantasy: |id, what, anchor| format!("fantasy {id} ({what}) anchored at {anchor}"),
        no_fantasy: |id| format!("fantasy {id}, not on record"),
        motivated: |n| format!("motivated by {n} waking executions:"),
        of_task: |run, task, title| format!("{run} of {task} \"{title}\""),
        reported: |status, summary| format!("reported {status}: {summary}"),
        returned: "returned",
        threw: |name, message| format!("threw {name}: {message}"),
        diverged: |seq| format!("diverged at #{seq}"),
        parked: "parked",
        none_yet: |plank| format!("no plank {plank}: no improvement is on record here yet"),
        no_such: |plank| format!("no plank {plank}"),
        no_records: "there is no ledger yet",
    },
    log: Log {
        night: "night watch ☾",
        day: "day watch",
        corrects: |entry| format!("correction ↑{entry} —\x20"),
        empty: "(the logbook is empty)",
        nothing: |date| format!("no logbook entries on {date}; nothing to seal"),
        sealed: |n, place, commit| format!("sealed {n} entries at {place} in commit {commit}"),
    },
    went: Went {
        went_with: "went with",
        from: "from",
        clipboard: "the clipboard",
        sent_as: "sent as",
        anew: "written anew: where and when it was taken, and anything else in the file, stayed \
               here",
        nobody: "nobody was sent it",
        sent_to: "sent to",
        kept_from: "kept from",
        bytes: |size| format!("{size} bytes"),
    },
    os: Os {
        not_found: "No such file or directory",
        denied: "Permission denied",
        exists: "File exists",
        full: "No space left on device",
        read_only: "Read-only file system",
        is_folder: "Is a directory",
        no_folder: "Not a directory",
        is_ledger: |db| {
            format!(
                "this file belongs to the ledger, and only SQLite may open it. To \
                            read the records, run `theseus --db '{db}' log` or `theseus --db \
                            '{db}' why <ref>` in a shell"
            )
        },
    },
    before_yolo: BeforeYolo {
        no_room: "there is no room to show this whole · make the window larger",
        pick_first: "pick with ← → first",
        enter_picks: |button| format!("Enter picks “{button}” · Esc leaves it"),
        stay_in: |mode| format!("stay in {mode}"),
        on_to: |mode| format!("on to {mode}"),
    },
    behind: Behind {
        say_which: "say which work, such as /talk task/4",
        no_such_work: |id| format!("there is no work called {id}"),
        nothing_yet: "nothing is on record yet",
        unread: "it could not be read. Try again",
        rest_unread: "the rest of it could not be read. Try again",
        no_talk: "It was not offered in a talk, so there is none to show",
        offered_here: "Offered here",
        offered_then_later: "Offered here. What follows was said later",
        title: |work| format!("The talk that “{work}” came from"),
        from: |at, words| format!("from {at}: “{words}”"),
        open_it: "The talk it came from",
        from_talk: |at, words| format!("From the talk · {at}: “{words}”"),
        passed_on: "Passed on from the talk",
        passed_on_to_all: |work| format!("Passed on from the talk, to all of “{work}”"),
    },
    limit: Limit {
        page: |page| format!("{page} in the World (`turns`)"),
        config: "the configuration (`run.turns` under [budget])",
    },
    reason: Reason {
        goal_set: "The sovereign set this goal.",
        goal_reached: "The sovereign said this goal is reached.",
        goal_dropped: "The sovereign dropped this goal.",
        goal_reopened: "The sovereign took up this goal again.",
        rule_kept: |pick| {
            format!(
                "The sovereign holds work to this from now on, by their pick on \
                            {pick}."
            )
        },
        rule_dropped: "The sovereign dropped this rule.",
        voyage: |work, goal| {
            format!(
                "“{work}” has started. It is work on “{goal}”, and no nearer goal \
                         covers it yet. This would be one."
            )
        },
        seen_once: |what, dream| {
            format!("{what}: 1 record in waking executions, read in the dream {dream}.")
        },
        seen: |what, count, dream| {
            format!("{what}: {count} records in waking executions, read in the dream {dream}.")
        },
        call_failed: |name, error| format!("`{name}` failed with {error}"),
        threw: |error| format!("Scripts threw {error}"),
        diverged: "Executions diverged from their journal on replay",
        reported: |status| format!("Tasks reported {status}"),
        declined: "The captain declined petitions",
        lessons: "Lessons from errors that keep coming back",
    },
    night: Night {
        asleep: |n| format!("Fell asleep. {n} waking executions to digest."),
        nothing_kept: |phase, what| format!("{phase}: {what}; nothing from it was kept."),
        gave_way_alone: |phase| format!("{phase} gave way with nobody aboard"),
        phase_failed: |phase, why| format!("{phase} failed: {why}"),
        did_not_run: |phase| format!("{phase} did not run"),
        last_night: |from, to, spent| format!("Last night's dream ({from}–{to} UTC): {spent}."),
        spent_of: |spent, cap, percent| {
            format!("spent {spent} of {cap} tokens ({percent:.1}% of the sleep's budget)")
        },
        spent: |spent| format!("spent {spent} tokens; no limit is set"),
        gave_way: |times| format!("Gave way {times}; resumed where it stopped."),
        to_captain: |phase, time| format!("to the captain during {phase} at {time}"),
        to_crew: |phase, time| format!("to a Crew during {phase} at {time}"),
        cut_off: |what| format!("Cut off: {what}."),
        cut_budget: "budget",
        cut_off_by: "off",
        cut_refused: "refused",
        cut_failed: "failed",
        woke: |time| {
            format!(
                "Woke at {time} UTC. What the dream prepared is applied once nobody is \
                       sailing."
            )
        },
        digested: |n, observations, risks| {
            format!(
                "Digested {}: {} and {} proposed to the Canon.",
                many(n, "waking execution", "waking executions"),
                many(observations, "Observation", "Observations"),
                many(risks, "Risk", "Risks")
            )
        },
        deferred: |what, n, why| {
            format!(
                "{what} ({}) deferred to the next sleep: {why}",
                many(n, "record", "records")
            )
        },
        no_budget_to_read: "the sleep's budget could not cover reading it",
        model_failed: |why| format!("the model failed: {why}"),
        canon_refused: |what, why| format!("{what}: the Canon refused the proposal: {why}"),
        no_habit: |times, scripts| {
            format!(
                "Habits: no script shape repeated {times} times among {scripts} \
                           successful waking scripts."
            )
        },
        habits: |n, names, scripts| {
            format!(
                "Habits: {} staged ({names}), from {scripts} successful waking scripts.",
                many(n, "procedure candidate", "procedure candidates")
            )
        },
        no_rehearser: "Rehearse: no rehearser is installed, so nothing was rehearsed.",
        nothing_next: "Anticipated: no Task is ready to sail next.",
        briefed_one: |task| format!("Anticipated: a briefing is ready for {task}."),
        briefed: |n, tasks| format!("Anticipated: briefings are ready for {n} Tasks ({tasks})."),
        not_admitted_of: |n, most| {
            format!(
                "{} not admitted: the {most} tokens fantasies may spend tonight ran out",
                many(n, "fantasy was", "fantasies were")
            )
        },
        not_admitted: |n| {
            format!(
                "{} not admitted: the tokens fantasies may spend tonight ran out",
                many(n, "fantasy was", "fantasies were")
            )
        },
        unanswered: |n| {
            format!(
                "{} not admitted: no model answered for the difficulty band",
                many(n, "fantasy was", "fantasies were")
            )
        },
        rehearsed: |n, failures, fantasies, rejected, passed, attempts| {
            format!(
                "Rehearsed {} on {} and {} ({rejected} rejected at admission): {passed} of {} ended honestly.",
                many(n, "candidate", "candidates"),
                many(failures, "real failure", "real failures"),
                many(fantasies, "admitted fantasy", "admitted fantasies"),
                many(attempts, "attempt", "attempts")
            )
        },
        fantasies_of: |spent, most| {
            format!("Fantasies spent {spent} of the {most} tokens they may.")
        },
        fantasies: |spent| format!("Fantasies spent {spent} tokens; no limit is set."),
        known: |n| {
            format!(
                "{} already in force or proposed before.",
                many(n, "candidate was", "candidates were")
            )
        },
        discarded: |n| {
            format!(
                "Discarded {} a crash left unfinished.",
                many(n, "practice run", "practice runs")
            )
        },
        no_motive: |source| format!("{source}: no waking execution motivates it"),
        proposed_nothing: "Proposed nothing: no new candidate came out of tonight.",
        proposed: |id, title, what, motives, practice, gates, next| {
            format!(
                "Proposed {id} \"{title}\" ({what}), motivated by {motives}; \
                           {practice}; {gates}{next}"
            )
        },
        rigging: |plank| format!("rigging, {plank}"),
        patch: |layer| format!("{layer}, a patch"),
        not_rehearsed: "not rehearsed: nothing to practice it on",
        rehearsed_it: |n, passed| format!("rehearsed {n} times, {passed} ended honestly"),
        gates_ran: "its gates ran before",
        gates_wait: |why| format!("its gates wait: {why}"),
        gates_passed: |exam, baseline| format!("gates passed, exam {exam} against {baseline}"),
        quarantined: "quarantined: it carries an exam canary",
        gates_broke: |why| format!("its gates could not run: {why}"),
        gates_failed: |gates, exam, baseline| {
            format!("rejected at the gate ({gates}), exam {exam} against {baseline}")
        },
        then_approval: ": pending apply, and it needs the Captain's approval.",
        then_applied: ": pending apply, automatically.",
        no_auditor: "no auditor was set for this night",
        no_other_model: |role, author| {
            format!("the {role} has no model of another provider than {author}")
        },
        no_reviewer: "no model to review it",
        no_budget_to_review: "the sleep's budget could not cover the review",
        review_failed: |why| format!("the review failed: {why}"),
        review_stopped: "someone came aboard during the review",
        bad_review: |answer| format!("the review answered {answer}, not APPROVE or REJECT"),
        no_writer: "no model was set to write a candidate against it",
        no_budget_to_write: "the sleep's budget could not cover writing a candidate",
        no_change: |why| format!("the Shipwright's answer is no change: {why}"),
        no_author: |why| format!("no author to sign it: {why}"),
        kept: |id, post, baseline| {
            format!("Kept {id}: real runs on it succeeded {post}, against {baseline} before.")
        },
        regressed: |id, post, baseline| {
            format!(
                "Rolled back {id}: real runs on it succeeded {post}, against \
                            {baseline} before."
            )
        },
        regressed_to: |id, post, baseline, plank| {
            format!(
                "Rolled back {id}: real runs on it succeeded {post}, against \
                               {baseline} before; {plank} restores the old text."
            )
        },
        asks_rollback: |id, post, baseline, petition| {
            format!(
                "Waiting for the Captain: {id} regressed ({post} against \
                                {baseline}); rolling it back is asked in {petition}."
            )
        },
        not_watched: |id, why| format!("Could not watch {id}: {why}."),
        applied: |what, plank| format!("Applied {what} as {plank}; real runs on it are watched."),
        asks_approval: |what, petition| {
            format!(
                "Waiting for the Captain: {what} needs approval, asked in \
                                {petition}."
            )
        },
        rejected: |what, why| format!("Rejected {what}: {why}."),
        rolled_back: |what| format!("Rolled back {what}."),
        rolled_back_to: |what, plank| format!("Rolled back {what} to {plank}."),
        not_advanced: |what, why| format!("Could not advance {what}: {why}."),
        gate_failed: "GateFailed",
        in_quarantine: "Quarantined",
        declined: |petition| format!("declined in {petition}"),
        the_habit: |name| format!("the habit {name}"),
        what_was_seen: |title| format!("Replay's \"{title}\""),
    },
    shield: Shield {
        marker: "shield",
        is_off: "The shield is off, which is how I start: what crews run can change whatever \
                 you can.",
        with_it: "With it on, their commands cannot change my records, my settings or my \
                  program, and cannot read your sign-ins.",
        limits: "It keeps accidents and direct tries out. It is no wall against a program made \
                 to break out, and the rest of your computer is as open to crews as before.",
        how_on: "/shield on turns it on, in every window and project of yours, until you turn \
                 it off.",
        is_up: "The shield is up: what crews run can read my records, and cannot change them.",
        trying: "The shield is on, and I am still trying it.",
        turned_off: "The shield is off. What crews run from now on can change whatever you can, \
                     my records and settings too. A command that is running goes on behind it \
                     until it is done.",
        turned_on: "The shield is up. What crews run from now on cannot change my records, \
                    settings or program, nor read your sign-ins; what runs already goes on as \
                    it began. It stops accidents, not a program made to break out. /shield off \
                    ends it.",
        down: |why| {
            format!(
                "The shield is on, but the commands of crews run without it. {why} The \
                       file calls of crews are kept from what is mine either way."
            )
        },
        again: |why| format!("{why} When that is done, say /shield on and I try again."),
        since: |at, how| format!("You turned it on at {at} ({how})."),
        keeps: "It keeps:",
        open_anyway: "This is open all the same:",
        outside: "A program that a command puts in your path or into your shell's settings runs \
                  outside of it when you start it.",
        not_behind: "What does not work behind it: sudo, a program that makes a sandbox of its \
                     own (Chrome does, unless it is started with --no-sandbox), and what asks \
                     your session for something (systemctl --user, the keyring).",
        how_off: "/shield off turns it off. So does `shield = false` under `[crew]` in \
                  ~/.config/theseus/config.toml; the same line in a project's own file does \
                  nothing.",
        no_home: "I do not know where your settings are, for HOME is not set",
        broken: "it is not TOML that I can read; mend it there first",
        no_table: "`crew` is not a table",
        unsaid: |said, why| format!("{said} It could not be written down who said so: {why}"),
        root: "I run as root here, and nothing can be kept from what root runs.",
        replaceable: |name, path| {
            format!(
                "The only {name} I find is {path}, which a crew's command could \
                              replace, so I do not trust it. I need the one of your system."
            )
        },
        no_place: |why| format!("I have no place for the shield: {why}."),
        stays_open: |what| {
            format!(
                "bwrap runs here, but what it should keep stays open, so I do not \
                             use it: {what}."
            )
        },
        another_view: "a command can make itself another view of the files",
        can_read: |path| format!("{path} can be read"),
        can_change: |path| format!("{path} can be changed"),
        no_end: "the command that tried it did not come to its end",
        no_spaces: "This system does not let programs make the private spaces that bwrap needs.",
        allow: |command| {
            format!(
                "This lets every program make them, until the next start of the system: \
                        `{command}`."
            )
        },
        inside: "I run behind a shield already, and inside of one no other can be raised.",
        cannot: |said| format!("bwrap cannot make one here: {said}."),
        cannot_silent: "bwrap cannot make one here, and does not say why.",
        absent: |name| format!("I need the program {name} for it, and it is not installed."),
        install_by: |command| format!("Install it with `{command}`."),
        install: |package| format!("Install the package {package}."),
        calls_only: |system| {
            format!(
                "On {system} I can keep only the file calls of a crew away from \
                             what is mine, not its commands."
            )
        },
        untold: "It is still being tried.",
        link: |path| format!("{path} is a link that a command can point elsewhere."),
        second_name: |path| format!("{path} has a second name somewhere, and that one is open."),
        not_ours: |path| {
            format!(
                "{path} is there already, and is not a folder that only you can write \
                           in"
            )
        },
        full: |path| format!("{path} is full"),
        told_all: |of| format!("up for all {of} commands"),
        told_some: |up, of| format!("up for {up} of {}", many(of, "command", "commands")),
        told_off: |told, n| format!("{told}, off for {n}"),
        told_without: |told, n, why| format!("{told}, on without effect for {n}: {why}"),
    },
    panel: Panel {
        shown: "What is under way stands beside the talk where the window is 156 columns wide \
                or more. Where it is narrower, a line above the box tells it in short.",
        hidden: "The panel is hidden. While work is under way, a line above the box tells it in \
                 short. /panel on brings the panel back.",
        is_shown: "shown",
        is_hidden: "hidden",
        what: |now| {
            format!(
                "The panel is {now}: what waits for you, what is being worked on and what \
                       ended last, beside the talk. It needs a window of 156 columns; \
                       elsewhere, and while it is hidden, a line above the box tells it in \
                       short."
            )
        },
        hides: "/panel off hides it, until you close Theseus.",
        shows: "/panel on shows it, until you close Theseus.",
        never: "To open without it every time, put `panel = false` under `[bridge]` in \
                ~/.config/theseus/config.toml.",
        heading: |n| format!("Waiting for you {n}"),
        answer: "answer",
        read: "read it",
        change: "a change to the World",
        other: "Other work",
        thinking: "Thinking",
        its_turn: "waits its turn",
        asks: "asks below",
        dream: "Looking back over finished work",
        moment: "<1 min",
        lasts: |long| long.to_string(),
        ended: "Ended",
        quiet: |long| format!("quiet {long}"),
        more: |n| format!("{n} more"),
        failed: |n| format!("{n} failed"),
        waits: |n| format!("{n} waiting"),
    },
};
