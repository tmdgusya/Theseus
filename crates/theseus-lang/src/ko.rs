//! What the bridge says, in Korean: polite and short (해요체). A particle right after something put in
//! is chosen by [`josa`]; most texts are worded so that none is needed.

use crate::ear::Tells;
use crate::josa;
use crate::letters::hangul;
use crate::texts::*;

pub const TEXTS: Texts = Texts {
    own_name: "한국어",
    ear: Tells {
        letter: hangul,
        marks: &[],
    },
    time: Time {
        date: |month, day| format!("{month}월 {day}일"),
        moment: "1분 미만",
        seconds: |n| format!("{n}초"),
        minutes: |n| format!("{n}분"),
        short_minutes: |n| format!("{n}분"),
        hours: |h, m| format!("{h}시간 {m}분"),
        days: |d, h| format!("{d}일 {h}시간"),
    },
    mode: Mode {
        ask: "작업을 하나하나 직접 시작해요",
        pilot: "시작은 직접, 세부 작업은 이어서 해요",
        auto: "pilot처럼 하되 질문은 적게 해요",
        yolo: "스스로 작업을 시작해요",
        already: |mode, means| format!("이미 {mode} 모드예요 · {means}"),
        now: |mode, means| format!("{mode} · {means}"),
        still: |was, why| format!("아직 {was} 모드예요. yolo로 바꾼 기록을 남기지 못했어요: {why}"),
        unwritten: |mode, means, why| format!("{mode} · {means}. 아직 기록하지는 못했어요: {why}"),
        does_ask: "세부 작업까지 모든 작업을 직접 시작하실 때까지 기다려요",
        does_pilot: "제가 제안한 작업은 직접 시작하시고, 같은 목표의 세부 작업은 알아서 이어 가요",
        does_auto: "pilot과 같고, /dispatch를 입력하시면 준비된 작업을 묻지 않고 모두 시작해요",
        does_yolo: "제가 제안한 작업도, 준비된 다른 작업도 모두 저절로 시작해요",
        since: |mode, at, how| format!("지금은 {mode} 모드예요. {at}에 바뀌었어요 ({how})."),
        from_start: |mode| {
            format!("지금은 {mode} 모드예요. Theseus는 기본으로 이 모드에서 시작해요.")
        },
        stopped_elsewhere: "다른 창의 /stop all",
        in_file: |file| format!("{file}의 [bridge] autonomy"),
        more: "ask, pilot, auto에서는 제가 제안한 작업이 “시작하기”를 고르실 때까지 기다리고, \
               준비된 작업은 /dispatch를 입력하시면 시작해요. pilot과 auto에서는 계획만 세우는 \
               작업이 같은 목표의 세부 작업까지 이어서 시작해요. 그럴 때는 카드에 적어 둬요. \
               나머지 세부 작업은 카드 하나에 모아 기다려요.\n\nyolo는 켜신 뒤에 제안한 \
               작업부터 적용돼요. 먼저 제안한 작업은 그대로 직접 고르셔야 하고, 멈추신 작업은 \
               다시 고르셔야만 시작해요. yolo에서도 답을 기다리는 질문에 대신 답하거나, \
               프로젝트의 원칙(Philosophy)이나 제 핵심 규칙(keel)의 변경을 승인하거나, 비용 \
               한도를 없애지 않아요.\n\nShift+Tab을 누르면 다음 모드로 바뀌고, yolo로 바꾸기 \
               전에는 먼저 여쭤봐요. /autonomy yolo처럼 입력하면 그 모드로 바로 바뀌어요. \
               Theseus를 닫을 때까지 이어져요. 항상 같은 모드로 시작하려면 \
               ~/.config/theseus/config.toml의 `[bridge]` 아래에 `autonomy = \"yolo\"`처럼 적어 \
               주세요. 프로젝트의 .theseus/config.toml에 적은 값으로는 더 많이 묻게만 할 수 \
               있어요.",
        yolo_begins: "yolo · 이제 제가 제안한 작업과 준비된 작업을 모두 묻지 않고 시작해요.",
        ignored: |file, asked, level| {
            format!(
                "이 프로젝트의 {file} 파일에 {asked} 모드로 시작하라고 적혀 있지만 \
                          따르지 않았어요. 덜 묻게 하는 것은 직접 정하셔야 해서, 지금은 {level} \
                          모드예요. {asked}{} 원하시면 /autonomy {asked}{}고 입력해 주세요.",
                josa::eul(asked),
                josa::ira(asked)
            )
        },
        always: |asked, file| {
            format!(
                "항상 그 모드로 시작하려면 {file}의 `[bridge]` 아래에 `autonomy = \
                         \"{asked}\"`{}고 적어 주세요.",
                josa::ira(asked)
            )
        },
    },
    stand: Stand {
        working: "작업 중",
        for_your_answer: "답변 대기",
        its_own_parts: "세부 작업을 기다리는 중",
        stopping: "멈추는 중",
        setting_out: "출발하는 중",
        done: "완료",
        stopped: "중단됨",
        in_part: "일부만 완료",
        blocked: "막힘",
        failed: "실패",
        yours_to_start_after: |after| format!("직접 시작해 주세요, {after}"),
        yours_to_start: "직접 시작해 주세요",
        plan_first: "계획이 끝날 때까지 대기",
        until_dispatch: "/dispatch를 입력할 때까지 대기",
        no_crew_free: "쉬는 크루가 생길 때까지 대기",
        after_undone: |title, how| format!("“{title}” 다음 ({how})"),
        after: |title| format!("“{title}” 다음"),
        after_more: |title, n| format!("“{title}” 외 {n}개 다음"),
        being_stopped: "멈추는 중",
        was_stopped: "중단됨",
        is_blocked: "막힘",
        is_in_part: "일부만 완료",
        under_way: "진행 중",
        in_line: "순서 대기",
        unfinished: "못 마침",
        draft: "초안",
        no_longer: "유효하지 않음",
        settled: "확정",
        unsaid: "확정 여부가 적혀 있지 않음",
    },
    parts: Parts {
        again_from: |title| format!("“{title}”부터 다시 시작"),
        start_all: |n| format!("{n}개 모두 시작"),
        start_this: "세부 작업 시작",
        start: |n| format!("세부 작업 {n}개 시작"),
        count: |n, what| format!("{what} {n}개"),
        so_far: |all, states| format!("세부 작업 {all}개: {states}"),
    },
    ground: Ground {
        folder: "프로젝트 폴더가 없어졌어요",
        records: "제 기록이 없어졌어요",
        read_only: "여기에 쓸 권한이 없어요",
        full: "디스크가 가득 찼어요",
        held: "다른 곳에서 제 기록을 쓰고 있어요",
        git_gone: "git 기록이 없어졌어요",
        git_held: "git이 잠겨 있어요",
        what_folder: |at| format!("이 프로젝트의 폴더가 없어졌어요: {at}"),
        what_records: |at| format!("이 프로젝트에 대한 제 기록이 없어졌어요: {at}"),
        what_read_only: |at| format!("이곳에 쓸 권한이 없어요: {at}"),
        what_full: |at| format!("디스크가 가득 찼어요. 제 기록이 있는 곳이에요: {at}"),
        what_held: |who, at| format!("{who}{} 제 기록을 붙잡고 놓지 않아요: {at}", josa::i(who)),
        another_program: "다른 프로그램",
        what_git_gone: |at| format!("이 프로젝트의 git 기록이 없어졌어요: {at}"),
        what_git_held: |at| format!("git이 이 파일 때문에 잠겨 있어요: {at}"),
        safe_folder: "지금 보이는 내용은 화면에만 남아 있고, 새로 하는 일은 저장되지 않아요.",
        safe_records: "저와 나눈 대화와 지난 작업의 기록이에요. 직접 만드신 파일은 들어 있지 \
                       않아요. 지금 보이는 내용은 화면에만 남아 있고, 새로 하는 일은 저장되지 \
                       않아요.",
        safe_until_now: "지금까지 나눈 대화와 작업은 저장되어 있어요. 새로 하는 일은 저장되지 \
                         않아요.",
        safe_git_gone: "대화는 계속할 수 있고 저장도 돼요. 그동안 목표와 규칙은 바꿀 수 없어요.",
        safe_git_held: "동의하신 내용은 저장되어 있지만, 아직 World에는 반영되지 않았어요.",
        mend_folder: "폴더를 되돌려 놓으시면 이어서 할게요. 일부러 지우셨다면 Ctrl+C로 저를 \
                      닫아 주세요.",
        mend_records: "기록을 되돌려 놓으시면 이어서 할게요. 일부러 지우셨다면 Ctrl+C로 저를 \
                       닫고 다시 열어 주세요. 새 기록으로 시작해요.",
        mend_read_only: "다시 쓸 수 있게 해 주시면 이어서 할게요.",
        mend_full: "공간을 비워 주시면 이어서 할게요.",
        mend_held: "기록을 열어 둔 프로그램을 닫아 주시면 이어서 할게요.",
        mend_git_gone: "폴더를 되돌려 놓으시면 이어서 할게요.",
        mend_git_held: "그 파일이 없어지는 대로 바로 적을게요. 지금 쓰고 있는 git이 없다면 \
                        도중에 끊긴 흔적이니, 그 파일을 지워 주세요.",
        waits_in_box: "쓰신 말은 입력창에 두었다가, 해결되면 바로 보낼게요",
        moved: |to| {
            format!(
                "이 프로젝트의 폴더가 {to}{} 바뀌었어요. 거기서 이어서 할게요.",
                josa::euro(to)
            )
        },
        taken_away: |file| {
            format!("이 프로젝트에 대한 제 기록이 없어져서 빈 기록으로 시작해요: {file}")
        },
        others: |file| format!("{file}에 다른 기록이 있어요. 그 기록으로 이어서 할게요."),
        another_theseus: |pid| format!("다른 Theseus(프로세스 {pid})"),
        program: |name, pid| format!("프로그램 “{name}”(프로세스 {pid})"),
        deleted: |world| {
            format!("이 프로젝트의 목적이 {world}에서 지워졌어요. git에서 되살려 주세요.")
        },
        on_branch: |branch| {
            format!(
                "이 프로젝트의 목적은 {branch} 브랜치에 있어요. 그 브랜치로 옮기거나 \
                            병합해 주세요."
            )
        },
        bring_back: |world| {
            format!(
                "함께 정한 내용이 {world}에서 없어졌고 어느 브랜치에도 없어요. \
                             되살려 주세요."
            )
        },
    },
    changes: Changes {
        secret: "비밀 정보가 있을 수 있어 보여 주지 않아요",
        not_text: "텍스트 파일이 아니에요",
        too_long: "너무 길어서 보여 주지 않아요",
        unread: "이전 내용을 읽을 수 없었어요",
        new: "새 파일",
        line_ends: "줄바꿈 방식만 바뀜",
        empty: "빈 파일",
        cut_off: "쓰는 도중에 끊겨서 파일이 없을 수도 있어요",
        deleted: |name| format!("{name} (삭제됨)"),
        names_more: |names, n| format!("{names} 외 {n}개"),
        more_files: |n| format!("외 파일 {n}개"),
        meanwhile: |n, names| {
            format!(
                "명령을 실행하는 동안 파일 {n}개가 바뀌었어요. 그 명령이 바꿨는지는 \
                            알 수 없어요: {names}"
            )
        },
        not_there: "지금은 이 파일이 없어요.",
        changed_since: "그 뒤에 다시 바뀌었어요.",
        else_changed: "여기서 다른 무언가가 파일을 바꿨고, 작업은 그 뒤로 이어졌어요:",
        as_it_was: |n| format!("⋯ 그대로인 {n}줄"),
        lines_left: |n| format!("⋯ {n}줄이 더 있지만 여기서는 보여 주지 않아요"),
        nobody_saw: "작업이 실행한 명령이나 다른 작업, 또는 직접 바꾸신 것일 수 있어요. 누가 \
                     바꿨는지 알 수 없어서 바뀐 줄은 보여 주지 않아요. git이 무시하는 파일은 \
                     살펴보지 않아요.",
        unnamed: |n, text| format!("이름을 적지 않은 파일이 {n}개 더 있어요. {text}"),
        head_meanwhile: "명령을 실행하는 동안 바뀐 파일",
        not_whole: "폴더가 커서 명령 뒤에 전부 살펴보지는 못했어요.",
        unlooked: |n| format!("명령 {n}개는 무엇을 바꿨는지 살펴보지 못했어요."),
        unmissed: |n| format!("명령 {n}개가 파일을 지웠는지는 기록에 없어요."),
        unkept: |n| format!("파일에 쓴 기록 {n}건은 바뀐 줄 없이 남아 있어요."),
        head_untold: "알 수 없는 것",
        nothing: "이 작업이 파일을 바꾼 기록이 없어요. git이 무시하는 파일은 살펴보지 않아요.",
        none_ended: "이 대화에서 끝난 작업이 아직 없어요. /changes task/4처럼 작업을 지정해 \
                     주세요",
        not_work: |arg| {
            format!(
                "{arg}{} 작업 번호가 아니에요. task/4처럼 적어 주세요",
                josa::eun(arg)
            )
        },
        no_such_work: |task| format!("{task}{}는 작업은 없어요", josa::ira(task)),
        nothing_on_record: "아직 기록이 없어요",
        unreadable: "기록을 읽을 수 없었어요",
    },
    first: First {
        yes: "네, 이걸로 시작하기",
        earlier: "아니요, 그전에 쓴 걸로 할게요",
        just_talk: "아니요, 그냥 한 말이에요",
        connect: "모델 연결하기",
        agree: "맞아요, 시작하기",
        connect_first: "맞아요, 모델 연결하고 시작하기",
        skip: "건너뛰기",
        again: "다시 시도",
        over: "처음부터 다시",
        no_line: "해당 없음, 그냥 한 말이에요",
        reword: "문구 바꾸기",
        widen: "앞으로 여기서 하는 모든 작업에 적용",
        narrow: "이 목표에만 적용",
        keep: "그대로 두기",
        show: "카드 다시 보기",
        meant: "제 답변이에요",
        asked: "여쭤보는 거예요",
        q_who: "누구를 위한 건가요?",
        q_why: "다 되면 무엇이 좋아지나요?",
        q_rule: "꼭 지킬 것이나 절대 하면 안 되는 것이 있나요?",
        q_goal: "무엇을 할까요?",
        q_who_before: "누가 가장 먼저 쓰나요?",
        q_why_before: "잘 돌아가면 무엇이 좋아지나요?",
        q_wins: "둘 다는 어렵다면 무엇이 먼저인가요? 쓰기 쉬운 것과 기능이 많은 것 중에서 골라 \
                 주세요.",
        just_me: "나만",
        my_team: "우리 팀",
        others: "다른 사람들",
        saves_time: "시간을 아껴요",
        earns: "수익이 생겨요",
        happy: "누군가를 기쁘게 해요",
        easy_wins: "기능이 많은 것보다 쓰기 쉬운 것",
        more_wins: "쓰기 쉬운 것보다 기능이 많은 것",
        simple: "짧고 단순하게 하기",
        as_is: "원래 있던 것은 그대로 두기",
        about: "그럼 아무것도 저장하지 않을게요. 저는 목표를 하나 받아서 짧은 질문을 몇 개 \
                드리고, 동의하시면 작업을 시작해요. 이루고 싶은 일을 하나만 편하게 적어 주세요. \
                그 밖에 할 수 있는 일은 /help에서 볼 수 있어요.",
        why_who: "누구를 위한 것인지에 따라 “이만하면 됐다”의 기준이 달라져요.",
        why_why: "앞으로 하는 모든 일을 이 기준으로 살펴봐요. 그래야 도움이 안 되는 일을 뺄 수 \
                  있어요.",
        why_rule: "작업이 이 기준을 지키게 할게요. 그러면 사소한 것까지 하나하나 여쭤보지 \
                   않아도 돼요.",
        label_why: "좋아지는 것",
        label_wins: "우선하는 것",
        label_rule: "지킬 것",
        label_who: "쓰는 사람",
        label_goal: "첫 목표",
        wide: "앞으로 여기서 하는 모든 작업에 적용",
        narrow_only: "이 목표에만 적용",
        kept_adrift: "특정 커밋을 체크아웃한 상태라 브랜치 없이 git에 커밋해요",
        kept_branch: "지금 있는 브랜치에 커밋해요",
        kept_alone: "이전 버전까지 모두 그 안에 git으로 보관해요",
        writes: |pages, world, why, kept| {
            format!(
                "동의하시면 이 내용을 {world}/에 짧은 페이지 {pages}개로 적고{why}, \
                         {kept}. 그다음 작업을 시작해요."
            )
        },
        yielded: "프로젝트 페이지를 직접 써 두셨으니 그대로 따를게요. 무엇을 할까요?",
        dropped: "목표를 지웠어요. 프로젝트에는 아무것도 저장하지 않았어요. 첫 목표를 말해 \
                  주세요.",
        type_or_choose: "메시지를 입력하거나 ↑ ↓로 고르세요",
        choose_or_reword: "↑ ↓로 고르거나 다르게 말해 주세요",
        type_message: "메시지를 입력하세요",
        choose_or_own: "↑ ↓로 고르거나 직접 입력하세요",
        enter_shows: "Enter로 카드를 다시 보거나 메시지를 입력하세요",
        choose_or_type: "↑ ↓로 고르거나 메시지를 입력하세요",
        change_or_agree: "↑ 바꿀 줄 고르기 · ↓ 동의하기",
        question_in_chat: "Chat에서 질문이 기다리고 있어요",
        card_in_chat: "Chat에서 정리한 내용을 확인해 주세요",
        pick_first: "먼저 ↑ ↓로 골라 주세요",
        can_skip: |why| format!("{why} 건너뛰어도 괜찮아요."),
        how_to_agree: |agree, over| {
            format!(
                "아직 아무것도 저장하지 않았어요. 동의하시면 “{agree}”, \
                               바꾸려면 해당 줄, 그만두려면 “{over}”{} 골라 주세요.",
                josa::eul(over)
            )
        },
        pick_this: |choice| {
            format!(
                "“{choice}”{} 골라 주세요. 글로 쓰신 것만으로는 결정되지 않아요",
                josa::eul(choice)
            )
        },
        pick_one: "↑ ↓로 하나를 골라 주세요",
        guide: |how| format!("앞으로 제가 내리는 모든 판단은 이 내용을 따라요. {how}"),
        writing: "동의하신 내용을 적고 있어요. 잠시 뒤에 다시 말씀해 주세요.",
        under_question: |meant| {
            format!(
                "쓰신 말은 질문 아래에 두었어요 · Enter를 누르면 “{meant}”로 \
                                 받을게요"
            )
        },
        three_questions: "좋아요. 짧은 질문 세 개만 드리고 시작할게요.",
        agreed_on: "함께 정한 내용",
        agreed: "좋아요. 작업이 이 내용을 지키게 하고, 바꿔야 할 때는 먼저 여쭤볼게요.",
        crew_sent: "크루를 보냈어요. 결과는 여기에 보여 드릴게요.",
        and: |more, last| format!("{more}, {last}"),
        tidied_one: |page| {
            format!(
                "{page}{} 커밋하는 동안 저장소의 무언가가 내용을 바꿨어요. 커밋 \
                             훅이 있으면 이럴 수 있어요. 작업은 그대로 시작하고, 바뀐 내용에는 \
                             서명을 남기지 않아요.",
                josa::eul(page)
            )
        },
        tidied_more: |pages| {
            format!(
                "{pages}{} 커밋하는 동안 저장소의 무언가가 내용을 바꿨어요. 커밋 \
                              훅이 있으면 이럴 수 있어요. 작업은 그대로 시작하고, 바뀐 내용에는 \
                              서명을 남기지 않아요.",
                josa::eul(pages)
            )
        },
        one_of_these: "이 중에 첫 목표가 있나요? 아니면 그냥 이어서 쓰셔도 돼요.",
        is_this_type_on: "이게 첫 목표인가요? 아니면 그냥 이어서 쓰셔도 돼요.",
        start_with: |words| format!("“{words}”{} 시작하기", josa::euro(words)),
        before_it: |before| format!("그전에 쓴 말: {before}"),
        is_this: "이게 첫 목표인가요?",
        answer_or_question: "답변인가요, 아니면 저에게 물어보시는 건가요?",
        card_waits: "첫 목표 카드가 기다리고 있어요. 동의하시기 전에는 아무것도 시작하지 않아요.",
        for_a_line: "카드의 어느 줄에 넣을 말인가요? 줄을 고르면 넣기 전에 다듬을 수 있어요.",
        understood: "이렇게 이해했어요",
        what_about: |question| format!("“{question}” 이 줄을 어떻게 할까요?"),
        skipped: "건너뜀",
        undecided: "아직 정하지 않음",
        e_already_begun: "첫 목표는 이미 이야기하고 있어요",
        e_not_begun: "아직 첫 목표가 없어요",
        e_empty: "몇 단어라도 적어 주세요",
        e_nothing_before: "되돌릴 답변이 없어요",
        e_not_asked: "지금은 그 질문에 답할 차례가 아니에요",
        e_no_card: "카드가 열려 있지 않아요",
        e_nothing_to_hold: "그 줄에는 적용할 내용이 없어요",
        e_stale_card: "보신 뒤에 카드가 바뀌었어요. 다시 확인해 주세요",
        e_out_of_place: "첫 목표가 아직 그 단계가 아니에요",
        e_none: "진행할 첫 목표가 없어요",
        e_ignored: |page| {
            format!(
                "git이 {page}{} 무시하고 있어요. World는 git에 보관해야 해요",
                josa::eul(page)
            )
        },
        is_file: |name| format!("{name}{}는 파일이 이미 있어요", josa::ira(name)),
        has_files: |name| format!("{name}/에는 다른 파일이 들어 있어요"),
        is_ignored: |name| format!("{name}/{} git이 무시해요", josa::eun(name)),
        berth_now: |why, other| {
            format!(
                "지금은 {why}. 저를 다시 열어 주세요. 그러면 함께 정한 내용을 \
                            {other}/에 적을게요."
            )
        },
        berth_neither: |whys| {
            format!(
                "함께 정한 내용을 적을 곳이 없어서 아직 목표를 시작할 수 없어요: \
                                {whys}. 폴더 이름을 바꾸거나, --world에 새 폴더 이름을 주어 \
                                저를 다시 열어 주세요."
            )
        },
        a_file: "같은 이름의 파일이 이미 있어요",
        other_files: "다른 파일이 들어 있어요",
        ignored: "git이 무시하고 있어요",
        whys_same: |first, second, each| format!("{first}/, {second}/ 둘 다 {each}"),
        whys_both: |_first, _second, why, too| format!("{why}, {too}"),
        whys_one: |at, why| format!("{at}/, {why}"),
    },
    rules: Rules {
        full_many: |n| {
            format!(
                "규칙을 더 넣을 수 없어요. 이미 {n}개를 지키고 있어요. 모든 크루가 \
                            시작하기 전에 규칙을 전부 읽거든요. 하나를 빼면 이 규칙을 넣을 수 \
                            있어요."
            )
        },
        full_long: |n, all| {
            format!(
                "규칙이 너무 길어요. 이 규칙만 {n}자인데, 규칙은 모두 합쳐 \
                            {all}자까지 넣을 수 있어요. 모든 크루가 시작하기 전에 규칙을 전부 \
                            읽거든요. 더 짧게 줄이면 넣을 수 있어요."
            )
        },
        full_beside: |n, all| {
            format!(
                "지금 지키는 규칙 {n}개와 함께 넣기에는 자리가 모자라요. 규칙은 \
                              모두 합쳐 {all}자까지 넣을 수 있어요. 모든 크루가 시작하기 전에 \
                              규칙을 전부 읽거든요. 하나를 빼거나 이 규칙을 더 짧게 줄여 \
                              주세요."
            )
        },
        mine_back: "내 규칙으로 되돌리기",
        take_new: "새 문구로 바꾸기",
        leave_page: "페이지 그대로 두기",
        put_back: "되돌리기",
        drop: "규칙 없애기",
        hold_fitting: "들어가는 것만 적용하기",
        hold: "이 규칙 적용하기",
        leave_out: "적용하지 않기",
        in_all: |line| format!("모든 작업에서: {line}"),
        when: |when, line| format!("{when}: {line}"),
        besides: |page| format!("규칙 말고도 {page}에 적힌 내용:"),
        and_more: |page| format!("… 나머지는 {page}에 있어요"),
        and_lines: |n, page| format!("… {n}줄이 {page}에 더 있어요"),
        header: |page, more| format!("{page}의 머리말에는 이런 내용이 더 있어요: {more}."),
        header_unsaid: |page| format!("{page}의 머리말에는 말로 풀 수 없는 내용이 더 있어요."),
        goes_if_held: "이 규칙을 적용하면 그 내용은 페이지에서 빠지고 git에 남아요.",
        goes_unless_left: |leave| {
            format!(
                "“{leave}” 말고 다른 것을 고르시면 그 내용은 페이지에서 \
                                   빠지고 git에 남아요."
            )
        },
        if_yours_back: "내 규칙으로 되돌려도 지금 페이지는 git에 남아요.",
        if_new_words: "새 문구로 바꾸면 그 내용은 규칙 아래에 그대로 남아요. 내 규칙으로 \
                       되돌려도 지금 페이지는 git에 남아요.",
        if_back_or_drop: "되돌리거나 규칙을 없애도 지금 페이지는 git에 남아요.",
        kept_in_git: "페이지를 바꾸면 git에 남아서 되돌릴 수 있어요.",
        commits_branch: |branch| format!("페이지를 바꾸면 지금 있는 브랜치({branch})에 커밋해요."),
        commits_adrift: "특정 커밋을 체크아웃한 상태라, 페이지를 바꾸면 브랜치 없이 커밋해요.",
        commits_here: "페이지를 바꾸면 지금 체크아웃한 곳에 커밋해요.",
        not_picked: |n| format!("이 프로젝트에는 직접 고르지 않은 규칙이 {n}개 있어요"),
        stays_on_page: "이 규칙을 적용해도 그 내용은 모두 페이지에 남아요.",
        somebody_else: "다른 사람이 적었을 수 있어요. 직접 고르시기 전에는 어떤 작업에도 \
                        적용하지 않아요.",
        is_held: "작업에 적용 중인 규칙이에요.",
        page_changed: |rule| {
            format!(
                "누군가 이 페이지를 바꿨어요. 작업에는 직접 고르신 규칙을 \
                               적용하고 있어요: {rule}"
            )
        },
        not_held: "여기서 직접 고르신 규칙이 아니라서 작업에 적용하지 않아요.",
        page_gone: "지키고 있는 규칙의 페이지가 없어졌어요",
        page_was_changed: "누군가 지키고 있는 규칙의 페이지를 바꿨어요",
        still_held: "작업에는 여전히 직접 고르신 규칙을 적용하고 있어요.",
        you_picked: |rule| format!("직접 고르신 규칙: {rule}"),
        page_says: |rule| format!("지금 페이지의 규칙: {rule}"),
        now_in: |page| format!("지금 내용은 {page}에 있어요"),
    },
    act: Act {
        start_it: "시작하기",
        not_yet: "나중에",
        approve: "승인",
        reject: "거절",
        try_again: "다시 시도",
        read_it: "읽어 보기",
        why: "이유 보기",
        talk_over: "이야기하기",
        why_it_asks: "묻는 이유",
        write_answer: "답변 쓰기…",
        in_words: "말로 답하기…",
        something_else: "다른 답 쓰기…",
        change_it: "고치기",
        just_talking: "그냥 한 말이에요",
        answer_with_this: "이대로 답하기",
        reject_saying: "거절하고 이 말 전하기",
        say_why_not: "거절 이유 쓰기…",
        reject_it: "거절하기",
        keep_waiting: "보류하기",
        approve_word: "승인",
        reject_word: "거절",
        continue_it: "이어서 하기",
        stop_it: "멈추기",
        start_again: "다시 시작하기",
        show_changes: "변경 보기",
        yes: |word| format!("네, {word}"),
        start: |title| format!("“{title}” 시작하기"),
        resend: "다시 보내기",
        all_help: "명령, 화면, 키 모두 보기",
        show_parts: "세부 작업 보기",
    },
    ask: Ask {
        enter_picks: |button| format!("Enter를 누르면 “{button}” · Esc로 취소"),
        pick_with_arrows: |first| {
            format!(
                "← →와 Enter로 “{first}”{} 골라 주세요. 글로 쓰신 \
                                   것만으로는 결정되지 않아요",
                josa::eul(first)
            )
        },
        sent_as_talk: "대화로 보냈어요 · 질문은 아직 선택을 기다리고 있어요",
        has_answer: "그 질문은 이미 답변되었어요 · 쓰신 말은 입력창에 되돌려 놓았어요",
        settled: "쓰던 글의 용건이 끝났어요 · 쓰신 말은 입력창에 되돌려 놓았어요",
        waits_for_answer: |title| format!("“{title}” 작업이 답변을 기다려요"),
        yes_or_no: |words| format!("“{words}”, 승인인가요 거절인가요?"),
        answer_this: |words| format!("“{words}”{}고 답할까요?", josa::ira(words)),
        not_sent: |words| format!("“{words}”{} 보내지 않았어요", josa::eun(words)),
        until_you_pick: |question| format!("고르시기 전에는 보내지 않아요. 질문: {question}"),
        answered_already: |question| format!("이미 답변된 질문이에요: {question}"),
        none_of_its: "질문에 있는 선택지가 아니에요. 쓰신 그대로 작업에 전달돼요.",
        shall_start: |role, title, why| format!("“{title}” 작업을 {role} 크루가 시작할까요? {why}"),
        asked_to_check: "작업을 시작하기 전에 항상 여쭤보라고 하셨어요.",
        goal_is_over: |goal| {
            format!(
                "이미 달성했거나 그만둔 목표 “{goal}”{} 위한 작업이라 먼저 \
                               여쭤봐요.",
                josa::eul(goal)
            )
        },
        goal_not_agreed: |goal| {
            format!(
                "목표 “{goal}”{} 동의하신 계획에 없어서 먼저 여쭤봐요.",
                josa::i(goal)
            )
        },
        exam: |score, before| format!("시험 {score}, 기준 {before}"),
        no_exam: "시험 없음",
        on_branch: |branch, commit, line| {
            format!(" {branch} 브랜치({commit})에 있고, 승인하시면 {line}에 합쳐요.")
        },
        passed: |layer, id, title, exam, place, expected| {
            format!(
                "{layer} 변경 {id} “{title}”{} 검사를 통과했어요({exam}).{place} 기대 \
                         효과: {expected} 적용하려면 승인해 주세요.",
                josa::i(title)
            )
        },
        regressed: |layer, id, title| {
            format!(
                "{layer} 변경 {id} “{title}” 뒤로 실제 결과가 나빠졌어요. \
                            되돌리려면 승인해 주세요."
            )
        },
        hull_mode: |mode, why| {
            format!(
                "제 프로그램을 고치는 방식(hull)을 {mode}{} 바꾸고 싶어요. {why} \
                            바꾸려면 승인해 주세요.",
                josa::euro(mode)
            )
        },
        leaked: |item, id, title| {
            format!(
                "격리한 {id} “{title}”에서 시험 문제 {item}의 표식이 나왔어요. 문제가 \
                         새어 나갔을 수 있으니, 새 문제로 바꾸신 뒤 승인해 주세요."
            )
        },
    },
    change: Change {
        pick_first: "먼저 ← →로 골라 주세요",
        one_as: "/proposals는 첫 번째 변경을 열어요. 다른 변경은 proposal/3처럼 적어 주세요",
        none_waits: "결정을 기다리는 변경이 없어요.",
        no_such: |id| format!("{id}{}는 변경은 없어요", josa::ira(id)),
        no_line_yet: |id| {
            format!(
                "{id}{} 결정되었지만 아직 로그에 남지 않았어요",
                josa::eun(id)
            )
        },
        add: |title| format!("“{title}” 추가"),
        retire: |title| format!("“{title}” 폐기"),
        change: |title| format!("“{title}” 변경"),
        being_written: "승인하셨어요. World에 적고 있어요",
        not_in_yet: "승인하셨지만 아직 World에 들어가지 않았어요",
        only_you: "직접 결정하셔야 하는 변경이에요",
        more_wait: |n| format!("기다리는 변경이 {n}건 더 있어요"),
        tag_written: "World에 적는 중 · ",
        tag_only_you: "직접 결정 · ",
        reject_bare: "이유 없이 거절할까요? 되돌릴 수 없어요.",
        reject_because: |why| {
            format!(
                "“{why}”{}는 이유로 거절할까요? 되돌릴 수 없어요.",
                josa::ira(why)
            )
        },
        was_rejected: |title| format!("거절함 · {title}"),
        altered: " · git 훅이나 필터가 내용을 바꿔서 원문과 조금 달라요",
        is_in: |but, title| format!("World에 반영됨{but} · {title}"),
        not_applied: |why, title| format!("반영하지 못함: {why} · {title}"),
        all_read: " ↑ 다 읽었어요 · ",
        more_below: |n| format!(" ↓ {n}줄 더 · "),
        replaced_by: |page| format!("{page}{} 대체돼요", josa::euro(page)),
        stands_on_it: "이 프로젝트의 바탕이 되는 내용이라 직접 바꾸셔야 해요",
        writing: "승인하셨고, 지금 World에 적고 있어요. git 훅 때문에 시간이 걸릴 수 있어요.",
        failed: |why| format!("✗ 승인하셨지만 아직 World에 들어가지 않았어요: {why}"),
        baseless: "바꾸기 전 내용을 저장해 두기 전에 나온 제안이라, 그 뒤에 파일이 바뀌었는지 \
                   알 수 없어요. 거절만 할 수 있으니, 거절한 뒤 다시 제안을 받아 주세요.",
        stale: "제안이 나온 뒤에 파일이 바뀌어서 승인해도 반영되지 않아요. 거절한 뒤 다시 \
                제안을 받아 주세요.",
        by_you: "직접 요청하신 변경이에요",
        by_theseus: "대화 중에 Theseus가 제안했어요",
        by_dream: "자리를 비우신 동안 Theseus가 떠올린 제안이에요",
        by_crew_at: |title| format!("“{title}” 작업을 하는 크루가 제안했어요"),
        by_crew: "크루가 제안했어요",
        unreadable: "변경 내용을 읽을 수 없어요",
        new_file: " · 새 파일",
        same_said: "적는 방식만 다르고 뜻은 같아요. 무엇이 다른지는 “이유 보기”에서 볼 수 \
                    있어요.",
        about_page: "페이지 정보",
        its_header: "페이지 머리말 (말로 풀 수 없는 내용이에요)",
        what_changes: "바뀌는 내용 ",
        as_they_were: |n| format!("⋯ 그대로인 {n}줄"),
        op_add: "추가",
        op_retire: "폐기",
        op_change: "변경",
    },
    keys: Keys {
        other_talk: "다른 대화",
        other_result: "다른 대화의 결과",
        original_talk: "원래 대화 열기",
        report_missing: "남긴 보고가 없어요.",
        report_error: "보고를 읽지 못했어요. 다시 시도해 주세요.",
        read_it: "읽기",
        approve: "승인 · 확정돼요",
        try_again: "다시 시도",
        reject_read: "한 번 더 읽고 거절",
        reject: "거절 · 확정돼요",
        write: "쓰기",
        leave_it: "그만두기",
        its_page: "전체 보기",
        the_list: "목록으로",
        why: "이유",
        choose: "고르기",
        read: "읽기",
        go: "이동",
        back: "뒤로",
        where_to_go: "↑ 열 단계로 이동, ← → 할 수 있는 일로 이동",
        show_it: "보기",
        answer_final: "답하기 · 확정돼요",
        do_it: "실행",
        fold: "접기",
        show_all: "모두 보기",
        open_part: "세부 작업 열기",
        clear: "지우기",
        aside: "나중에",
        run: "실행",
        on_card: "카드에 반영",
        decides_nothing: "보내기 · 결정은 카드에서",
        send: "보내기",
        new_line: "줄바꿈",
        stays_open: "보내기 · 결정은 나중에",
        read_send: "한 번 더 읽고 보내기",
        correct_it: "정정 남기기 · 원래 기록은 그대로 있어요",
        examples: "예시",
        commands: "명령",
        stop: "멈춤",
        pick: "선택",
        answer_flag: "⚑ 답하기",
        scroll: "스크롤",
        unfold: "펼치기",
        open: "열기",
        read_first: "먼저 읽기",
        which_record: "근거 고르기",
        correct: "정정",
        day: "날짜",
        latest: "최신",
        views: "화면",
        quit: "종료",
        what_changed: "변경 내용",
        goes_with: "관련 페이지",
        open_it: "열기",
    },
    page: Page {
        serves: |to| format!("{to}에 기여해요"),
        served_by: |to| format!("{to}의 도움을 받아요"),
        part_of: |to| format!("{to}의 일부예요"),
        has_part: |to| format!("{to}{} 일부로 포함해요", josa::eul(to)),
        is_a: |to| format!("{to}의 한 종류예요"),
        depends_on: |to| format!("{to}에 의존해요"),
        blocks: |to| format!("{to}{} 막고 있어요", josa::eul(to)),
        grounded_in: |to| format!("{to}에 근거해요"),
        grounds: |to| format!("{to}의 근거예요"),
        derived_from: |to| format!("{to}에서 나왔어요"),
        embodies: |to| format!("{to}{} 실천해요", josa::eul(to)),
        extends: |to| format!("{to}{} 확장해요", josa::eul(to)),
        evidences: |to| format!("{to}의 증거예요"),
        contradicts: |to| format!("{to}{} 어긋나요", josa::wa(to)),
        produces: |to| format!("{to}{} 만들어 내요", josa::eul(to)),
        governed_by: |to| format!("{to}{} 따라요", josa::eul(to)),
        is_called: |title| format!("제목은 “{title}”"),
        is_described: |about| format!("설명은 “{about}”"),
        remark: |remark| format!("메모가 있어요: “{remark}”"),
        also_says: |name, value| format!("{name} 항목: {value}"),
        is_an: |ty| format!("{ty} 페이지예요"),
        is_a_type: |ty| format!("{ty} 페이지예요"),
        holds_once_agreed: "동의하시면 앞으로 계속 적용돼요",
        draft: "초안이에요",
        settled: "확정된 내용이에요",
        no_longer: "이제 유효하지 않아요",
        takes_its_place: |to| format!("{to}{} 대신해요", josa::i(to)),
        vouched: |by, at| format!("{by}{} {at}에 확인했다고 적혀 있어요", josa::i(by)),
        wrote: |by, at| format!("{by}{} {at}에 썼다고 적혀 있어요", josa::i(by)),
        goes_with: "관계",
        goes_as: |to, rel| format!("{to}{} “{rel}” 관계예요", josa::wa(to)),
        vision: "다른 모든 것은 이것을 위해 있어요",
        epoch: "길게 보고 가는 목표예요",
        voyage: "가까운 시일의 목표예요",
        project_for: |words| format!("이 프로젝트의 목적: “{words}”"),
        due: |day| format!("기한은 {day}"),
        measured_by: "측정 기준",
        measured: |name, now, aim, unit| {
            format!(
                "{name}{} 측정해요: 지금 {now}, 목표 {aim}{unit}",
                josa::euro(name)
            )
        },
        holds_to: |words| format!("지킬 규칙: “{words}”"),
        taken_as: |words| format!("Theseus의 해석: {words}"),
        all_work: "모든 작업에 적용돼요",
        holds_when: |when| format!("적용되는 때: {when}"),
        role_model: |model| format!("이 역할의 크루가 쓰는 모델: {model}"),
        role_fallback: |models| format!("그 모델이 안 되면: {models}"),
        role_all: "이 역할의 크루는 크루가 할 수 있는 일을 모두 할 수 있어요",
        role_grant: |what| format!("이 역할의 크루가 쓸 수 있는 것: {what}"),
        role_turns: |n| format!("이 역할의 크루는 모델에게 {n}번까지 물어볼 수 있어요"),
        role_words: |words| format!("이런 말이 있으면 이 역할이 맡아요: {words}"),
        role: |name| format!("역할 {name}"),
        outside: |to| format!("“{to}” (World 밖)"),
        no_page: |id| format!("“{id}” (없는 페이지)"),
        person: |who| format!("{who}(사람)"),
        days: "며칠 안에 · ",
        long_term: "장기 · ",
        confirmed: |by, day| format!("{day}에 {by}{} 확인함", josa::i(by)),
        unconfirmed: "아직 아무도 확인하지 않음",
    },
    record: Record {
        answered: |question, answer| format!("“{question}”에 이렇게 답하셨어요: {answer}"),
        agreed_add: |page, rest| format!("{page} 추가에 동의하셨어요{rest}"),
        agreed_retire: |page, rest| format!("{page} 폐기에 동의하셨어요{rest}"),
        agreed_change: |page, rest| format!("{page} 변경에 동의하셨어요{rest}"),
        retried_add: |page, rest| format!("{page} 추가를 다시 시도하셨어요{rest}"),
        retried_retire: |page, rest| format!("{page} 폐기를 다시 시도하셨어요{rest}"),
        retried_change: |page, rest| format!("{page} 변경을 다시 시도하셨어요{rest}"),
        refused_add: |page, rest| format!("{page} 추가를 거절하셨어요{rest}"),
        refused_retire: |page, rest| format!("{page} 폐기를 거절하셨어요{rest}"),
        refused_change: |page, rest| format!("{page} 변경을 거절하셨어요{rest}"),
        failed_add: |page, why| format!("{page}{} 추가하지 못했어요{why}", josa::eul(page)),
        failed_retire: |page, why| format!("{page}{} 폐기하지 못했어요{why}", josa::eul(page)),
        failed_change: |page, why| format!("{page}{} 변경하지 못했어요{why}", josa::eul(page)),
        came_add: |page, rest| format!("{page} 추가: {rest}"),
        came_retire: |page, rest| format!("{page} 폐기: {rest}"),
        came_change: |page, rest| format!("{page} 변경: {rest}"),
        goal_set: |goal| format!("정하신 목표 {goal}"),
        goal_reached: |goal| format!("이뤘다고 하신 목표 {goal}"),
        goal_dropped: |goal| format!("그만두신 목표 {goal}"),
        goal_reopened: |goal| format!("다시 시작하신 목표 {goal}"),
        you_set: |goal| format!("목표를 정하셨어요: {goal}"),
        you_reached: |goal| format!("목표를 이뤘다고 하셨어요: {goal}"),
        you_dropped: |goal| format!("목표를 그만두셨어요: {goal}"),
        you_reopened: |goal| format!("목표를 다시 시작하셨어요: {goal}"),
        put_back: |page| format!("{page} 페이지를 되돌리셨어요"),
        it_is_in: "World에 반영됐어요",
        is_in: "World에 반영됐어요",
        not_applied: "반영하지 못했어요",
        not_in_yet: "아직 World에 들어가지 않았어요",
        altered: "승인하신 내용과 완전히 같지는 않아요. git 훅이나 필터가 도중에 바꿨으니 지금 \
                  페이지를 읽어 보세요",
    },
    picture: Picture {
        again_one: |tag, n| {
            format!(
                "앞서 보내신 {tag}{} 다시 함께 보내요. 이미지는 그다음 메시지 \
                            {n}개까지 함께 가요",
                josa::eul(tag)
            )
        },
        again_many: |all, n| {
            format!(
                "앞서 보내신 이미지 {all}개를 다시 함께 보내요. 이미지는 그다음 \
                             메시지 {n}개까지 함께 가요"
            )
        },
        gone_one: |tag, why| {
            format!(
                "앞서 보내신 {tag}{} 이제 함께 보내지 않아요: {why}",
                josa::eun(tag)
            )
        },
        gone_many: |all, why| {
            format!("앞서 보내신 이미지 {all}개는 이제 함께 보내지 않아요: {why}")
        },
        without: |tag, why| format!("{tag} 없이: {why}"),
        with: |tags| format!("{tags} 포함"),
        with_if: |tags| format!("{tags} 포함 (모델이 이미지를 읽을 수 있을 때)"),
        old: "최근 이미지만 다시 보내요",
        spent: |n| format!("이미지는 그다음 메시지 {n}개까지만 함께 가요"),
        past: "대화의 그 부분은 이제 보내지 않아요",
        unasked: "스스로 시작한 작업이고, 이 이미지를 받은 적 없는 제공자를 써요",
        blind: |name| format!("{name}{} 이미지를 읽지 못해요", josa::eun(name)),
    },
    why: Why {
        standing: |mode, at, how, id| {
            format!("{at}에 {mode}{} 바꾸셨어요: {how} ({id})", josa::euro(mode))
        },
        started_part: |work, at| format!("{at}에 {work}의 이 세부 작업을 시작하셨어요"),
        started_plan: |work, at| format!("{at}에 {work}{} 그 계획을 시작하셨어요", josa::wa(work)),
        gone_since: "그 뒤로 없어졌어요",
        dropped_since: "그 뒤로 그만두셨어요",
        called_now: |title| format!("지금 이름은 “{title}”{}", josa::ieyo(title)),
        unreadable: |cite| format!("{cite} — 기록을 읽을 수 없어요"),
        records_behind: "근거가 된 기록",
        you_said: "하신 말",
        reached: "달성",
        dropped: "그만둠",
        open: "아직 정하지 않음",
        not_here: |id| format!("{id} — 여기에는 기록이 없어요"),
        no_record: |id| format!("{id} — 여기에 보관하는 기록이 아니에요"),
        answered: |at| format!("{at}에 답변하셨어요"),
        needs_you: "확인 필요",
        question: "질문",
        answer: "답변",
        asked_by: |exec, seq| format!("{exec}#{seq}에서 질문"),
        proposed_by: |exec, seq| format!("{exec}#{seq}에서 제안"),
        said_at: |id, at| format!("{id} · {at}에 하신 말"),
        words: "내용",
        in_briefing: "브리핑에서",
        before_step: |step| format!("{step}단계 전에"),
        heard_by: |run, task, how, at| format!("{task}의 {run}{} {how}, {at}", josa::i(run)),
        heard: "들음",
        it_said: "크루의 말",
        then_ran: |exec| format!("그다음 {exec} 실행"),
        theseus_as: |message| format!("Theseus, {message}{}", josa::euro(message)),
        went_to: "전달",
        said_to: |task| format!("{task}에 하신 말"),
        above: |id| format!("{id} (위에 있음)"),
        night_watch: "밤 기록",
        day_watch: "낮 기록",
        text: "내용",
        corrects: "정정",
        cites: |cite| format!("{cite} 인용"),
        rejected: "거절함",
        in_world: "World에 반영됨",
        then_refused: "승인했지만 거부됨",
        not_in_yet: "승인했지만 아직 World에 없음",
        because: "이유",
        you: "직접",
        decided_by: |verdict, by, at, why| format!("{verdict} · {by} {at}{why}"),
        decided: "결정",
        commit: "커밋",
        stopped: "중단",
        header: "머리말",
        before: "이전",
        held: "답변하실 때까지 보류했고, 아직 실행하지 않았어요",
        never_answered: "답변이 없었고, 작업이 중단됐어요",
        runs_later: "답변하셨어요. 단계를 이어서 할 때 실행돼요",
        not_in_journal: "아직 저널에 없어요",
        of_dream: " · ☾ 돌아보기",
        of_gate: " · 관문",
        since: |at| format!("{at}부터"),
        exec: "실행",
        outcome: "결과",
        planks: "구성",
        more: |n| format!(" · 외 {n}개"),
        journal: "저널",
        no_calls: "아직 호출이 없어요",
        calls: |n, those| format!("호출 {n}번 · {those}"),
        card: "카드",
        ended_as: |how| format!("종료 ({how})"),
        ended: "종료",
        running: "실행 중",
        answers: "답변 대상",
        world: "World",
        other_world: |world, shown| {
            format!(
                "이 실행은 {world}{} 읽었고, 여기서는 {shown} 기준으로 보여 드려요",
                josa::eul(world)
            )
        },
        no_run: |id| {
            format!(
                "{id}{} 실행 밖에서 돌았어요. 기여하는 작업이 없어서 여기서 끊겨요",
                josa::eun(id)
            )
        },
        task: |title, how, id| format!("작업 {title} · {how} · {id}"),
        role: "역할",
        held_to: "지킨 규칙",
        as_of: |commit| format!("커밋 {commit} 기준"),
        order: "지시",
        started: "시작",
        since_then: "그 뒤",
        serves: |goal| format!("{goal}{} 위한 작업", josa::eul(goal)),
        names_today: "지금 쓰는 이름이에요. 그 커밋은 git에 남아 있지 않아요",
        names: "이름",
        asked: "요청",
        offered: "제안",
        added: "추가",
        planned: "계획",
        not_yet: "나중에",
        standing_order: "미리 하신 지시",
        talk_by: |message, at, by| format!("talk/{message} · {at} · {by}"),
        by_you: |at| format!("{at} · 직접"),
        tries: "재시도",
        again: |of| format!("{of}{} 다시", josa::eul(of)),
        part_of: "상위 작업",
        spend: "사용량",
        no_goal_yet: "아직 목표가 없어요",
        no_concept: |id| {
            format!(
                "{id}{} 이 World에 없는 페이지라 처음부터 끊겨요",
                josa::eun(id)
            )
        },
        breaks: |top, visions| {
            format!("여기서 끊겨요. {top} 위로는 Vision({visions})에 이어지는 것이 없어요")
        },
        no_vision: |top| format!("아직 Vision이 없어서 {top}에서 끝나요"),
        tokens_out: |budget, spent, limit, turns| {
            format!(
                "{budget} 토큰 예산을 다 썼어요: {turns}턴 동안 {limit}토큰 중 \
                             {spent}토큰"
            )
        },
        cost_out: |budget, spent, limit, turns| {
            format!("{budget} 비용 예산을 다 썼어요: {turns}턴 동안 {limit} 중 {spent}")
        },
        spend_out: |turns, spend| format!("{turns}턴 만에 예산을 다 썼어요: {spend}"),
        tokens_of: |spent, limit, percent| format!("{limit}토큰 중 {spent}토큰 ({percent}%)"),
        tokens: |n| format!("{n}토큰"),
        no_price: "가격 정보 없음",
        unpriced: |cost, n| format!("{cost} + 가격 모름 {n}번"),
        requests: |n| format!("요청 {n}번"),
        report: |status, summary| format!("보고 {status} — {summary}"),
        returned: |value| format!("반환값 {value}"),
        approved: "승인함",
        usage: "/why 뒤에 task/3 같은 기록 이름이나 페이지 이름을 적어 주세요. 기록은 exec/N, \
                petition/N, proposal/N, log/N, task/N, 이름@vN처럼 적어요",
        end_stop: "답변을 마침",
        end_concluded: "보고를 마침",
        end_budget: "예산을 다 씀",
        end_aborted: "중단됨",
        end_error: "오류",
        sent_at: |id, at| format!("{id} · {at}에 대화에서 전하신 말"),
        picked_on: |card, exec| {
            format!(
                "{card}에서 고르셨고, 이 카드는 {exec}{} 제안했어요",
                josa::i(exec)
            )
        },
        pasted_words: |words, message| format!("“{words}” (붙여 넣음) · {message}"),
        shield: "보호막",
    },
    ended: Ended {
        no_reason: "이유는 남기지 않았어요",
        last_words: |last| format!("보고 없이 끝났어요. 마지막 말: “{last}”"),
        last_step: |error| format!("보고 없이 끝났어요. 마지막 단계가 실패했어요: {error}"),
        without_a_word: "아무 말도, 보고도 없이 끝났어요",
        budget_out: "예산을 다 썼어요",
        stays_and_goes_on: |task| {
            format!(
                "지금까지 한 일은 남아 있어요. /again {task}{} 입력하거나 \
                                    제게 말씀하시면 거기서 이어서 해요.",
                josa::eul(task)
            )
        },
        stays: "지금까지 한 일은 남아 있어요.",
    },
    card: Card {
        nobody_knows: "결과가 기록되지 않았어요",
        refused: |why| format!("처리하지 못했어요: {why}"),
        was_done: "처리했어요",
        to_look_at: "보기만 하는 카드",
        you_chose: |button, line, came| {
            format!(
                "“{button}”{} 고르셨어요 ({line}) · {came}",
                josa::eul(button)
            )
        },
        you_said_not_now: "나중에 하기로 하셨어요",
        undecided: "아직 정하지 않음",
        open_it: "열기",
        not_now: "나중에",
        pick_one: "하나를 골라 주세요",
        passed: "그 뒤에 다른 제안을 드렸어요",
        declined: "나중에 하기로 하셨어요 · 다시 하고 싶으면 말해 주세요",
        done: "완료",
        under_way: "진행 중",
        cut_off: "고르셨지만 결과를 알려 드리기 전에 제가 멈췄어요. 다시 고르기 전에 먼저 \
                  상태를 확인해 주세요",
        elsewhere: "다른 Theseus 창에서 답변하고 있어요",
        plans: "계획을 세우고, 계획한 작업까지 이어서 시작해요",
        said_pasted: |words| format!("“{words}” (붙여 넣음)"),
        said: "하신 말",
        added: "Theseus가 크루에게 주는 추가 지시",
        you_stopped: "직접 멈추셨어요. 그때까지 한 일은 남아 있어요",
        replaced_below: "아래의 새 카드로 바뀌었어요",
        replaced_later: |title| format!("나중 대화의 “{title}”{} 바뀌었어요", josa::euro(title)),
        serves: |goal| format!("목표: {goal}"),
        put_off: " · 나중에 하기로 하셨어요",
        by_yolo: " · yolo에서 바로 시작했어요",
        comes: |after| format!("순서: {after}"),
        waits_answer: "답변을 기다리고 있어요",
        at_work: |oars| format!("{oars} 작업 중"),
        who_does: |who| format!("{who}에서 하고 있어요"),
        report_below: |status| format!("{status} · 보고는 아래에 있어요"),
        other_goal: |goal| format!(" · 다른 목표: {goal}"),
        starts_again: |how| format!(" · {how}, 다시 시작해요"),
        after: |title, how| format!(" · “{title}” 다음 ({how})"),
        one_part: |title| {
            format!("“{title}” 작업을 나눴어요. 시작을 기다리는 세부 작업이 1개 있어요")
        },
        more_parts: |title, n| {
            format!(
                "“{title}” 작업을 나눴어요. 시작을 기다리는 세부 작업이 {n}개 \
                             있어요"
            )
        },
        start_line: |id| format!("/start {id}{} 시작", josa::euro(id)),
        you_chose_it: |button, came| format!("“{button}”{} 고르셨어요 · {came}", josa::eul(button)),
    },
    budget: Budget {
        daily_tokens: |spent, limit| {
            format!("하루 토큰 예산을 다 썼어요: {limit}토큰 중 {spent}토큰 사용")
        },
        task_tokens: |spent, limit| {
            format!("작업당 토큰 예산을 다 썼어요: {limit}토큰 중 {spent}토큰 사용")
        },
        run_tokens: |spent, limit| {
            format!("실행당 토큰 예산을 다 썼어요: {limit}토큰 중 {spent}토큰 사용")
        },
        daily_cost: |spent, limit| {
            format!("하루 비용 예산을 다 썼어요: ${limit:.4} 중 ${spent:.4} 사용")
        },
        task_cost: |spent, limit| {
            format!("작업당 비용 예산을 다 썼어요: ${limit:.4} 중 ${spent:.4} 사용")
        },
        run_cost: |spent, limit| {
            format!("실행당 비용 예산을 다 썼어요: ${limit:.4} 중 ${spent:.4} 사용")
        },
        daily: "하루",
        task: "작업당",
        run: "실행당",
        no_day_limit: "이제 하루 비용 한도가 없어요.",
        day_limit: |most, spent| {
            format!("이제 하루 비용 한도는 ${most:.2}예요. 오늘 쓴 금액: {spent}.")
        },
        spent_today: |spent| format!("오늘 쓴 양: {spent}"),
        left_none: "오늘 남은 양: 한도 없음",
        left: |left| format!("오늘 남은 양: {left}"),
        who_spent: "역할별 사용량",
        of_dreams: |used| format!("\x20 그중 돌아보기: {used}"),
        limits: "한도",
        a_day: |most| format!("\x20 하루: {most}"),
        a_task: |most| format!("\x20 작업 하나: {most}"),
        a_run: |most| format!("\x20 실행 한 번: {most}"),
        day_begins: |at| format!("하루는 {at}부터 새로 계산해요."),
        picked: "하루 한도는 여기서 정하셨어요. 바꾸고 싶으시면 말씀해 주세요.",
        other_limits: |file| {
            format!("작업이나 실행의 한도는 아래 파일의 [budget]에 적으면 돼요\n{file}")
        },
        to_limit: |file| format!("한도를 정하려면 아래 파일의 [budget]에 적어 주세요\n{file}"),
        limits_in: |files| format!("한도는 아래 파일의 [budget]에 있어요\n{files}"),
        over: |first, rest| format!("{first}, 없으면 {rest}"),
        nothing: "없음",
        tokens_cost: |tokens, cost| format!("{tokens}토큰, ${cost:.2}"),
        tokens_at_least: |tokens, cost| format!("{tokens}토큰, ${cost:.2} 이상"),
        tokens_unpriced: |tokens| format!("{tokens}토큰, 가격 모름"),
        tokens: |n| format!("{n}토큰"),
        tokens_or: |n, cost| format!("{n}토큰 또는 ${cost:.2}"),
        tokens_and: |n, cost| format!("{n}토큰 · ${cost:.4}"),
        mend: |why| format!("설정을 읽을 수 없어요: {why}\n그 파일을 고친 뒤 다시 시도해 주세요."),
        turns_set: |turns, by| {
            format!(
                "{by}에서 정한 한도 {turns}턴을 모두 썼어요. 더 쓰게 하려면 그 값을 \
                            올리거나 지워 주세요"
            )
        },
        turns_old: |turns| {
            format!(
                "예전에 Theseus에 있던 한도 때문에 {turns}턴 뒤에 멈췄어요. 지금은 \
                            그 한도가 없어요"
            )
        },
        turns: |n| format!("{n}턴"),
        either: |cap, turns| format!("{cap} 또는 {turns}"),
        within: |spent, cap| format!("{cap}토큰 중 {spent}토큰"),
        they_may_use: |used, most| format!("쓸 수 있는 {most} 중 {used}"),
        none: "한도 없음",
    },
    model: Model {
        refused: "모델이 요청을 거절했어요",
        aborted: "취소됨",
        auth: |said| format!("인증하지 못했어요: {said}"),
        rate_limited: |said| format!("요청이 너무 많아 제한되었어요: {said}"),
        http: |status, said| format!("HTTP {status}: {said}"),
        provider: |said| format!("제공자 오류: {said}"),
        protocol: |said| format!("응답을 읽을 수 없어요: {said}"),
        transport: |said| format!("연결 오류: {said}"),
        config: |said| format!("설정 오류: {said}"),
    },
    can: Can {
        goal_first_button: "이걸로 시작하기",
        goal_first_says: |goal| format!("첫 목표: {goal}"),
        goal_first_note: "먼저 짧은 질문 세 개를 드려요. 제가 이해한 내용에 동의하시기 전에는 \
                          프로젝트에 아무것도 쓰지 않고, 작업도 시작하지 않아요.",
        goal_button: "목표 세우기",
        goal_says: |goal| format!("프로젝트의 목표로 세워요: {goal}"),
        goal_note: "이제부터 작업이 이 목표를 위해 움직일 수 있어요. 프로젝트에 기록하고 \
                    저장해요.",
        goal_soon_says: |goal| format!("앞으로 며칠의 목표로 세워요: {goal}"),
        goal_soon_note: "프로젝트에 기록하고 저장해요. 크루를 보낼 때 이 목표를 위한 작업은 \
                         다시 여쭤보지 않고 시작해요. ask 모드일 때만 여쭤봐요.",
        goal_done_button: "목표 달성",
        goal_done_says: |goal| format!("목표 {goal}{} 달성한 것으로 표시해요", josa::eul(goal)),
        goal_done_note: "진행 중인 작업은 계속하고, 이 목표를 위한 새 작업은 만들지 않아요. \
                         기록은 남아 있어서 다시 시작할 수 있어요.",
        goal_drop_button: "목표 그만두기",
        goal_drop_says: |goal| format!("목표 {goal}{} 그만둬요", josa::eul(goal)),
        goal_drop_note: "진행 중인 작업은 계속하고, 이 목표를 위한 새 작업은 만들지 않아요. \
                         기록은 남아 있어서 다시 시작할 수 있어요.",
        goal_reopen_button: "다시 시작하기",
        goal_reopen_says: |goal| format!("목표 {goal}{} 다시 시작해요", josa::eul(goal)),
        goal_reopen_note: "작업이 다시 이 목표를 위해 움직일 수 있어요.",
        keep_button: "항상 지키기",
        keep_says: |rule| format!("항상 지키기 · {rule}"),
        keep_note: "지금 시작하는 작업은 없어요. 고르신 뒤에 시작하는 작업부터 이 규칙을 지켜요.",
        forget_button: "규칙 없애기",
        forget_says: |rule| format!("작업에 더는 적용하지 않아요: {rule}"),
        forget_note: "진행 중인 작업은 계속 이 규칙을 따라요.",
        open_it: "열기",
        open_proposal_says: |change| format!("{change}의 변경 내용을 읽고 결정해요"),
        open_them: "열기",
        open_proposals_says: "승인이나 거절을 기다리는 변경을 보여 드려요",
        answer_button: "이대로 답하기",
        answer_says: |answer| format!("{answer}"),
        answer_note: "질문한 작업이 이 답변으로 계속돼요. 답변은 나중에 바꿀 수 없어요.",
        dispatch_button: "크루 보내기",
        dispatch_says: "준비된 작업에 크루를 보내요",
        dispatch_note: "대화에서 제안한 작업은 여전히 직접 고르셔야 시작해요.",
        start_button: "시작하기",
        start_says: |work| format!("{work}{} 시작해요", josa::eul(work)),
        start_note: "크루가 바로 맡아서 하고, 결과를 여기에 알려 드려요.",
        start_parts_button: "시작하기",
        start_parts_says: |parts| format!("{parts}"),
        start_parts_note: "크루들이 바로 맡아요. 한꺼번에 일할 수 있는 만큼 동시에 진행해요.",
        task_button: "지금 시작하기",
        task_says: |work| format!("{work} 작업에 바로 크루를 보내요"),
        tell_button: "전하기",
        tell_says: |told| format!("{told}"),
        tell_note: "크루는 지금 하던 단계를 마치고 이 말을 들어요. 답변은 그 작업의 페이지에 \
                    남겨요.",
        stop_button: "멈추기",
        stop_says: |work| format!("{work}{} 멈춰요", josa::eul(work)),
        stop_note: "지금까지 한 일은 남아요. 이어서 할 수는 없고, 처음부터 다시 시작할 수만 \
                    있어요.",
        stop_all_button: "모두 멈추기",
        stop_all_says: "답변을 기다리는 작업까지 모두 멈춰요",
        stop_all_note: "다시 말씀하시기 전에는 아무것도 진행하지 않아요. 지금까지 한 일은 \
                        남아요. 이미 시작한 작업은 이어서 할 수 없고 다시 시작할 수만 있어요. \
                        나머지는 직접 시작하실 때까지 기다려요. yolo 모드였다면 그것도 끝나요.",
        resume_button: "이어서 하기",
        resume_says: "중간에 끊긴 작업을 이어서 해요",
        resume_note: "멈췄던 곳부터 계속해요.",
        again_button: "다시 시도",
        again_says: |work| format!("{work}{} 한 번 더 해 봐요", josa::eul(work)),
        again_note: "처음부터 다시 시작해요. 한도 때문에 멈춘 작업은 멈춘 곳부터 이어 가요. \
                     전에 한 일은 남아요.",
        show_it: "보기",
        show_budget_says: "오늘 쓴 금액과 한도를 보여 드려요",
        budget_day_button: "한도 정하기",
        budget_day_says: |most| format!("하루에 최대 {most}까지만 써요"),
        budget_day_note: |midnight| {
            format!(
                "한도에 닿으면 새 하루가 시작되는 {midnight}까지, 또는 /budget \
                                  day로 한도를 올리실 때까지 모든 작업과 제 답변이 멈춰요. \
                                  가격을 모르는 모델은 계산에 들어가지 않아요."
            )
        },
        budget_none_button: "한도 없애기",
        budget_none_says: "하루 비용을 제한하지 않고 작업에 필요한 만큼 써요",
        open_models_says: "모델이나 계정을 연결하거나 다른 모델을 골라요",
        show_crew_says: "누가 작업을 하고 각자 무엇을 할 수 있는지 보여 드려요",
        autonomy_ask_button: "ask로 바꾸기",
        autonomy_ask_says: "세부 작업까지 모든 작업을 직접 시작하실 때까지 기다려요",
        autonomy_ask_note: "진행 중인 작업은 계속해요.",
        autonomy_pilot_button: "pilot으로 바꾸기",
        autonomy_pilot_says: "제가 제안한 작업은 직접 시작하실 때까지 기다리고, 같은 목표의 \
                              세부 작업은 알아서 이어 가요",
        autonomy_pilot_note: "다른 목표를 위한 세부 작업은 직접 시작하실 때까지 기다려요.",
        autonomy_auto_button: "auto로 바꾸기",
        autonomy_auto_says: "pilot처럼 하되, /dispatch를 입력하시면 준비된 작업을 묻지 않고 \
                             모두 시작해요",
        autonomy_auto_note: "제가 제안한 작업은 여전히 직접 시작하셔야 해요. 사용 한도도 \
                             그대로예요.",
        autonomy_yolo_button: "yolo로 바꾸기",
        autonomy_yolo_says: "대화에서 제안한 것까지 모든 작업을 묻지 않고 시작해요",
        yolo_asks: "그래도 작업 중에 질문이 생겼을 때와, 프로젝트에 대해 아는 내용이나 목적, 제 \
                    핵심 규칙, 비용 한도를 바꾸기 전에는 여쭤봐요. 끝내려면 Shift+Tab을 \
                    누르거나 /autonomy pilot을 입력하세요.",
        autonomy_show_says: "제가 어디까지 알아서 할 수 있는지 보여 드려요",
        improve_auto_button: "알아서 적용",
        improve_auto_says: "테스트를 통과하면 제 프로그램을 스스로 고쳐요",
        improve_auto_note: "모든 변경은 기록에 남고 되돌릴 수 있어요.",
        improve_ask_button: "먼저 묻기",
        improve_ask_says: "승인하신 경우에만 제 프로그램을 고쳐요",
        improve_ask_note: "지금까지 바꾼 것은 그대로예요.",
        improve_show_says: "제 프로그램을 어떻게 고칠 수 있는지 보여 드려요",
        dream_now_button: "지금 돌아보기",
        dream_now_says: "끝난 작업을 지금 돌아보고 더 잘할 수 있는 점을 적어 둬요",
        dream_now_note: "정해진 한도 안에서 모델을 쓰고, 메시지를 보내시면 바로 비켜 드려요.",
        dream_off_button: "돌아보기 끄기",
        dream_off_says: "자리를 비우신 동안 끝난 작업을 돌아보는 일을 그만해요",
        dream_off_note: "지금까지 배운 것은 남아요.",
        dream_on_button: "돌아보기 켜기",
        dream_on_says: "자리를 비우신 동안 끝난 작업을 돌아보고 배워요",
        dream_on_note: "정해진 한도 안에서 모델을 써요.",
        log_seal_button: "하루 마감하기",
        log_seal_says: "로그북의 가장 최근 날을 마감하고 프로젝트 페이지로 저장해요",
        log_seal_note: "하루는 한 번만 마감할 수 있고 되돌릴 수 없어요.",
        new_button: "새로 시작하기",
        new_says: "새 대화를 시작해요",
        new_note: "지금 대화는 기록에 남지만, 저는 그 내용 없이 시작해요.",
        back_button: "돌아가기",
        back_says: |talk| format!("{talk}{} 시작한 대화로 돌아가요", josa::euro(talk)),
        back_note: "지금 대화도 남아 있어요.",
        open_knowledge_says: "프로젝트에 대해 제가 알고 믿는 것을 보여 드려요",
        open_goals_says: "목표와 각 목표를 위한 작업을 보여 드려요",
        open_work_says: "확인하실 일과 크루가 하고 있는 일을 보여 드려요",
        open_history_says: "무슨 일이 언제 있었는지 보여 드려요",
        read_says: |page| format!("{page} 전체 내용을 보여 드려요"),
        history_says: |page| format!("{page}{} 어떻게, 왜 바뀌었는지 보여 드려요", josa::i(page)),
        fonts_install_button: "글꼴 설치하기",
        fonts_install_says: "한글과 모든 기호가 보이도록 없는 글꼴을 설치해요",
        fonts_install_note: "최대 5MB이고, 내 글꼴 폴더에 설치해요. 터미널 설정은 그대로예요.",
        fonts_show_says: "글꼴이 없는 글자와, 글자 대신 네모가 보일 때의 해결 방법을 보여 드려요",
        fonts_korean_button: "바뀔 내용 보기",
        fonts_korean_says: "터미널에서 한글 사이가 너무 벌어져 보일 때 좁히는 방법을 보여 드려요",
        fonts_korean_note: "설정에서 바뀔 내용을 그대로 보여 드리고, 고르셨을 때만 바꿔요.",
        fonts_undo_button: "되돌리기",
        fonts_undo_says: "한글 표시를 위해 Theseus가 바꾼 것을 되돌려요",
        fonts_undo_note: "그때 만든 글꼴도 지워요. 직접 바꾸신 것은 그대로예요.",
        changes_button: "변경 보기",
        changes_says: |work| format!("{work}에서 바뀐 파일을 한 줄씩 보여 드려요"),
        why_says: |what| format!("{what}의 이유를 보여 드려요"),
        why_note: "나뉜 작업이면 세부 작업과 각각 무엇을 기다리는지도 보여 드려요.",
        crew_of: |title| format!("“{title}” 작업의 크루에게 전해요"),
        parts_of: |title, parts| format!("“{title}”의 세부 작업을 시작해요: {parts}"),
        once_more: "한 번 더",
        for_goal: |goal| format!("다른 목표를 위한 작업: {goal}"),
        answer_to: |answer, question| format!("“{question}”에 이렇게 답해요: “{answer}”"),
        none_of_its_choices: "질문에 있던 선택지가 아니에요. 작업에는 이 말을 그대로 전해요. \
                              답변은 나중에 바꿀 수 없어요.",
        you_pasted: |words| format!("붙여 넣으신 말이에요: “{words}”"),
        pasted_this: "붙여 넣으신 말이에요.",
        by: |day| format!("기한 {day}"),
        done_when: |words| format!("완료 기준 “{words}”"),
        in_all_work: |words| format!("모든 작업: “{words}”"),
        when: |when, words| format!("{when}: “{words}”"),
        i_take_it: |means| format!("저는 이렇게 이해했어요: {means}"),
        takes_place: |old| format!("이 규칙을 대신해요: {old}"),
        also_pasted: "이 말의 일부는 이 대화에 붙여 넣으신 글에도 있어요.",
        also_in_file: "이 말의 일부는 제가 이 대화에서 읽은 파일에도 있어요.",
        also_in_page: "이 말의 일부는 제가 이 대화에서 읽은 프로젝트 페이지에도 있어요.",
        kept_in_git: |world| {
            format!("고르시면 {world}/always/에 쓰고 git에 남겨서 되돌릴 수 있어요.")
        },
        committed_to: |world, branch| {
            format!("고르시면 {world}/always/에 쓰고 지금 브랜치 {branch}에 커밋해요.")
        },
        committed_loose: |world| {
            format!(
                "고르시면 {world}/always/에 쓰고 커밋해요. 지금은 브랜치가 \
                                  아니라 커밋 하나를 체크아웃한 상태라 브랜치에는 남지 않아요."
            )
        },
        language_ko_button: "한국어로 바꾸기",
        language_ko_says: "버튼과 안내를 한국어로 보여 드려요",
        language_note: "다시 바꾸실 때까지 그대로예요. 대화는 어떤 언어로 하셔도 돼요.",
        language_en_button: "영어로 바꾸기",
        language_en_says: "버튼과 안내를 영어로 보여 드려요",
        language_auto_button: "쓰는 언어 따르기",
        language_auto_says: "버튼과 안내를 쓰시는 언어에 맞춰 보여 드려요",
        language_auto_note: "다른 언어로 한 줄만 쓰셨을 때는 바뀌지 않아요.",
        language_show_says: "버튼과 안내가 어떤 언어인지, 왜 그런지 보여 드려요",
        talk_says: |work| format!("{work}{} 시작된 대화를 보여 드려요", josa::i(work)),
        shield_on_button: "보호막 켜기",
        shield_on_says: "크루가 실행하는 명령이 제 기록, 설정, 프로그램을 바꾸거나 로그인 \
                         정보를 읽지 못하게 막아요",
        shield_on_note: "끄실 때까지 모든 프로젝트에 적용돼요. 이미 실행 중인 명령은 하던 대로 \
                         계속돼요. 켜면 크루가 sudo와 데스크톱 세션은 쓸 수 없고, 파일, 빌드, \
                         네트워크는 전과 같아요.",
        shield_off_button: "보호막 끄기",
        shield_off_says: "크루가 실행하는 명령이 제 기록과 설정까지, 사용자 권한으로 무엇이든 \
                          바꿀 수 있게 해요",
        shield_off_note: "모든 프로젝트에 적용돼요. 지금 실행 중인 명령은 끝날 때까지 보호막 \
                          안에서 돌아요.",
        shield_show_says: "크루가 제 파일을 건드리지 못하게 막고 있는지, 무엇이 열려 있는지 \
                           보여 드려요",
        panel_hide_button: "패널 숨기기",
        panel_hide_says: "대화 옆에서 진행 중인 일을 보여 주는 패널을 숨겨요",
        panel_hide_note: "대신 입력창 위에 한 줄로 줄여 보여 드려요. Theseus를 닫으실 때까지 \
                          이대로예요.",
        panel_show_button: "패널 보기",
        panel_show_says: "창이 충분히 넓으면 진행 중인 일을 다시 대화 옆에 보여 드려요",
        panel_show_note: "Theseus를 닫으실 때까지 이대로예요.",
    },
    talk: Talk {
        picture_waits: |blind| {
            format!(
                "메시지에 이미지가 있는데 {blind}. 이미지를 읽는 모델을 연결하면 \
                                답변할게요"
            )
        },
        picture_not_sent: |blind| format!("{blind}. 이 메시지에는 이미지가 있어요"),
        no_model: |why| format!("연결된 모델이 없어요. {why}"),
        no_task: |id| format!("{id}{} 없어요", josa::eun(id)),
        ended_already: |title| format!("“{title}”{} 이미 끝났어요", josa::eun(title)),
        ended_itself: |title| format!("“{title}”{} 방금 스스로 끝났어요", josa::i(title)),
        not_work: "작업이 아니라 대화예요. 답변을 멈추려면 /stop만 입력해 주세요",
        dreaming: "제가 끝난 작업을 돌아보는 중이에요. /dream off로 멈출 수 있어요",
        nothing_to_stop: |title| {
            format!(
                "“{title}”{} 아직 시작하지 않아서 멈출 것이 없어요",
                josa::eun(title)
            )
        },
        never_started: |title| {
            format!(
                "“{title}”{} 새 카드로 바뀌어서 시작하지 않았어요",
                josa::eun(title)
            )
        },
        stopped_already: |title| format!("“{title}”{} 이미 멈췄어요", josa::eun(title)),
        ended_how: |title, how| format!("“{title}”{} 이미 끝났어요: {how}", josa::eun(title)),
        worked_on: |id, who| format!("{id}{} {who}에서 하고 있어요", josa::eun(id)),
        waits_first: |id, before, title, how| {
            format!(
                "{id}{} {before} “{title}”({how})이 먼저 끝나야 해요",
                josa::eun(id)
            )
        },
        waits_on: |id, before, title, how| {
            format!(
                "{id}{} {before} “{title}”({how})이 끝나기를 기다려요",
                josa::eun(id)
            )
        },
        cannot_start: |title, why| format!("“{title}”{} 시작할 수 없어요: {why}", josa::eul(title)),
        parts_apart: "서로 다른 작업의 세부 작업이에요. 한 작업씩 시작해 주세요",
        newer_card: |title, newer, id| {
            format!(
                "“{title}”{} 새 카드 “{newer}”({id}){} 바뀌어서 시작하지 않아요",
                josa::eun(title),
                josa::euro(newer)
            )
        },
        newer: |title| format!("“{title}”{} 새 카드로 바뀌었어요", josa::eun(title)),
        not_offered: |title| {
            format!(
                "“{title}”{} 대화에서 제안한 작업이 아니에요. /task {title}{} \
                              크루에게 새로 맡길 수 있어요",
                josa::eun(title),
                josa::euro(title)
            )
        },
        not_started: |title, id| {
            format!(
                "“{title}”{} 아직 시작하지 않았어요. /start {id}{} 시작할 수 \
                              있어요",
                josa::eun(title),
                josa::euro(id)
            )
        },
        not_ended: |title| format!("“{title}”{} 아직 끝나지 않았어요", josa::eun(title)),
        not_again: |title, why| {
            format!("“{title}”{} 다시 시도할 수 없어요: {why}", josa::eul(title))
        },
        started_already: "이미 시작했거나 기다리는 작업이 아니에요",
        comes_after: |part, title, how, then| {
            format!(
                "“{part}”{} “{title}”({how}) 다음에 해야 해요. {then}",
                josa::eun(part)
            )
        },
        once_done: "그 작업이 끝나면 시작할 수 있어요",
        start_again_first: |ids| {
            format!(
                "/start {ids}{} 그 작업부터 다시 시작할 수 있어요",
                josa::euro(ids)
            )
        },
        ended_status: |status| format!("{status}"),
        role: |name, why| format!("역할 {name}: {why}"),
        model: |spec, why| format!("모델 {spec}: {why}"),
        goal_over: |id| {
            format!(
                "{id}{} 이미 달성했거나 그만둔 목표예요. /goal reopen {id}{} 다시 \
                            시작할 수 있어요",
                josa::eun(id),
                josa::euro(id)
            )
        },
        yours: "Theseus와 나눈 대화",
        kept_here: "이 대화는 이 컴퓨터의 .theseus/ 폴더에 저장하고, git에는 들어가지 않아요. \
                    목표에 동의하시기 전에는 다른 것은 바꾸지 않아요.",
        a_change: "변경",
        a_work: "작업",
        a_question: "질문",
        to_crew: |title| format!("“{title}” 크루에게 한 말이에요. 크루는 답변하기 전에 끝났어요"),
        about: |what, title| format!("{what}에 대해: {title}"),
        nothing_to_say: "드릴 말씀을 찾지 못했어요. 다르게 물어봐 주세요",
        no_answer: "답변하지 못했어요",
        broke_off: "답변이 여기서 끊겼어요",
        stopped_before: "답변하기 전에 멈추셨어요.",
        stopped_here: "여기서 멈추셨어요.",
        looking: "찾아보는 중",
        thinking: "생각하는 중",
        answering: "답변하는 중",
        to_go_on: "아직 끝나지 않았어요 · Theseus가 다음에 답변할 때 이어져요",
        waits_turn: "순서를 기다리고 있어요",
        card_below: |title| format!("{title} · 카드는 아래에 있어요"),
        tending: "Theseus 돌보기",
    },
    status: Status {
        proposed: "시작 전",
        active: "진행 중",
        done: "완료",
        partial: "일부 완료",
        blocked: "막힘",
        failed: "실패",
        replaced: "대체됨",
        parked: "답변 대기",
        diverged: "기록과 달라 멈춤",
    },
    sent: Sent {
        stopped_above: |above| format!("이 작업이 속한 {above}{} 멈추셨어요", josa::eul(above)),
        was_stopped: |id, title| format!("멈춘 {id} “{title}”"),
        ended_as: |id, title, status| format!("{status}{} 끝난 {id} “{title}”", josa::euro(status)),
        waits_undone: |those| format!("먼저 끝나야 하는 작업이 끝나지 못했어요: {those}"),
        by_name: |id, title, more| {
            format!("{id} “{title}”의 세부 작업으로 직접 시작하셨어요{more}")
        },
        with_plans: |id, title, more| {
            format!(
                "{id} “{title}”{} 그 계획을 시작하셨고, 이 작업도 같은 목표를 \
                             위한 거예요{more}",
                josa::wa(title)
            )
        },
        in_voyage: |goal, voyage, level, more| {
            format!(
                "가까운 목표 {voyage} 안의 {goal}{} 위한 작업이라 {level}에서 바로 \
                            보냈어요{more}",
                josa::eul(goal)
            )
        },
        no_voyage: |goal, voyage, more| {
            format!(
                "{goal}{} 위한 작업이고 가까운 목표에 속하지 않아요. L2에서 바로 \
                            보내면서 가까운 목표 {voyage}{} 제안했어요{more}",
                josa::eul(goal),
                josa::eul(voyage)
            )
        },
        not_independent: |role, work, all| {
            format!(
                "{role} 크루는 검토할 작업({work})과 다른 제공자를 써야 \
                                  하는데, 그런 모델이 없어요: {all}"
            )
        },
        run_on: |run, provider| format!("{run}, 제공자 {provider}"),
        independent: |work, on| format!(". 검토할 작업({work})과 따로 {on}에서 실행해요"),
        asks: |question| format!("먼저 여쭤봤어요: {question}"),
        no_answer: |gate, how| format!("질문 {gate}{} 답변 없이 끝났어요: {how}", josa::i(gate)),
        answered: |answer, petition, more| {
            format!(
                "{petition}에 {answer}{} 답하셨어요{more}",
                josa::euro(answer)
            )
        },
        approved: |petition, more, and| format!("{petition}에서 승인하셨어요{more}{and}"),
        and_said: |words| format!(". 덧붙이신 말: {words}"),
        the_petition: "질문",
    },
    story: Story {
        unfinished: "작업이 아직 끝나지 않았어요",
        waits_for_you: "답변을 기다리고 있어요",
        was_under_way: |title| format!("“{title}”{} 하고 있었어요", josa::eul(title)),
        no_step: "그 뒤로 진행한 단계는 없어요",
        one_more_step: "그 뒤로 한 단계를 더 진행했어요",
        more_steps: |n| format!("그 뒤로 {n}단계를 더 진행했어요"),
        said_to_it: |words, when| format!("작업에 하신 말: “{words}” · {when}"),
        it_answered: |said| format!("크루의 답변: “{said}”"),
        passed_on: "답변하기 전에 작업이 끝나서 제가 대신 받았어요",
        heard: "크루가 그 말을 들었어요",
        will_hear: "지금 하는 단계가 끝나면 크루가 그 말을 들어요",
        offered: |title| format!("제가 제안했어요: “{title}”"),
        said_before: |n| format!("그 전에도 {n}번 말씀하셨어요"),
        stopped_it: |when| format!("직접 멈추셨어요 · {when}"),
        you_said: |words| format!("하신 말: “{words}”"),
        tried_again: |title, ended, when| {
            format!(
                "“{title}”{} 다시 시도하셨어요{ended}{when}",
                josa::eul(title)
            )
        },
        had_stopped: " (전에 멈추신 작업)",
        had_ended: |how| format!(" (지난번 결과: {how})"),
        asked_yourself: |title| format!("직접 요청하셨어요: “{title}”"),
        lost_before: "그 전에 하신 말은 기록에 없어요",
        started_it: |when| format!("직접 시작하셨어요 · {when}"),
        started_by_order: |when| format!("묻지 말고 시작하라고 하신 대로 제가 시작했어요 · {when}"),
        said_not_yet: |when| format!("나중에 하겠다고 하셨어요 · {when}"),
        waits_to_start: "직접 시작해 주시기를 기다리고 있어요",
        proposed: |title| {
            format!(
                "다른 작업을 하다가 제가 “{title}”{} 제안했어요",
                josa::eul(title)
            )
        },
        took_up: |title| {
            format!(
                "끝난 작업을 돌아보다가 제가 “{title}”{} 시작했어요",
                josa::eul(title)
            )
        },
        begun_directly: |title| {
            format!(
                "“{title}”{} 대화가 아니라 직접 시작한 작업이에요",
                josa::eun(title)
            )
        },
        split_off: |title| format!("그중 일부로 “{title}”{} 나뉘어 나왔어요", josa::i(title)),
        put_on_card: |goal, id| format!("제가 카드로 보여 드렸어요: “{goal}” · /why offer/{id}"),
        picked_first: "첫 목표로 고르셨어요",
        changed_to: |goal| format!("“{goal}”{} 바꾸셨어요", josa::euro(goal)),
        left_open: |what| format!("{what}: 비워 두셨어요"),
        agreed: |when| format!("시작하기로 동의하셨어요 · {when}"),
        earlier_questions: |n| format!("그 전에 질문을 {n}번 드렸어요"),
        asked: |question| format!("질문을 드렸어요: “{question}”"),
        answered: |answer| format!("하신 답변: “{answer}”"),
        stopped_first: "답변하시기 전에 멈췄어요",
        proposed_changes: |targets| format!("제가 아는 내용을 바꾸자고 제안했어요: {targets}"),
        wrote: |n| format!("파일을 {n}번 썼어요"),
        ran: |n| format!("명령을 {n}개 실행했어요"),
        wrote_and_ran: |n, m| format!("파일을 {n}번 쓰고 명령을 {m}개 실행했어요"),
        no_writing: "파일을 쓰려고 했지만 허용되지 않았어요",
        no_running: "명령을 실행하려고 했지만 허용되지 않았어요",
        neither: "파일을 쓰고 명령을 실행하려고 했지만 허용되지 않았어요",
        step_done: "이 단계는 끝났어요",
        step_cut_short: "그래서 이 단계도 중간에 멈췄어요",
        step_failed: "이 단계는 실패했어요",
        step_waits: "이 단계는 답변을 기다리고 있어요",
        step_paused: "이 단계는 잠시 멈춰 있어요",
        step_at_work: "이 단계를 진행하고 있어요",
        step_cut_off: "이 단계는 중간에 끊겼고, 지금은 아무도 하고 있지 않아요",
        what_it_did: "그때까지 한 일은 남아 있어요",
        replaced: "새 제안으로 바뀌어서 시작하지 않았어요",
        replaced_by: |title| {
            format!(
                "새 제안 “{title}”{} 바뀌어서 시작하지 않았어요",
                josa::euro(title)
            )
        },
        work_done: "작업을 마쳤어요",
        work_in_part: "작업을 일부만 마쳤어요",
        work_blocked: "작업이 막혔어요",
        work_failed: "작업이 실패했어요",
        serves: |id| format!("{id}{} 위한 작업이에요", josa::eul(id)),
        names_of_today: |up| {
            format!("{up}. 지금 쓰는 이름이에요. 그때 이름은 git에 남아 있지 않아요")
        },
        no_goal_yet: "아직 이 작업이 향할 목표가 없어요",
        serves_unknown: |id| {
            format!(
                "{id}{} 위한 작업인데, 이 World에는 그 페이지가 없어요",
                josa::eul(id)
            )
        },
        serves_same_name: "같은 이름의 목표를 위한 작업이에요",
        serves_goal: |title| format!("“{title}” 목표를 위한 작업이에요"),
        not_decided_yet: ". 그 목표가 무엇을 위한 것인지는 아직 정하지 않았어요",
        which_is_for: |title| format!(" → “{title}”"),
        the_purpose: " → 이 프로젝트의 목적",
        nothing_says: ". 그것이 무엇을 위한 것인지는 아직 적혀 있지 않아요",
        passed_to_it: |words, when| format!("대화에서 작업에 전하신 말: {words} · {when}"),
    },
    note: Note {
        changed_now: "방금 내용이 바뀌었어요 · 한 번 더 눌러 주세요",
        broke: "이 일을 맡은 부분이 고장 났어요. Theseus를 다시 열어 주세요",
        no_record: "기록이 없어요",
        unread: "읽지 못했어요. 다시 해 보세요",
        cannot_read: |why| format!("읽지 못했어요: {why}"),
        part_broke: |part| format!("화면의 {part} 부분이 고장 났어요. Theseus를 다시 열어 주세요"),
        no_shell: "돌아갈 셸이 없어요 · Ctrl+C로 종료해요",
        stands_still: "Theseus와 하던 일을 모두 멈췄어요. fg를 입력하면 이어져요.",
    },
    work: Work {
        went_on: |was, why, now| {
            format!(
                "{was}{} 계속할 수 없었어요: {why}. {now}{} 이어서 했어요",
                josa::eun(was),
                josa::i(now)
            )
        },
        began_again: |why| format!("중간에 끊겼어요: {why}. 다시 시작했어요"),
        taken_over: |now| format!("{now}{} 이어서 했어요", josa::i(now)),
        by_day: |day| format!("{day}까지"),
        done_when: |what| format!("완료 기준: {what}"),
        own_script: "따로 실행한 스크립트",
        stops: "멈추는 중…",
        needs_you: "확인 필요",
        waits_parts: "세부 작업 대기",
        cut_off: "끊김",
        not_started: "시작 전",
        waiting: "대기 중",
        not_repeated: "기록과 다르게 진행됨",
        quiet: |stand, time| format!("{stand} · {time}째 조용함"),
        nothing_for_it: " · 아직 시작한 작업이 없어요",
        other: " 그 밖의 작업",
        older: " 더 오래된 작업은 History에 있어요",
        work_on_it: "이 목표의 작업",
        nothing_ran: "아직 진행된 것이 없어요",
        what_ran: "진행된 내용",
        until: |time| format!(" – {time}"),
        more_before: |n| format!("  이전 실행 {n}개"),
        steps_before: |n| format!("이전 단계 {n}개"),
        step_at: |time, stand| format!("{time} 단계 · {stand}"),
        more_parts: |n| format!("세부 작업 {n}개 더"),
        more_waiting: |n| format!("대기 중인 세부 작업 {n}개 더"),
    },
    step: Step {
        may_not: "허용되지 않음",
        too_long: "시간이 너무 오래 걸림",
        ended_with: |n| format!("종료 코드 {n}"),
        cut_short: "중간에 끊김",
        script_failed: "스크립트가 실패함",
        running: |command| format!("{command} 실행 중"),
        running_one: "명령 실행 중",
        reading: |file| format!("{file} 읽는 중"),
        reading_one: "파일 읽는 중",
        looking: "파일을 살펴보는 중",
        changing: "파일 바꾸는 중",
        waiting: "잠시 기다리는 중",
        asking: "여쭤보는 중",
        at_work: "작업 중",
        file: "파일 하나",
        files: |n| format!("파일 {n}개"),
        and_files: |names, n| format!("{names} 외 파일 {n}개"),
        read: |files| format!("{files} 읽음"),
        looked: "파일을 살펴봄",
        changed: |files| format!("바꾼 파일: {files}"),
        changed_more: |files, n| format!("바꾼 파일: {files} 외 {n}개"),
        knowledge: "프로젝트에 대해 아는 것을 찾아봄",
        proposed: "아는 내용을 바꾸자고 제안함",
        noted: |text| format!("기록함: {text}"),
        no_read: |why| format!("파일을 읽지 못함: {why}"),
        no_look: |why| format!("파일을 살펴보지 못함: {why}"),
        no_change: |why| format!("파일을 바꾸지 못함: {why}"),
        no_run: |why| format!("명령을 실행하지 못함: {why}"),
        failed: |why| format!("스크립트가 실패함: {why}"),
        worked_out: "생각을 정리함",
        command: "명령 하나",
        ran: |command| format!("{command} 실행"),
        ran_until: |command, end| format!("{command} 실행: {end}"),
        it_ended: |n| format!("종료 코드 {n}"),
        talk_doing: "작업이 시작된 대화 살펴보는 중",
        talk: "작업이 시작된 대화를 살펴봄",
    },
    pic: Pic {
        cannot_send: |why| format!("보낼 수 없어요: {why}"),
        unreadable: "읽을 수 없어요",
        note: |name, note| format!("{name}: {note}"),
        refused: |name, why| format!("{name}: {why}"),
        too_many: |most| format!("메시지 하나에 이미지는 {most}개까지 보낼 수 있어요"),
        blind: |model| {
            format!(
                "{model}{} 이미지를 받지 못해요 · Enter를 누르면 할 수 있는 일을 보여 \
                        드려요",
                josa::eun(model)
            )
        },
        not_sendable: |name| format!("{name}{} 보낼 수 없어요", josa::eun(name)),
        goes_with: "메시지와 함께 보내요 · Backspace로 뺄 수 있어요",
        pasted: "붙여 넣은 이미지",
        goes_along: "이미지도 함께 보내요 · Enter 보내기 · Backspace 빼기",
        message_only: "✗ 이미지는 메시지에만 붙일 수 있어요. 이미지를 빼거나 말로 적어 주세요",
        goal_first: "✗ 먼저 목표를 글로 알려 주세요. 이미지는 그다음 메시지부터 붙일 수 있어요",
        making: |name| format!("{name} 보낼 준비를 하고 있어요…"),
        too_heavy: "✗ 이미지가 너무 커서 한 번에 보낼 수 없어요. 하나를 빼 주세요",
        pick_waits: "✗ 위에 있는 메시지가 아직 선택을 기다리고 있어요",
        not_ready: |name| format!("{name}{} 아직 준비되지 않았어요", josa::i(name)),
        no_others: |model| {
            format!(
                "{model}{} 이미지를 받지 못해서 보내지 않았어요. 연결된 다른 모델도 \
                            마찬가지예요. /models에서 이미지를 받는 모델을 연결할 수 있어요.",
                josa::eun(model)
            )
        },
        others: |model| {
            format!(
                "{model}{} 이미지를 받지 못해서 보내지 않았어요.",
                josa::eun(model)
            )
        },
        ask_once: |model| format!("이번만 {model}에게 보내기"),
        without: "이미지 빼고 보내기",
        change: "고쳐 쓰기",
        moves: "움직이는 이미지라서 첫 장면만 보내요",
        drawing: "벡터 이미지라서 그림으로 바꿔 보내요",
        scaled: |from, to| {
            format!(
                "{from}에서 {to} 크기로 줄였어요. 작은 글씨가 있다면 그 부분만 잘라 \
                         보내는 편이 잘 읽혀요"
            )
        },
        kind: |what| format!("{what} 파일이에요. png, jpeg, gif, webp, svg만 보낼 수 있어요"),
        no_kind: "보낼 수 있는 이미지가 아니에요. png, jpeg, gif, webp, svg만 보낼 수 있어요",
        too_large: "너무 커서 이미지로 읽을 수 없어요",
        not_read: |why| format!("이미지로 읽을 수 없어요: {why}"),
        pdf: "PDF",
        bmp: "BMP",
        avif: "AVIF",
        heic: "HEIC 이미지나 동영상",
        svg: "SVG",
        no_file: "파일이 없어요",
        outside: "프로젝트 밖에 있어요",
        cannot_read: "읽을 수 없어요",
        not_a_file: "파일이 아니에요",
        too_large_to_draw: "너무 커서 보여 드릴 수 없어요",
        no_picture: "여기서 보여 줄 수 있는 이미지가 아니에요",
        empty: "비어 있어요",
        cannot_draw: "보여 드릴 수 없어요",
        too_slow: "그리는 데 너무 오래 걸려요",
        being_drawn: "그리는 중…",
        on_the_web: "웹에 있는 이미지예요",
        picture: |at| format!("이미지 · {at}"),
    },
    conn: Conn {
        no_key: |name| format!("{name}{} 키가 필요 없어요", josa::eun(name)),
        no_answer: |name| {
            format!(
                "{name}{} 응답하지 않아요. 실행한 뒤 다시 골라 주세요",
                josa::i(name)
            )
        },
        needs: |name, what| format!("{name}{} 쓰려면 {what} 값이 필요해요", josa::eul(name)),
        nothing_typed: "아직 입력한 내용이 없어요",
        mend: "그 파일을 고치면 이어서 할게요. 읽을 수 없는 파일은 덮어쓰지 않아요.",
        unreadable: |why| format!("✗ 읽을 수 없어요: {why}"),
        thinks_with: |model| format!("{model}{} 생각해요", josa::euro(model)),
        both: |alone, fast| format!("{alone} · 짧은 일은 {fast}"),
        see_wrong: "무엇이 잘못됐는지 보기",
        connect: "모델 연결하기",
        unreadable_file: " ✗ models.toml 읽을 수 없음 ",
        nothing_yet: "아직 고를 것이 없어요",
        reading: "모델을 읽고 있어요…",
        no_match: "맞는 것이 없어요",
        next: "다음",
        store: "저장",
        answer: "답하기",
        cancel: "취소",
        close: "닫기",
        again: "새 키 또는 로그인",
        which_alias: "어느 쪽에 모델을 연결할까요? deep은 깊이 생각할 때, fast는 짧은 일에 써요.",
        whose_first: "어느 제공자의 모델을 쓸까요? 계정이 있거나 이 컴퓨터에서 실행 중인 것을 \
                      골라 주세요.",
        whose: "어느 제공자의 모델인가요? 바로 쓸 수 있는 것이 위에 있어요.",
        two_ways: |name| {
            format!(
                "{name}{} 두 가지 방법으로 연결할 수 있어요.",
                josa::eun(name)
            )
        },
        beside_key: |name| format!("{name}{} 키와 함께 이 값도 필요해요.", josa::eun(name)),
        type_key: "API 키를 입력하거나 붙여 넣어 주세요. 화면에 보이지 않고, 이 컴퓨터에만 \
                   저장돼요.",
        storing: "키를 저장하고 있어요…",
        enter_code: "아무 기기에서나 이 페이지를 열고 코드를 입력해 주세요.",
        open_page: "브라우저에서 이 페이지를 열고 로그인해 주세요.",
        starting: "로그인을 시작하고 있어요…",
        which_first: "어떤 모델을 쓸까요? 깊이 생각하는 deep과 짧은 일을 하는 fast를 모두 \
                      맡아요. 나중에 /models에서 나눌 수 있어요.",
        which: |alias| format!("`{alias}`에 어떤 모델을 연결할까요?"),
        connect_title: "모델 연결",
        choose_above: "위에서 골라 주세요",
        find_provider: "제공자 찾기",
        type_name: "이름 일부를 입력해 주세요",
        find_model: "모델 찾기",
        type_it: "입력하거나 붙여 넣어 주세요",
        api_key: "API 키",
        storing_it: "저장하고 있어요…",
        your_answer: "답변",
        sign_in: "로그인",
        waiting: "기다리고 있어요…",
        code: |code| format!("코드  {code}"),
        waiting_for: "로그인을 기다리고 있어요…",
        sign_in_to: |name| format!("{name}에 로그인"),
        use_key: "API 키 사용",
    },
    pages: Pages {
        changes: "마지막 작업에서 바뀐 파일을 줄 단위로 보기",
        changes_of: "다른 작업의 변경 보기 (예: /changes task/4)",
        read: "Theseus가 아는 내용 읽기 (예: /read charter)",
        history: "Theseus가 아는 내용이 바뀌어 온 과정 보기 (예: /history charter)",
        not_here: |id| format!("{id}{} 여기에 적혀 있지 않아서 열 수 없어요", josa::eun(id)),
        nothing_yet: "아직 아무것도 없어요. 먼저 하고 싶은 일을 말해 주세요",
        say_what: |command| format!("{command} charter처럼 무엇을 볼지 적거나, 먼저 골라 주세요"),
        none_called: |name| format!("이 World에는 {name}{}는 것이 없어요", josa::ira(name)),
        no_git: "이 World는 git 저장소에 있지 않아서 바뀐 기록이 없어요",
        several: |name, ids| {
            format!("{name}에 맞는 것이 여러 개예요. 하나를 골라 적어 주세요: {ids}")
        },
        due: "기한",
        measures: "지표",
        more: |n| format!(" 외 {n}개"),
        by: |author| format!("{author}"),
        its_parts: "세부 작업",
        history_of: |title| format!("{title}의 변경 기록"),
        changed_in: |id| format!("{id}에서 바뀐 내용"),
        changed_in_world: "World에서 바뀐 내용",
        reading_change: "바뀐 내용을 읽고 있어요…",
        cut_here: |command| {
            format!(
                "길어서 여기까지만 보여 드려요. {command}{} 전체를 볼 수 있어요.",
                josa::euro(command)
            )
        },
        why: |cite| format!("이유 · {cite}"),
        what_changed: "바뀐 내용",
        why_of: |plank| format!("{plank} 이유"),
        gone: |id| format!("{id}{} 이제 이 World에 없어요", josa::eun(id)),
        what_for: "무엇을 위한 목표인지",
        nothing_more: "더 적힌 내용이 없어요.",
        goes_with: "관련 페이지",
        missing: |id| format!("✗ {id} (없음)"),
        reading_history: "변경 기록을 읽고 있어요…",
        too_slow: "git이 이 기록을 읽는 데 너무 오래 걸려서 멈췄어요.",
        no_commit: |id| {
            format!(
                "{id}{} 바꾼 커밋이 아직 없어요. git에 들어 있지 않아요.",
                josa::eul(id)
            )
        },
        never: |id| {
            format!(
                "{id}{} 이 World에 없고, 이 페이지를 바꾼 커밋도 없어요.",
                josa::eun(id)
            )
        },
        as_was: |path| format!("  이전 이름 {path}"),
        older: "더 오래된 변경은 보여 주지 않아요.",
        new: "새 파일",
        removed: "삭제됨",
        was: |name| format!("이전 이름 {name}"),
        binary: |note| format!("{note} (바이너리)"),
        nothing_here: "여기서 바뀐 것은 없어요.",
        did_close: |day| format!("{day} 로그북 마무리"),
        did_add: |names| format!("{names} 추가"),
        did_change: |names| format!("{names} 변경"),
        did_retire: |names| format!("{names} 폐기"),
        did_confirm: |names| format!("{names} 확인"),
        did_withdraw: |names| format!("{names} 확인 취소"),
        did_restore: |names| format!("{names} 되돌림"),
        did_keep: |names| format!("{names} 직접 고친 내용대로 유지"),
        then: |list, next| format!("{list}, {next}"),
        you_stopped: |title| format!("“{title}” 중단"),
        in_part: |title| format!("“{title}” 일부만 완료"),
        blocked: |title| format!("“{title}” 막힘"),
        failed: |title| format!("“{title}” 실패"),
        finished: |title| format!("“{title}” 완료"),
        talk: "작업이 시작된 대화 보기 (예: /talk task/4)",
    },
    waits: Waits {
        nothing_runs: |why| format!("지금은 진행되지 않아요: {why}"),
        nobody_works: "지금은 맡은 크루가 없어요",
    },
    sign: Sign {
        expired: "로그인을 마치기 전에 코드가 만료되었어요",
        wrong_issuer: |name, was, expected| {
            format!(
                "저장된 {name} 로그인은 {expected}{} 아니라 {was}에서 받은 \
                               것이에요. 다시 로그인해 주세요",
                josa::i(expected)
            )
        },
        how: |name| format!("{name}에 어떻게 로그인할까요?"),
        no_code: |name| format!("{name}에서 코드를 받지 못했어요"),
        refused: |name| format!("{name}에 로그인하지 못했어요"),
        openai_no_code: "OpenAI에서 코드를 받지 못했어요. 브라우저로 로그인해 보세요",
        none_offered: |name| format!("{name}에서 로그인 방법을 받지 못했어요"),
        google_terms: "Google AI Ultra 요금제의 요청에는 Google의 무료 서비스 약관이 적용돼요. \
                       Google이 요청과 응답을 기록하고 검토할 수 있어요. \
                       https://ai.google.dev/gemini-api/terms#unpaid-services",
        finish: "브라우저에서 로그인을 마쳐 주세요. 다른 컴퓨터의 브라우저라면 마지막에 열린 \
                 주소를 여기에 붙여 넣어 주세요:",
        too_late: "브라우저에서 응답이 오지 않아 시간이 지났어요",
        paste_after: "로그인한 뒤, 페이지에 나온 코드를 붙여 넣어 주세요.",
        paste: "코드를 여기에 붙여 넣어 주세요:",
        no_account: "OpenAI가 준 토큰에 ChatGPT 계정이 없어요",
        not_renewed: |name| format!("{name} 로그인을 갱신하지 못했어요"),
        enterprise: "GitHub Enterprise 주소를 적어 주세요. github.com이면 비워 두세요:",
        not_github: "GitHub 서버의 주소가 아니에요",
        no_copilot: "GitHub에서 Copilot 토큰을 받지 못했어요",
        copilot_unlisted: "Copilot의 모델 목록을 받지 못해 켜 둔 모델이 없어요. github.com에서 \
                           직접 켜야 할 수도 있어요.",
        copilot_left: |models| {
            format!(
                "Copilot에서 {models}{} 켜지 못했어요. 쓰려면 github.com에서 \
                               약관에 동의해 주세요.",
                josa::eul(models)
            )
        },
        no_meta: "Meta에서 키를 받지 못했어요",
        google_needs: |what, name| {
            format!(
                "Google AI Ultra를 쓰려면 직접 만든 {what}{} 필요해요 ({name})",
                josa::i(what)
            )
        },
        google_no_ultra: "Google이 Google AI Ultra 요금제 사용을 허용하지 않았어요",
        google_other: "Google의 ID 토큰이 이번 로그인의 것이 아니에요",
        in_browser: "이 컴퓨터의 브라우저로 로그인",
        on_device: "다른 기기에서 코드 입력",
        copy_code: "브라우저에서 코드 복사",
        no_meta_yet: |url| format!("Meta에서 키를 받지 못했어요. {url}에서 설정을 마쳐 주세요"),
        client_id: "클라이언트 ID",
        client_secret: "클라이언트 보안 비밀번호",
        google_client: |what, name| {
            format!(
                "AI Ultra 요금제에 승인된 본인 Google 데스크톱 앱의 {what} \
                                ({name}):"
            )
        },
        incomplete: |refused| format!("{refused}: 저장된 내용이 온전하지 않아요"),
        turned_down: |why| format!("제공자가 로그인을 거절했어요: {why}"),
        other_sign_in: "붙여 넣은 주소는 다른 로그인의 것이에요",
        full_address: "브라우저의 주소를 전부 붙여 넣어 주세요",
        holds_no_code: "붙여 넣은 내용에 코드가 없어요",
        signed_in: "로그인함",
        stored_key: "저장된 키",
        connects: |why, provider| format!("{why}; `theseus login {provider}`로 연결할 수 있어요"),
        unfinished: "인증 정보를 찾는 일이 끝나지 않았어요",
        no_key_needed: "키가 필요 없음",
        not_accepted: "저장된 로그인을 제공자가 더 이상 받지 않아요",
        empty_key: "키가 비어 있어요",
        no_sign_in: "로그인할 수 없는 제공자예요",
        nothing_stored: "저장된 키나 로그인이 없어요",
        unset: |name| format!("환경 변수 {name}{} 설정되지 않았어요", josa::i(name)),
        none_set: |names| format!("환경 변수 {names} 가운데 설정된 것이 없어요"),
        held: |path| {
            format!(
                "다른 프로세스가 {path}{} 너무 오래 잡고 있어요",
                josa::eul(path)
            )
        },
        not_written: "인증 정보를 저장하지 못했어요",
        broken_store: |path, line, column| {
            format!(
                "{path}{} 인증 정보 파일이 아니에요 ({line}행 {column}열). \
                               고치거나 다른 곳으로 옮겨 주세요",
                josa::eun(path)
            )
        },
        aws_no_profile: |source| {
            format!(
                "{source}{} ~/.aws/config에도 ~/.aws/credentials에도 없어요",
                josa::i(source)
            )
        },
        aws_web: "웹 자격 증명 역할",
        aws_container: "컨테이너 역할",
        aws_none: "AWS 인증 정보가 없어요. AWS_BEARER_TOKEN_BEDROCK이나 AWS_ACCESS_KEY_ID와 \
                   AWS_SECRET_ACCESS_KEY, 또는 AWS_PROFILE을 설정해 주세요 (EC2 인스턴스 역할은 \
                   지원하지 않아요)",
        aws_role: "역할 전환 (role_arn)",
        aws_sso: "SSO 로그인 (sso_session)",
        aws_sso_url: "SSO 로그인 (sso_start_url)",
        aws_console: "콘솔 로그인 (login_session)",
        aws_no_keys: |source| {
            format!(
                "{source}에 aws_access_key_id와 aws_secret_access_key가 없고 \
                              credential_process도 없어요"
            )
        },
        aws_unsupported: |source, what| {
            format!(
                "{source}{} 쓰는 {what}{} 지원하지 않아요. `aws configure \
                                  export-credentials --format env` 같은 명령으로 키를 넣어 \
                                  주세요",
                josa::i(source),
                josa::eun(what)
            )
        },
        aws_process_failed: |source, status| {
            format!(
                "{source}의 credential_process가 실패했어요 ({status}). \
                                     직접 실행하면 이유를 볼 수 있어요"
            )
        },
        aws_process_other: |source| {
            format!(
                "{source}의 credential_process가 버전 1 인증 정보를 내놓지 \
                                    않았어요"
            )
        },
        gcp_none: "Google Cloud 인증 정보가 없어요. GOOGLE_CLOUD_API_KEY를 설정하거나 `gcloud \
                   auth application-default login`을 실행해 주세요",
        gcp_not_json: |path| format!("{path}{} 올바른 JSON이 아니에요", josa::eun(path)),
        gcp_lacks: |path, name| format!("{path}에 {name}{} 없어요", josa::i(name)),
        gcp_other_cloud: |path| {
            format!(
                "{path}{} googleapis.com이 아닌 다른 클라우드의 것이에요",
                josa::eun(path)
            )
        },
        gcp_other_file: |path| {
            format!(
                "{path}{} service_account 파일도 authorized_user 파일도 아니에요",
                josa::eun(path)
            )
        },
        no_account_id: "인증 정보에 ChatGPT 계정 ID가 없어요. 다시 로그인해 주세요",
        unknown_model: |name| format!("{name}{}는 모델이나 별칭이 없어요", josa::ira(name)),
    },
    view: View {
        too_small: "theseus: 창이 너무 작아요 (40×12 이상으로 키워 주세요)",
        no_records: |why| format!("기록을 읽을 수 없어요: {why}   "),
        no_world: |why| format!("World를 읽을 수 없어요: {why}"),
        and_more: |n| format!(" (외 {n}개)"),
        out: "예산 소진",
        more_work: |n| format!(" 외 {n}개"),
        aims: |goal| format!("  · 목표: {goal}"),
        no_work: "아직 작업이 없어요. 제가 하는 일이 여기에 나오고, 열어서 안을 들여다볼 수 \
                  있어요.",
        no_history: "아직 아무 일도 없었어요. 제가 한 일과 그 이유가 여기에 적혀요.",
        no_knowledge: "이 프로젝트에 대해 적어 둔 것이 아직 없어요.",
        no_past: |why| format!("지금은 지난 일을 읽을 수 없어요: {why}."),
        no_changes: |why| format!("World에서 바뀐 내용을 읽을 수 없어요: {why}"),
        reading: "World에서 바뀐 내용을 읽고 있어요…",
        world_intro: "Theseus가 이 프로젝트에 대해 아는 내용이에요. Enter를 누르면 열어서 읽을 \
                      수 있어요.",
        folded: " · 접힘",
        work_intro: "목표와, 목표마다 Theseus가 하는 일이에요. Enter를 누르면 열어서 들여다볼 \
                     수 있어요.",
        needs_you: "확인할 일 ",
        f1_shows: |said| format!("{said} … F1 전체 보기"),
        answered: |answer, question| format!("“{answer}”{}고 답함 · {question}", josa::ira(answer)),
        history_intro: "지금까지 있었던 일이에요. 맨 아래가 가장 최근이고, Enter를 누르면 \
                        이유를 볼 수 있어요.",
        new: |n| format!("새 기록 {n}개"),
        latest: " 최신",
        night: "밤",
        day: "낮",
        changes_unread: |why| format!(" · World에서 바뀐 내용을 읽을 수 없어요: {why}"),
        changes_older: " · World의 더 오래된 변경은 보여 주지 않아요",
        correction: "정정 ",
        corrected: |ids| format!("  → 정정 {ids}"),
        why: "[이유]",
        by_you: "— 나",
        records: |n| format!("근거 {n}개"),
        record_at: |k, n| format!("근거 {n}개 중 {k}번째"),
        working: |n| format!("{n}개 진행 중"),
        wants_you: |n| format!("확인할 일 {n}개"),
        say_work: "하고 싶은 일을 말해 주세요. 예: “이 폴더에 무엇이 있는지 정리해 줘”",
        say_something: "할 일을 맡겨 보세요. 예: “이 폴더에 무엇이 있는지 정리해 줘”",
        say_read: "이렇게 말해 보세요. “이 프로젝트를 읽고 중요한 것을 적어 줘”",
        below: |n| format!("↓ {n}줄 더"),
    },
    spend: Spend {
        today: "오늘  ",
        nothing: "사용 없음",
        tokens: |n| format!("{n}토큰"),
        no_cap: "   하루 한도 없음",
        ran_out: "  소진",
        runs_stop: " · 실행을 멈춰요",
        since: |from| format!("  {from}부터"),
    },
    open: Open {
        stuck: "막힘",
        took: |stand, at, time| format!("{stand} {at} · {time} 걸림"),
        you: |words| format!("나: {words}"),
        you_to_all: |title, words| format!("나, “{title}” 전체에: {words}"),
        lines_cut: |n| format!("⋯ {n}줄은 여기서 보여 주지 않아요"),
        heard_when: |by, when, end| format!("{by} · {when}{end}"),
        to_crew: |title| format!("“{title}” 크루에게"),
        to_theseus: |title| format!("“{title}”에 대해 Theseus에게"),
        theseus_to: |words| format!("“{words}”에 대한 Theseus의 답변"),
        you_chose: "고르셨어요",
        needs_you: "⚑ 확인 필요",
        not_started: |waits| format!("시작 전 · {waits}"),
        newer_offer: "새 제안으로 바뀌었어요",
        did_not_work: "✗ 해내지 못했어요",
        before: "↑ 이전 기록",
        heard: "크루가 들었어요",
        heard_by: |title| format!("“{title}” 크루가 들었어요"),
        at_start: "시작할 때",
        at_step: |n| format!("{n}단계에서"),
        so_i_answer: " · 답변 없이 끝나서 제가 답변해요",
        had_stopped: "이미 멈추신 작업이에요",
        had_ended: "이미 끝난 작업이에요",
        i_answer: ". 제가 답변해요",
        not_heard: |why, next| format!("전하지 못했어요: {why}{next}"),
        sent: |when| format!("보냄 · {when}"),
        once_answered: "질문에 답하시면 크루가 이 말을 들어요",
        parts_hear: "세부 작업들이 지금 단계를 마치면 이 말을 들어요",
        goes_on: "다시 진행되면 크루가 이 말을 들어요",
        after_step: "지금 단계를 마치면 크루가 이 말을 들어요",
        broke_off: |why| format!("답변이 끊겼어요: {why}"),
        crew_deaf: "제가 답변해요. 크루는 이 말을 듣지 않아요",
        you_stopped: "여기서 답변을 멈추셨어요",
        waits_answer: "답변을 기다리는 중",
        offered: "제안함",
        you_started: "시작하셨어요",
        has_ended: "끝났어요",
        stopped_first: "답변하시기 전에 멈췄어요",
        part: "▸ 세부 작업  ",
        adds: "상위 작업에서 받은 추가 지시",
        only_title: "이 작업은 제목만 정해져 있어요",
        nothing_done: "아직 진행한 것이 없어요",
        held: |words| format!("답변: “{words}”. 고르시기 전에는 보내지 않아요."),
        thinks_next: "다음 단계를 생각하는 중",
    },
    greet: Greet {
        hello_in: |name| format!("안녕하세요, Theseus예요. {name}에서 무엇을 해 볼까요?"),
        hello: "안녕하세요, Theseus예요. 무엇을 해 볼까요?",
        opens: |key, name| format!("{key}{} 누르면 {name}에서 답할 수 있어요", josa::eul(key)),
        mend_page: |path| format!("{path}{} 고치거나 git에서 되돌려 주세요.", josa::eul(path)),
        no_model: "생각할 모델이 필요해요. Enter를 누르면 연결할 수 있어요.",
        or_goal: "첫 목표부터 알려 주셔도 좋아요. 목표를 다듬는 데는 모델이 필요 없어요.",
        blank: "이 프로젝트에 대해 무엇이든 물어보거나, 첫 목표를 알려 주세요.",
        yolo: "무엇이든 묻거나 하고 싶은 일을 말해 주세요. 제가 제안한 작업은 바로 시작돼요.",
        usual: "무엇이든 묻거나 하고 싶은 일을 말해 주세요. 작업은 허락하실 때 시작해요.",
        ask_what_needs: "여기서 손볼 곳을 알려줘",
        ask_what_for: "이 프로젝트는 무엇을 위한 거야?",
        ask_what_can: "무엇을 할 수 있어?",
        ask_easier: "이거 더 쓰기 쉽게 만들어줘",
        ask_booking: "미용실 예약 앱을 만들어줘",
    },
    input: Input {
        say: " Theseus와 대화 ",
        say_beside: |n| format!(" Theseus와 대화 · 작업 {n}개는 따로 진행 중 "),
        say_asked: |n| format!(" Theseus와 대화 · {n}개가 답을 기다려요 "),
        discuss: |what| format!(" 이야기하기: {what} "),
        answer: |what| format!(" ⚑ 답변 쓰기: {what} "),
        why_not: |what| format!(" ⚑ 거절 이유: {what} "),
        correct: |when| format!(" {when} 기록 정정 "),
        not_kept: |why| format!("지금은 저장되지 않아요: {why}"),
        type_here: "여기에 입력하세요",
        first_goal: "첫 목표를 적어 주세요",
        unread: "models.toml을 읽을 수 없어요 · /models에서 이유 보기",
        no_model: |how| format!("연결된 모델이 없어요 · {how}{} 연결", josa::euro(how)),
        short: "메시지 입력, / 명령",
        usual: "메시지를 입력하세요. /를 누르면 명령이 나와요",
        go_on: "계속 말씀하셔도 돼요. /를 누르면 명령이 나와요",
        about_work: "궁금한 점이나 바꾸고 싶은 점을 적어 주세요",
        about_it: "궁금한 점이나 생각을 적어 주세요",
        type_answer: "답변을 적어 주세요",
        what_wrong: "어떤 점이 문제인지 적어 주세요",
        new_words: "바꿀 문구를 적어 주세요",
        should_say: "어떻게 고쳐야 할지 적어 주세요",
        drafts: |n| format!(" · 미뤄 둔 초안 {n}개"),
        up: |n| format!("↑ {n}개 더"),
        down: |n| format!("↓ {n}개 더"),
        to_find: |n| format!("글자를 입력하면 {n}개를 더 찾을 수 있어요"),
        cleared: "지웠어요",
        cleared_back: "지웠어요 · ↑ 를 누르면 되돌려요",
    },
    cmd: Cmd {
        models: "모델 연결하기, 다른 모델로 바꾸기",
        help: "여기서 할 수 있는 일 보기",
        help_all: "모든 명령과 화면, 키 보기",
        why: "exec/4 같은 기록의 이유 보기",
        proposals: "결정을 기다리는 World 변경 보기",
        open: "Work, History, Knowledge 열기",
        task: "이야기 없이 바로 크루에게 작업 맡기기",
        goal: "목표 정하기. done, drop, reopen으로 끝내거나 다시 시작",
        always: "앞으로 일하는 방식을 규칙으로 정하기",
        forget: "always/rule-2.md 같은 규칙 그만 지키기",
        approve: "proposal/3 같은 World 변경 승인하기",
        reject: "변경 거절하기. 이유도 적을 수 있어요: proposal/3 너무 길어요",
        start: "제가 제안한 작업 시작하기 (예: task/4)",
        later: "제안한 작업을 나중으로 미루기",
        answer: "기다리는 질문에 답하기 (예: petition/2 네)",
        tell: "진행 중인 작업에 말 전하기: task/4 조금 더 차분하게",
        stop: "지금 하는 답변 멈추기",
        stop_task: "task/4 같은 진행 중인 작업 멈추기",
        stop_all: "모든 작업 멈추기. 다시 시작하라고 하실 때까지 멈춰 있어요",
        resume: "끊긴 작업 이어서 하기",
        again: "잘 안된 작업 다시 해 보기 (예: task/4)",
        new: "새 대화 시작하기",
        back: "이전 대화로 돌아가기",
        dispatch: "준비된 작업에 크루 보내기",
        autonomy: "제가 어디까지 스스로 해도 되는지 보기",
        ask: "작업을 하나하나 직접 시작해요. 계획의 세부 작업도요",
        pilot: "작업은 직접 시작하고, 계획의 세부 작업은 이어서 해요",
        auto: "pilot처럼 하되, 준비된 작업은 묻지 않고 보내요",
        yolo: "제안한 작업을 스스로 시작해요",
        dream: "돌아보기가 켜져 있는지, 얼마나 쓸 수 있는지 보기",
        dream_now: "끝난 작업을 지금 돌아보게 하기",
        dream_off: "돌아보기 끄기",
        dream_on: "돌아보기 켜기",
        genesis: "첫 목표를 시작하다 끊겼다면 이어서 하기",
        seal: "로그북의 가장 최근 날짜 마감하기",
        budget: "오늘 쓴 비용과 한도 보기",
        budget_day: "하루에 쓸 금액 한도 정하기 (달러)",
        crew: "누가 일하고 각자 무엇을 할 수 있는지 보기",
        crew_one: "한 역할만 보기 (예: scout)",
        improve: "제 프로그램을 스스로 고치는 방식 보기",
        hull_auto: "시험을 통과한 프로그램 변경은 바로 적용하기",
        hull_sovereign: "프로그램 변경을 모두 직접 승인하기",
        fonts: "모든 글자에 글꼴이 있는지 보기",
        fonts_install: "없는 글꼴 설치하기",
        fonts_set: "한글 자간 좁히기. 바뀔 내용을 먼저 보여 줘요",
        fonts_undo: "한글을 위해 바꾼 설정 되돌리기",
        language: "버튼과 안내의 언어 보기",
        language_ko: "버튼과 안내를 한국어로 보기",
        language_en: "버튼과 안내를 영어로 보기",
        language_auto: "쓰는 언어에 맞춰 보기",
        shield: "크루가 제 파일을 건드리지 못하게 막고 있는지 보기",
        shield_on: "크루의 명령이 제 기록과 설정, 로그인 정보를 건드리지 못하게 막기",
        shield_off: "크루의 명령을 더 막지 않기",
        panel: "진행 중인 일이 대화 옆에 나오는지 보기",
        panel_off: "패널 숨기기. 입력창 위에 한 줄로 줄여 보여 줘요",
        panel_on: "창이 충분히 넓으면 패널 다시 보기",
    },
    app: App {
        theme: |name| format!("테마 {name} · Ctrl+T를 누르면 다음 테마"),
        explains: |said| format!("{said} · 자세한 설명은 /autonomy"),
        again_to_quit: |what| format!("{what} · 종료하려면 Ctrl+C를 한 번 더 누르세요"),
        not_sent: |words| format!("“{words}”{} 아직 보내지 않았어요", josa::eun(words)),
        not_saved: |words| format!("“{words}”{} 아직 저장하지 않았어요", josa::eun(words)),
        typed_not_sent: "입력한 내용을 아직 보내지 않았어요",
        stops_answering: "지금 종료하면 답변을 멈춰요",
        pauses: |title| format!("지금 종료하면 “{title}” 작업은 다시 열 때까지 멈춰요"),
        one_pauses: "지금 종료하면 진행 중인 작업은 다시 열 때까지 멈춰요",
        many_pause: |n| format!("지금 종료하면 작업 {n}개가 다시 열 때까지 멈춰요"),
        type_first: "먼저 메시지를 입력하세요",
        pick_first: "먼저 ← → 로 고르거나, 메시지를 입력하세요",
        opened_for_you: "열어 드렸어요 · Esc를 누르면 대화로 돌아가요",
        enter_runs: |name| format!("Enter를 한 번 더 누르면 {name}{} 실행해요", josa::eul(name)),
        nothing_to_send: "보낼 내용이 아직 없어요",
        waits_file: "메시지는 종료할 때까지 보관하고, 파일을 고치면 바로 보내요",
        waits_model: "메시지는 종료할 때까지 보관하고, 모델을 연결하면 바로 보내요",
        sent_waits: "보냈어요 · 작업의 질문은 아직 답을 기다려요",
        ledger_broke: "기록을 읽는 부분이 멈췄어요. Theseus를 다시 열어 주세요",
        left_out: |id, why| format!("{id}{} 읽지 못했어요: {why}", josa::eul(id)),
        open_what: "/open work, /open history, /open knowledge 중 하나로 적어 주세요",
        too_old: |id| {
            format!(
                "{id}{} 없거나, 너무 오래되어 보여 드릴 수 없어요",
                josa::eun(id)
            )
        },
        no_such: |id| format!("{id}{} 없어요", josa::eun(id)),
        no_decision: |id| {
            format!(
                "{id}{} 답을 받았지만, 그 결정을 적은 기록이 없어요",
                josa::eun(id)
            )
        },
        nothing_said: "아직 나눈 말이 없어요",
        not_in_history: |id| format!("{id}{} History에 없어요", josa::eun(id)),
        no_record: |name, usage| format!("{name}: 그런 기록이나 페이지가 없어요. {usage}"),
        not_an_entry: "이 줄은 World의 변경이라 정정할 수 있는 기록이 아니에요",
        not_an_entry_work: "이 줄은 끝난 작업이라 정정할 수 있는 기록이 아니에요",
        both: |first, second| format!("{first}. {second}"),
    },
    help: Help {
        text: |starts| {
            format!(
                "“무슨 일이 있었는지 보여줘”, “돌아보기 꺼줘”처럼 편하게 말씀해 \
                       주세요. 제가 하려는 일은 카드로 보여 드리고, ← → 와 Enter로 버튼을 \
                       고르시기 전에는 아무 일도 일어나지 않아요. 글을 입력하는 것만으로는 \
                       결정되지 않아요.{starts}"
            )
        },
        yolo: " yolo 모드에서는 제가 제안한 작업이 바로 시작돼요.",
        work: "목표와 목표별 작업. 열면 안을 볼 수 있어요",
        history: "날짜별로 무슨 일이 있었는지",
        knowledge: "Theseus가 프로젝트에 대해 아는 것과 믿는 것",
        commands: "명령",
        views: "화면 (Tab 또는 F1~F5)",
        keys: "Shift+Tab: 묻지 않고 어디까지 할지 바꾸기 (ask, pilot, auto, 그리고 고르시면 \
               yolo)\n이미지는 파일을 끌어다 놓거나, Ctrl+V로 붙여 넣거나, 경로를 적어서 \
               보내요.\nAlt+Enter: 줄바꿈 · Ctrl+T: 테마 바꾸기\nCtrl+Z: 셸로 나가기 (fg를 \
               입력하면 돌아와요) · Ctrl+C: 종료",
    },
    cannot: Cannot {
        send_pictures: "여기서는 이미지를 보낼 수 없어요",
        answer: "여기서는 답변할 수 없어요",
        start: "여기서는 작업을 시작할 수 없어요",
        do_it: "여기서는 할 수 없어요",
        decide_change: "여기서는 변경을 결정할 수 없어요",
        keep_rules: "여기서는 규칙을 다룰 수 없어요",
        talk_over: "여기서는 이야기할 수 없어요",
        set: "여기서는 설정할 것이 없어요",
        first_goal: "여기서는 첫 목표를 정할 수 없어요",
        fonts: "여기서는 글꼴을 설치할 수 없어요",
        models: "여기서는 모델을 고를 수 없어요",
    },
    records: Records {
        decided: |id| format!("{id}{} 이미 결정하셨어요", josa::eun(id)),
        newer: |id, newer, title| format!("{id} 대신 새로 제안한 작업이 있어요: {newer} “{title}”"),
        not_offered: |id| {
            format!(
                "{id}{} 대화에서 제안하고 시작을 기다리는 작업이 아니에요",
                josa::eun(id)
            )
        },
        nothing_said: "아무 말씀도 하지 않으셨어요",
        nobody_works: |title| format!("“{title}” 작업은 이제 진행하는 크루가 없어요"),
        not_started: |title| format!("“{title}” 작업은 아직 시작하지 않았어요"),
        has_ended: |title| format!("“{title}” 작업은 끝났어요"),
        too_long: |length, most| {
            format!(
                "{length}자예요. 일하는 크루에게는 한 번에 {most}자까지만 말할 수 \
                           있어요"
            )
        },
        told_enough: |title| {
            format!(
                "“{title}” 작업에 크루가 기억할 수 있는 만큼 이미 말씀하셨어요. \
                              작업을 멈추고, 지금 필요한 내용으로 새로 시작해 주세요"
            )
        },
        no_part: |work| format!("말씀하신 {work}의 세부 작업 중에 시작을 기다리는 것이 없어요"),
        changed_picture: |hash| {
            format!(
                "이미지 {hash}{} 처음과 달라져서 보내지 않았어요",
                josa::i(hash)
            )
        },
        answered: |id| format!("{id}에는 이미 답하셨어요"),
        yes_or_no: |id| {
            format!(
                "{id}에는 승인이나 거절로 답해 주세요. `approve` 또는 `reject`라고 \
                            쓰고, 이유는 `reject: not this week`처럼 콜론 뒤에 적을 수 있어요"
            )
        },
        newer_build: |found, ours| {
            format!(
                "더 새로운 Theseus가 쓴 기록이에요(버전 {found}, 이 Theseus는 \
                              {ours}까지 알아요). Theseus를 업데이트하면 열 수 있어요"
            )
        },
        older_build: |found, ours| {
            format!(
                "더 오래된 Theseus가 쓴 기록이에요(버전 {found}, 이 Theseus는 \
                              {ours}). 그곳에서 Theseus를 한 번 열면 최신 형식으로 바뀌어요"
            )
        },
        held: "다른 프로그램이 파일을 붙잡고 놓지 않아요",
        read_only: "읽기 전용이라 아무것도 기록할 수 없어요",
        full: "디스크가 가득 차서 아무것도 기록할 수 없어요",
        no_file: "파일이 없거나 열 수 없어요",
        busy: "다른 프로세스가 아직 기록을 쓰고 있어요",
        busy_by: |who| {
            format!(
                "다른 프로세스가 아직 기록을 쓰고 있어요({who}{} 열어 두었어요)",
                josa::i(who)
            )
        },
        busy_then: |why| {
            format!(
                "{why}. 디스크가 매우 바쁠 수 있어요. 바뀐 것은 없으니 잠시 뒤에 \
                            다시 시도해 주세요"
            )
        },
        missing: |id| format!("{id}{} 없어요", josa::eun(id)),
        no_change: |id| {
            format!(
                "{id}{} 없어요. 결정을 기다리는 변경은 /proposals에서 볼 수 있어요",
                josa::eun(id)
            )
        },
        no_question: |id| {
            format!(
                "{id}{} 없어요. 답을 기다리는 질문은 Work에서 볼 수 있어요",
                josa::eun(id)
            )
        },
        no_picture: |id| format!("{id}{} 여기에 없어요", josa::eun(id)),
        no_work: |id| {
            format!(
                "{id}{} 없어요. 모든 작업은 Work에서 볼 수 있어요",
                josa::eun(id)
            )
        },
        cannot_use: |why| format!("기록을 쓸 수 없어요: {why}"),
        approved: |id| format!("{id}{} 이미 승인하셨어요", josa::eun(id)),
        rejected: |id| format!("{id}{} 이미 거절하셨어요", josa::eun(id)),
        told_already: "크루에게 이미 전한 말이에요",
    },
    crew: Crew {
        no_frontmatter: "역할 문서는 `---` 프런트매터로 시작해야 해요",
        never_closes: "프런트매터를 닫는 `---`가 없어요",
        frontmatter: |why| format!("프런트매터: {why}"),
        grant_is: |value| {
            format!(
                "grant에는 `all` 또는 호스트 함수 목록을 써야 해요. 지금은 {value}{}",
                josa::ieyo(value)
            )
        },
        grant_names: |name| {
            format!(
                "grant에 적은 `{name}`{} 호스트 함수가 아니에요",
                josa::eun(name)
            )
        },
        needs: |field| format!("새 역할에는 `{field}`{} 필요해요", josa::i(field)),
        needs_prompt: "새 역할에는 프롬프트(문서 본문)가 필요해요",
        reserved: |name| format!("`{name}`{} 크루 역할로 쓸 수 없어요", josa::eun(name)),
        no_work: |voice, call| {
            format!(
                "대화는 직접 작업하지 않으므로 {voice} 역할에는 `{call}`{} 줄 수 \
                          없어요. 그 권한이 있는 역할에 작업을 제안해요",
                josa::eul(call)
            )
        },
        only_voice: |voice, name, call| {
            format!(
                "대화를 맡는 역할은 {voice}뿐이라 {name} 역할에는 `{call}`{} 줄 수 \
                             없어요",
                josa::eul(call)
            )
        },
        no_role: |name, crew| {
            format!(
                "`{name}`{}는 크루 역할은 없어요. 지금 있는 역할: {crew}",
                josa::ira(name)
            )
        },
    },
    git: Git {
        locked: |lock| {
            format!(
                "이 프로젝트에서 다른 git이 작업 중이거나, 도중에 끊긴 git이 {lock} \
                         파일을 남겨 두었어요. 작업 중인 git이 없다면 그 파일을 지워 주세요"
            )
        },
        records_gone: "이 프로젝트의 git 기록(.git 폴더)이 없어요",
        no_room: "디스크가 가득 차서 git이 기록할 수 없어요",
        not_here: |said| format!("git이 여기에 쓸 수 없어요: {said}"),
        nothing_to_write: "커밋할 내용이 없어요",
        not_installed: "git이 설치되어 있지 않아요",
    },
    canon: Canon {
        unknown: |id| format!("{id}{} 없어요", josa::eun(id)),
        not_open: |id| format!("{id}{} 이미 결정이 끝났어요", josa::eun(id)),
        not_approved: |id| format!("{id}{} 승인되지 않았어요", josa::eun(id)),
        self_approval: |id| format!("{id}: 제안한 쪽이 스스로 승인할 수는 없어요"),
        needs_human: |id| {
            format!(
                "{id}: Philosophy와 Vision은 사람이 승인해야만 바꿀 수 \
                              있어요(charter 1조)"
            )
        },
        apart: |id| {
            format!(
                "{id}{} 제안한 쪽이 달라서 나머지와 한 커밋에 넣을 수 없어요",
                josa::eun(id)
            )
        },
        not_markdown: |id| format!("{id}{} 마크다운 파일 경로가 아니에요", josa::eun(id)),
        exists: |id| format!("{id}{} 이미 있어요", josa::eun(id)),
        missing: |id| format!("{id}{}는 페이지는 없어요", josa::ira(id)),
        deprecated: |id| {
            format!(
                "{id}{} 폐기한 페이지이고, 폐기는 되돌릴 수 없어요",
                josa::eun(id)
            )
        },
        sealed: |id| {
            format!(
                "{id}{} 마감한 로그북 페이지라 다시 열 수 없어요",
                josa::eun(id)
            )
        },
        not_draft: |id| {
            format!("{id}: 새 내용은 `status: draft`여야 해요. 확인을 거쳐야 stable이 돼요")
        },
        not_logbook: |id| format!("{id}{} `type: Logbook` 페이지가 아니에요", josa::eun(id)),
        conflict: |id| format!("제안한 뒤에 {id}{} 바뀌었어요", josa::i(id)),
        self_verification: |id| format!("{id}: 쓴 쪽이 스스로 확인할 수는 없어요(charter 4조)"),
        already_verified: |id, by| {
            format!("{id}{} 이미 {by}{} 확인했어요", josa::eun(id), josa::i(by))
        },
        uncommitted: |id| {
            format!("{id}에 커밋하지 않은 변경이 있어요. 커밋한 내용만 확인할 수 있어요")
        },
        dirty: |id| format!("{id}에 커밋하지 않은 변경이 있어요. 먼저 커밋하거나 되돌려 주세요"),
        staged: |id| {
            format!(
                "git에 스테이징된 {id}의 내용이 파일과 달라요. 먼저 커밋하거나 \
                         스테이징을 취소해 주세요"
            )
        },
        meanwhile: |why, id, blob| {
            format!(
                "{why}. 그 사이에 커밋 훅이나 다른 누군가가 {id}{} 덮어썼어요. 그 \
                            내용은 git에 남아 있어요: git cat-file -p {blob}",
                josa::eul(id)
            )
        },
        pen_held: "다른 Theseus가 지금 이 World에 쓰고 있어요",
        no_status: |id| format!("{id}에 확인할 `status: draft`나 `status: stable`이 없어요"),
        breaks: |why| format!("이 변경을 적용하면 World에 오류가 생겨요: {why}"),
        disk_full: "디스크가 가득 찼어요",
        folder_read_only: "World 폴더가 읽기 전용이에요",
        seconds: |n| format!("{n}초"),
        long_minutes: |n| format!("{n}분"),
        slow: |what, limit| {
            format!(
                "git {what}{} {limit}을 넘겨서 멈췄어요. 커밋 훅이 느리거나 무언가를 \
                       기다리고 있을 수 있어요",
                josa::i(what)
            )
        },
        unsigned: |said| {
            format!(
                "git이 커밋에 서명하지 못했어요. 키에 암호가 걸려 있다면 먼저 풀어 \
                           주세요. 터미널에서 아무 서명이나 한 번 하시면 돼요. 여기서는 암호를 \
                           입력할 수 없어요 (git 메시지: {said})"
            )
        },
        terminal: |said| {
            format!(
                "커밋 훅이 터미널에 무언가를 묻거나 쓰려고 했는데, 여기에는 터미널이 \
                           없어요 (git 메시지: {said})"
            )
        },
        no_end: "머리말을 닫는 `---`가 없어요",
        not_text: "UTF-8 텍스트가 아니에요",
        no_purpose: "이 프로젝트가 무엇을 위한 것인지 적은 내용이 없어졌어요",
        cannot_read: "읽을 수 없어요",
        no_form: "`verified`를 이렇게 적은 페이지에는 확인 기록을 덧붙일 수 없어요",
        no_type: |id| format!("{id}: `type`이 없어요"),
        no_target: |id, rel, to| format!("{id}: {rel} -> {to}{}는 페이지가 없어요", josa::ira(to)),
        wordless: |id| format!("{id}: Way에는 `theseus.said`가 있어야 해요"),
        no_link: |id, target| format!("{id}: {target} 링크가 가리키는 파일이 없어요"),
        bad_header: |id, error| format!("{id}: 머리말을 읽을 수 없어요: {error}"),
    },
    dream: Dream {
        begun: "끝난 작업을 지금 돌아볼게요. 배운 점은 로그북에 적어 둘게요.",
        off_already: "돌아보기는 이미 꺼져 있어요.",
        off_ends: "돌아보기를 껐어요. 지금 하던 것은 보고서만 쓰고 마칠게요.",
        off: "돌아보기를 껐어요. 자리를 비우셔도 끝난 작업을 돌아보지 않을게요.",
        on: "돌아보기를 켰어요. 자리를 비우신 동안 끝난 작업을 돌아볼게요.",
        on_already: "돌아보기는 이미 켜져 있어요.",
        not_switched: |why| format!("설정을 저장하지 못했어요: {why}"),
        at_it: "이미 끝난 작업을 돌아보고 있어요",
        work_under_way: "진행 중인 작업이 있어요. 끝나면 돌아볼게요",
        is_off: "돌아보기가 꺼져 있어요",
        nothing_yet: "아직 돌아볼 만큼 끝난 작업이 없어요",
        another_process: "다른 프로세스",
        no_such_model: "그런 모델은 없어요",
        its_model: |why| format!("config.toml의 [dreaming] 모델: {why}"),
        no_role: |role| format!("돌아보기를 맡을 {role} 역할이 없어요"),
        cannot_use: |role, spec, why| {
            format!(
                "{role} 역할이 {spec}{} 쓸 수 없어요: {why}",
                josa::eul(spec)
            )
        },
        no_repository: |dir| format!("{dir}{} git 저장소 안에 있지 않아요", josa::eun(dir)),
        no_exam: |dir| format!("{dir}에 아직 시험 문제가 없어요"),
        bad_exam: |dir, why| format!("{dir}에 변경을 확인할 시험 문제가 없어요: {why}"),
        no_line: |dir, line| {
            format!(
                "{dir}에 {line} 브랜치가 없어서 제 프로그램의 변경을 확인할 수 없어요 \
                          (git branch {line}{} 만들 수 있어요)",
                josa::euro(line)
            )
        },
        no_auditor: "제 프로그램의 변경을 검토할 모델이 없어서, 그 변경은 기다리게 둘게요",
        no_reader: "끝난 작업을 읽을 모델이 없어서 기록만 남겨요",
        no_change: |why| format!("제 프로그램은 바꿔 보지 않아요: {why}"),
        looked_back: |run, tokens| {
            format!(
                "끝난 작업을 돌아봤어요. 배운 점은 로그북에 있어요. ({run}, \
                              {tokens} 사용)"
            )
        },
        stopped_at: |phase| {
            format!(
                "끝난 작업을 돌아보다가 {phase} 단계에서 멈췄어요. 다음에 자리를 \
                             비우시면 거기서부터 이어서 할게요."
            )
        },
        cannot_any_more: |why| {
            format!(
                "끝난 작업을 더 돌아볼 수 없어요. 저를 다시 열어 주시면 다시 \
                                  할 수 있어요: {why}"
            )
        },
        died: "돌아보기가 갑자기 멈췄어요",
        not_done: |why| format!("하지 못했어요: {why}"),
        from_elsewhere: |order, said| format!("다른 창에서 입력하신 /dream {order}: {said}"),
        deaf: |why| format!("다른 창에서 입력하신 /dream을 더는 받지 못해요: {why}"),
        first: |steps| {
            format!(
                "일을 더 시작하기 전에 끝난 작업부터 돌아보려고 해요(지금까지 \
                        {steps}단계). /dream now(또는 theseus dream now)로 바로 돌아보거나, \
                        /dream off로 돌아보기 없이 시작할 수 있어요"
            )
        },
        note: |note| format!("참고: {note}"),
        gave_way: |phase| format!("돌아보다가 {phase} 단계에서 멈췄어요"),
        took_on: |who, said| format!("{who}{} 맡고 있어서 전달했어요: {said}", josa::i(who)),
        not_taken: |who, secs| {
            format!(
                "{who}{} 맡고 있는데 {secs}초 동안 답이 없어요. 다음에 확인할 때 \
                            처리할 거예요",
                josa::i(who)
            )
        },
        nothing_here: "아직 여기서 시작한 일이 없어요",
        told_off: "돌아보기가 꺼져 있어요. /dream on으로 켤 수 있어요.",
        told_on: "돌아보기가 켜져 있어요. 자리를 비우신 동안 끝난 작업을 돌아보고 남겨 둘 만한 \
                  점을 적어 둬요.",
        now: "지금 돌아보고 있어요.",
        called_away: "돌아보다가 중간에 멈췄어요. 다음에 이어서 할게요.",
        next_away: "다음에 자리를 비우시고 진행 중인 작업이 없을 때 돌아볼게요.",
        next_at: |at| {
            format!("다음에는 {at}에 돌아봐요. 새로 한 일이 많으면 더 일찍 할 수도 있어요.")
        },
        looks_after: |who| format!("{who}{} 맡고 있어요.", josa::i(who)),
        last: |at, n| format!("마지막으로 돌아본 것은 {at}이고, 작업 {n}단계를 살펴봤어요."),
        replay: "다시 읽기",
        abstract_: "정리하기",
        rehearse: "연습하기",
        anticipate: "내다보기",
        report: "보고서 쓰기",
        noted: |note| format!("참고: {note}"),
        left_out: |file, why| format!("제외한 파일 {file}: {why}"),
        used_some: |spent| format!("오늘 {spent}토큰을 썼어요"),
        used_of: |spent, cap| format!("오늘 쓸 수 있는 {cap}토큰 중 {spent}토큰을 썼어요"),
        and_cost: |cost, most| format!(". 비용은 한도 ${most:.2} 중 ${cost:.2}예요"),
        and_no_limit: ". 한도는 없어요",
        and_no_more: ". 그래서 오늘은 더 쓰지 않아요",
    },
    helm: Helm {
        task_what: "하고 싶은 일을 이어서 적어 주세요. 예: /task Tidy the notes in docs",
        start_what: "어떤 작업인지 이어서 적어 주세요. 예: /start task/4",
        tell_what: "어떤 작업에 무슨 말을 전할지 적어 주세요. 예: /tell task/4 make it calmer",
        later_what: "어떤 작업인지 이어서 적어 주세요. 예: /later task/4",
        no_budgets: "여기서는 예산을 알 수 없어요",
        first_goal_first: "먼저 첫 목표부터 정해요",
        has_first_goal: "이 프로젝트에는 이미 첫 목표가 있어요. /goal로 목표를 더할 수 있어요",
        i_take_a_goal: "목표를 말씀해 주시면, 필요한 것을 여쭤보고 크루를 보내 작업을 시작해요. \
                        하고 싶은 일을 하나 말씀해 주세요. 거기서부터 시작할게요.",
        turns_on: |why| format!("{why}. /dream on으로 켤 수 있어요"),
        passed_on: |who| format!("{who}{} 맡고 있어서 전달했어요.", josa::i(who)),
        no_dream_here: "여기서는 돌아보기를 바꿀 수 없어요",
        no_dream_known: "여기서는 돌아보기 상태를 알 수 없어요",
        out_already: "이미 크루가 나가 있어요. 준비된 작업은 자리가 나는 대로 이어서 보낼게요.",
        sending: |max| format!("준비된 작업에 크루를 보낼게요. 한 번에 최대 {max}팀까지예요."),
        first_elsewhere: "다른 Theseus가 첫 목표를 작업하고 있어요",
        world_not_written: |why| {
            format!(
                "World를 아직 쓰지 못했어요: {why}. /genesis로 다시 시도할 \
                                    수 있어요"
            )
        },
        no_first_goal: "아직 첫 목표가 없어요. 하고 싶은 일을 말씀해 주세요",
        agree_first: "첫 목표 카드에 아직 동의하지 않으셨어요",
        first_under_way: "첫 목표는 이미 진행 중이에요",
        first_not_started: |why| {
            format!(
                "첫 목표 작업을 시작하지 못했어요: {why}. /genesis로 다시 \
                                    시도할 수 있어요"
            )
        },
        told: "전했어요. 지금 하는 단계를 마치면 들을 거예요.",
        new_begins: |why| format!("{why}. /new로 새 대화를 시작할 수 있어요"),
        asked_finished: "질문했던 일이 끝났어요.",
        asked_failed: |name, why| format!("질문했던 일이 잘되지 않았어요: {name}: {why}"),
        asked_diverged: |id, step| {
            format!(
                "질문했던 일을 이어서 할 수 없어요: {id}의 {step}번째 단계가 \
                                 기록과 달라요"
            )
        },
        nothing_started: "아직 여기서 시작한 일이 없어요. 하고 싶은 일을 말씀해 주세요",
        answering_elsewhere: "다른 Theseus 창에서 답변하고 있어요. 그 창에서 멈춰 주세요",
        starting: "정한 목표를 시작하는 중이에요. 잠시 뒤에 다시 시도해 주세요.",
        new_talk: "새 대화예요. 첫 목표를 말씀해 주세요.",
        not_a_command: |line| {
            format!(
                "{line}{} 없는 명령이에요. /help에서 모든 명령을 볼 수 있어요",
                josa::eun(line)
            )
        },
        not_for_bridge: "여기서 정할 수 있는 일이 아니에요",
        writing_down: "정한 내용을 적고 있어요. 잠시 뒤에 다시 말씀해 주세요.",
        nothing_said: |id| format!("아직 여기서 나눈 말이 없어서 {id}{} 없어요", josa::eun(id)),
        not_start: |work| format!("{work}{} 시작하지 않아요.", josa::eun(work)),
        on_when_free: |work| {
            format!(
                "{work}{} 쉬는 크루가 생기는 대로 이어서 할게요.",
                josa::eun(work)
            )
        },
        starts_now: |work| format!("{work}{} 지금 시작해요.", josa::eul(work)),
        on_without: |work| format!("{work}{} 그것 없이 이어서 할게요.", josa::eun(work)),
        goes_on: |work| format!("{work}{} 이어서 할게요.", josa::eul(work)),
        leaves_it: "질문했던 일은 하지 않을게요.",
        asked_goes_on: "질문했던 일을 이어서 할게요.",
        approved: |comes| format!("승인하셨어요. {comes}"),
        rejected: |comes| format!("거절하셨어요. {comes}"),
        cannot_answer_yet: |why| format!("아직 답변할 수 없어요: {why}"),
        corrected: "정정했어요. 원래 기록은 그대로 두고, 그 옆에 정정 내용을 적었어요.",
        cannot_dream: |why| format!("자리를 비우신 동안 끝난 작업을 돌아볼 수 없어요: {why}"),
        when_crew_back: "다른 크루가 돌아오면 이어서 할게요",
        deep_from_next: |said| format!("{said}. 돌아보기에는 다음에 시작할 때부터 써요"),
        cut_off_closed: |work| {
            format!(
                "지난번 Theseus가 꺼질 때 {work}{} 끊겼어요. 멈춘 곳부터 이어서 \
                                 할게요.",
                josa::i(work)
            )
        },
        cut_off_now: |work| {
            format!(
                "조금 전에 {work}{} 끊겼어요. 멈춘 곳부터 이어서 할게요.",
                josa::i(work)
            )
        },
        many_cut_off_closed: |work| {
            format!(
                "지난번 Theseus가 꺼질 때 {work}{} 끊겼어요. 멈춘 곳부터 \
                                      이어서 할게요.",
                josa::i(work)
            )
        },
        many_cut_off_now: |work| {
            format!(
                "조금 전에 {work}{} 끊겼어요. 멈춘 곳부터 이어서 할게요.",
                josa::i(work)
            )
        },
        no_start: |why| format!("시작하지 못했어요: {why}"),
        no_go_on: |why| format!("이어서 할 수 없었어요: {why}"),
        work_no_start: |work, why| format!("{work}{} 시작하지 못했어요: {why}", josa::eul(work)),
        work_no_go_on: |work, why| {
            format!("{work}{} 이어서 할 수 없었어요: {why}", josa::eul(work))
        },
        plans_first: "먼저 계획을 세워요. 계획한 세부 작업은 직접 시작하실 때까지 기다려요.",
        when_free: "쉬는 크루가 생기는 대로 시작해요.",
        takes_no_pictures: |name| {
            format!(
                "{name}{} 이미지를 읽지 못해서 보내지 않았어요",
                josa::eun(name)
            )
        },
        card_silent: |offer, why| format!("{offer}에 결과를 적지 못했어요: {why}"),
        writing: "World에 쓰고 있어요.",
        no_day: "아직 기록이 없어서 마감할 날짜가 없어요",
        no_git: "마감한 날짜는 git에 저장하는데, 이 프로젝트는 아직 git에 없어요. 프로젝트 \
                 폴더에서 `git init`을 실행하면 돼요",
        stopped_elsewhere: "다른 창에서 모든 작업을 멈추셔서, 이 창은 이제 pilot 모드예요.",
        yolo_cannot: |id, why| format!("yolo에서 {id}{} 시작할 수 없어요: {why}", josa::eul(id)),
    },
    came: Came {
        waits: |work| format!("{work}{} 답변을 기다려요", josa::i(work)),
        done: |work| format!("{work}{} 끝냈어요", josa::eul(work)),
        partly: |work| format!("{work}{} 일부만 끝냈어요", josa::eul(work)),
        stuck: |work| format!("{work}{} 막혔어요", josa::i(work)),
        not_worked_out: |work| format!("{work}{} 잘되지 않았어요", josa::eun(work)),
        ended: |work| format!("{work}{} 끝났어요", josa::i(work)),
        no_report: "보고 없이 끝났어요",
        no_report_error: |error| format!("보고 없이 끝났어요: {error}"),
        no_report_words: |words| format!("보고 없이 끝났어요. 마지막 말: “{words}”"),
        ended_how: |work, how| format!("{work}: {how}"),
        after_turns: |why, n| format!("{why} ({n}턴 진행)"),
        stopped: |work, why| format!("{work}{} 멈췄어요: {why}", josa::i(work)),
        is_stopped: |work| {
            format!(
                "{work}{} 멈췄어요. 그때까지 한 일은 그대로 남아 있어요.",
                josa::eul(work)
            )
        },
        was_stopped: |work| format!("{work}{} 멈췄어요.", josa::i(work)),
        cannot_start: |work, why| format!("{work}{} 시작할 수 없어요: {why}.", josa::eul(work)),
        cannot: |work| format!("{work}{} 시작할 수 없어요.", josa::eul(work)),
        as_you_said: |work| format!("말씀하신 대로 {work}{} 시작하지 않아요.", josa::eun(work)),
        go_ahead: |work| format!("{work}{} 먼저 승인해 주셔야 시작해요.", josa::eun(work)),
        waits_to_start: |work, why| {
            format!("{work}{} 시작을 기다리고 있어요: {why}.", josa::eun(work))
        },
        none_ready: "시작할 준비가 된 작업이 없어요.",
        cut_off: |work, why| {
            format!(
                "{work}{} 끊겼는데 아직 이어서 할 수 없어요: {why}",
                josa::i(work)
            )
        },
        it_cut_off: |why| format!("작업이 끊겼는데 아직 이어서 할 수 없어요: {why}"),
        stopped_goes_on: |work, why, then| {
            format!("{work}{} 멈췄어요: {why}. {then}", josa::i(work))
        },
    },
    crews: Crews {
        when_back: |what| {
            format!(
                "{what}{} 다른 크루가 돌아오면 이어서 할게요",
                josa::eun(what)
            )
        },
        waits_answer: |what| {
            format!(
                "{what}{} /resume가 아니라 답변을 기다리고 있어요",
                josa::eun(what)
            )
        },
        under_way: |what, who| format!("{what}{} 이미 {who}에서 하고 있어요", josa::eun(what)),
        not_started: |what, id| {
            format!(
                "{what}{} 아직 시작하지 않았어요. /start {id}{} 시작할 수 있어요",
                josa::eun(what),
                josa::euro(id)
            )
        },
        replaced: |what| {
            format!(
                "{what}{} 새 카드로 바뀌어서 시작하지 않았어요",
                josa::eun(what)
            )
        },
        not_cut_off: |what| {
            format!(
                "{what}{} 끊긴 것이 아니라 다른 작업을 기다리고 있어요",
                josa::eun(what)
            )
        },
        has_ended: |what, status| format!("{what}{} 끝났어요: {status}", josa::eun(what)),
        nothing_cut_off: "끊긴 작업이 없어서 이어서 할 것도 없어요.",
        is_stopped: "이미 멈춘 작업이에요",
        has_not_started: "아직 시작하지 않은 작업이에요",
        newer_card: "새 카드로 바뀐 작업이에요",
        is_over: "이미 끝난 작업이에요",
        so_already: "이미 그렇게 되어 있어요",
        none_under_way: "진행 중인 작업이 없어요",
        none_cut_off: "끊긴 작업이 없어요",
        tried_again: "이미 다시 시도한 작업이에요",
        is_under_way: "진행 중인 작업이에요",
        is_done: "완료된 작업이에요",
        more: |n| format!("외 {n}개"),
        and: |most, last| format!("{most}, {last}"),
        and_more: |most, n| format!("{most} 외 {n}개"),
        stopped: |what| format!("{what}{} 멈췄어요.", josa::eul(what)),
        stopping: |what| {
            format!(
                "{what}{} 멈추고 있어요. 지금까지 한 일은 그대로 남아 있어요.",
                josa::eul(what)
            )
        },
        with_it: |parts| format!("함께 멈추는 세부 작업: {parts}."),
        pilot_now: "제안한 작업이 저절로 시작되지 않도록 pilot 모드로 바꿨어요.",
        no_work: "진행 중인 작업이 없어요.",
        stopping_all: |what| {
            format!(
                "{what}{} 멈추고 있어요. 지금까지 한 일은 그대로 남아 있어요.",
                josa::eul(what)
            )
        },
        one_waits: |what| {
            format!(
                "{what}{} 아직 시작 전이라, 직접 시작하실 때까지 기다려요.",
                josa::eun(what)
            )
        },
        many_wait: |what| {
            format!(
                "{what}{} 아직 시작 전이라, 직접 시작하실 때까지 기다려요.",
                josa::eun(what)
            )
        },
        going_on: |what| format!("{what}{} 이어서 할게요.", josa::eul(what)),
        scripts: |n| format!("스크립트 {n}개"),
        answering: "기다리던 메시지에 답변할게요.",
        waits_for_answer: |what| format!("{what}{} 답변을 기다리고 있어요.", josa::i(what)),
        wait_for_answer: |what| format!("{what}{} 답변을 기다리고 있어요.", josa::i(what)),
        not_answering: "지금은 답변하고 있지 않아요.",
        stops: |id, title| {
            format!(
                "/stop {id}{} {title}{} 멈출 수 있어요.",
                josa::euro(id),
                josa::eul(title)
            )
        },
    },
    acts: Acts {
        not_on_card: "이제 카드에 없는 선택이에요",
        at_it: |who| format!("{who}{} 이미 처리하고 있어요", josa::i(who)),
        questions_next: "이어서 질문 세 가지를 드렸어요",
        crew_on_it: "크루가 작업을 시작했어요",
        off_already: "이미 꺼져 있어요",
        on_already: "이미 켜져 있어요",
        none_ready: "크루가 할 준비된 작업이 없어요",
        nobody_works: "이제 진행하는 크루가 없어요",
        comes_after: |title| format!("“{title}”{} 먼저 끝나야 해요", josa::i(title)),
        has_started: "이미 시작한 작업이에요",
        has_first_goal: "이미 첫 목표가 있어요",
        is_answered: "이미 답하신 질문이에요",
        no_longer_holds: "이제 지키지 않는 규칙이에요",
        in_it_now: "지금 보고 계신 대화예요",
        empty_logbook: "로그북에 아직 기록이 없어요",
        no_earlier: "이전 대화가 없어요",
    },
    improve: Improve {
        hull_auto: "이제 시험을 통과한 프로그램 변경은 바로 적용할게요. 핵심 규칙은 여전히 \
                    승인을 기다려요.",
        hull_sovereign: "이제 프로그램 변경은 승인해 주셔야 적용해요.",
        waits: "제 프로그램(hull)의 변경은 시험을 통과해도 승인을 기다려요. /improve hull \
                auto로 바로 적용하게 할 수 있어요.",
        applies: "제 프로그램(hull)의 변경은 시험을 통과하면 바로 적용돼요. /improve hull \
                  sovereign으로 승인을 기다리게 할 수 있어요.",
        status: |hull| {
            format!(
                "끝난 작업을 돌아보면서 저를 고쳐 나가요. 모든 변경은 먼저 시험을 \
                         통과해야 해요.\n\n{hull}\n\n제 프롬프트와 작업 방식의 변경은 시험을 \
                         통과하면 바로 적용하고, 결과가 나빠지면 되돌려요. 핵심 규칙(keel)의 \
                         변경은 언제나 승인을 기다려요.\n\n여기서 할 수 있는지는 /dream에서 볼 \
                         수 있어요. 맡기신 작업을 어떻게 하는지는 /autonomy에서 따로 정해요."
            )
        },
    },
    fonts: Fonts {
        apart: "이 터미널에서는 한글 자간이 너무 넓어요.",
        boxes_short: "네모로 보이나요?",
        get_a_font: "글꼴 받기",
        see_boxes: "글자가 네모로 보이나요? 쓰고 계신 컴퓨터에 글꼴이 없어서 그래요.",
        see_boxes_short: "네모로 보이나요?",
        show_how: "방법 보기",
        see_fix: "해결 방법 보기",
        tell_more: "더 알아보기",
        set_it: "한글 자간을 좁히는 설정이에요. 적용할까요?",
        set_button: "적용하기",
        too_wide: "한글 자간이 넓나요?",
        fetching_already: "이미 글꼴을 받고 있어요",
        fetching: "글꼴을 받고 있어요. 하던 일은 계속하셔도 돼요.",
        not_ready: |why, how| {
            format!(
                "글꼴을 준비하지 못했어요: {why}. {how}{} 다시 시도할 수 있어요.",
                josa::euro(how)
            )
        },
        none_here: |why| format!("여기에는 글꼴을 설치하지 않아요: {why}."),
        unknown: "여기서는 글꼴 상태를 알 수 없어요",
        none_here_how: |why| {
            format!(
                "여기에는 글꼴을 설치하지 않아요: {why}. 방법은 /fonts에서 볼 수 \
                                있어요."
            )
        },
        i_am_fetching: "글꼴을 받고 있어요. 끝나면 여기에 알려 드릴게요.",
        korean_fine: "여기서는 한글 자간이 알맞아요.",
        cannot_tell: |why| {
            format!(
                "한글 자간을 확인할 수 없어요: {why}. 해결 방법은 /fonts에서 볼 수 \
                              있어요."
            )
        },
        not_all_back: |why, how| {
            format!(
                "모두 되돌리지는 못했어요: {why}. {how}{} 다시 시도할 수 있어요.",
                josa::euro(how)
            )
        },
        nothing_changed_here: "여기서 한글을 위해 바꾼 설정이 없어요",
        all_here_already: "모든 글자에 이미 글꼴이 있어요",
        not_noted: |why| format!("이 선택을 저장하지 못해서 다음에 다시 여쭤볼게요: {why}"),
        fetching_wait: "이미 글꼴을 받고 있어요. 잠시 뒤에 다시 시도해 주세요",
        not_changed: |why, how| {
            format!(
                "바꾼 것이 없어요: {why}. {how}{} 다시 시도할 수 있어요.",
                josa::euro(how)
            )
        },
        setting: "적용하고 있어요. 끝나면 여기에 알려 드릴게요. 하던 일은 계속하셔도 돼요.",
        korean_and_symbols: "한글과 기호가 네모로 보일 수 있어요.",
        korean_boxes: "한글이 네모로 보일 수 있어요.",
        symbol_boxes: "일부 기호가 네모로 보일 수 있어요.",
        cannot_set: |why| format!("제가 설정할 수는 없어요: {why}."),
        tells_again: |said| format!("{said} /fonts에서 다시 볼 수 있어요."),
        told: |said| format!("글꼴: {said}"),
        too_long: |host| format!("{host}{} 너무 오래 답하지 않아요", josa::i(host)),
        not_reached: |host| format!("{host}에 연결할 수 없어요"),
        not_there: |host, status| format!("{host}에 파일이 없어요 ({status})"),
        other_file: "받은 파일이 원래 글꼴과 달라서 지웠어요",
        all_here: "제가 쓰는 모든 글자에 이미 글꼴이 있어요.",
        nowhere: "글꼴을 넣을 홈 폴더가 없어요",
        in_folder: "이미 글꼴 폴더에 들어 있어요.",
        not_looked_for: |dir| {
            format!(
                "글꼴을 {dir}에 넣었는데, 이 컴퓨터는 그 폴더에서 글꼴을 찾지 \
                                 않아요"
            )
        },
        disk_full: "디스크가 가득 찼어요",
        not_writable: |at| format!("{at}에 쓸 수 없어요"),
        no_home: "홈 폴더가 없어요",
        unnoted: "설치했다는 기록은 남기지 못했어요.",
        added: |fonts, terminal| {
            format!(
                "{fonts}{} 추가했어요. {terminal}{} 껐다가 다시 켜면 보여요.",
                josa::eul(fonts),
                josa::eul(terminal)
            )
        },
        your_terminal: "터미널",
        last: |names, date, by, file| {
            format!(
                "{date}에 {by}{} {names}{} 추가했어요. 출처는 {file}에 있어요.",
                josa::euro(by),
                josa::eul(names)
            )
        },
        and: |most, last| format!("{most}, {last}"),
        mac_untold: "macOS는 글꼴에 어떤 글자가 있는지 알려 주지 않아요",
        no_fontconfig: "프로그램이 글꼴을 찾을 때 쓰는 fontconfig가 설치되어 있지 않아요",
        over_ssh: |d2, cascadia| {
            format!(
                "SSH로 접속하면 글자는 쓰고 계신 컴퓨터가 그려요. {d2}{} {cascadia}{} \
                           그 컴퓨터에 설치해야 해요",
                josa::wa(d2),
                josa::eun(cascadia)
            )
        },
        in_wsl: |d2, cascadia| {
            format!(
                "WSL에서는 Windows가 글자를 그려요. {d2}{} {cascadia}{} Windows에 \
                         설치해야 해요",
                josa::wa(d2),
                josa::eun(cascadia)
            )
        },
        in_container: |d2, cascadia| {
            format!(
                "컨테이너에서는 바깥 컴퓨터가 글자를 그려요. {d2}{} {cascadia}{} \
                               그 컴퓨터에 설치해야 해요",
                josa::wa(d2),
                josa::eun(cascadia)
            )
        },
        console: "텍스트 콘솔은 자체 글자 몇 개만 그릴 수 있어요",
        no_sudo: "글꼴은 개인 폴더에 들어가요. sudo 없이 `theseus fonts install`을 실행해 주세요",
        every_one: "한글을 포함해 제가 쓰는 모든 글자에 글꼴이 있어요.",
        still_wrong: |terminal| {
            format!(
                "그래도 이상하게 보이는 글자가 있으면 {terminal}의 글꼴을 바꿔 \
                              주세요:"
            )
        },
        draws_itself: |terminal| format!("{terminal}{} 직접 그려요", josa::i(terminal)),
        here: "있음",
        missing: "없음",
        some_missing: |n, signs| format!("{n}개 없음: {signs}"),
        head: "제가 쓰는 글자와 글꼴 상태:",
        row_korean: |has| format!("\x20 한글          {has}"),
        row_signs: |has| format!("\x20 기호          {has}"),
        row_lines: |has| format!("\x20 선과 블록     {has}"),
        row_dots: |has| format!("\x20 배 그림의 점  {has}"),
        adds: |how, fonts| {
            format!(
                "{how}{} {fonts}{} 추가할 수 있어요.",
                josa::euro(how),
                josa::eul(fonts)
            )
        },
        adds_to: |how, fonts, dir| {
            format!(
                "{how}{} {fonts}{} 개인 글꼴 폴더 {dir}에 추가할 수 있어요.",
                josa::euro(how),
                josa::eul(fonts)
            )
        },
        untold: |why| format!("모든 글자에 글꼴이 있는지 확인할 수 없어요: {why}."),
        macs_have: |how| format!("Mac에는 대부분 모두 있어요. 글자가 네모로 보이면: {how}"),
        install_there: "글자 대신 네모가 보이면 그 컴퓨터에 이 글꼴을 설치해 주세요:",
        with_theseus: "그 컴퓨터에도 Theseus가 있다면 `theseus fonts install`로 설치할 수 있어요.",
        once_it_is: |how| format!("해결한 뒤에: {how}"),
        then_set: |terminal| format!("그다음 필요하면 {terminal}의 글꼴을 바꿔 주세요:"),
        by_hand: |terminal| format!("직접 하시려면 {terminal}의 글꼴을 D2Coding으로 바꾸면 돼요."),
        by_hand_at: |terminal, page| {
            format!(
                "직접 하시려면 {terminal}의 글꼴을 D2Coding으로 바꾸면 돼요. 받는 \
                             곳: {page}"
            )
        },
        korean_fine_back: |undo| {
            format!(
                "여기서는 한글 자간이 알맞아요. {undo}{} 제가 바꾼 설정을 \
                                   되돌릴 수 있어요.",
                josa::euro(undo)
            )
        },
        can_mend: |set| {
            format!(
                "제가 고칠 수 있어요. {set}{} 바뀔 내용을 먼저 볼 수 있어요.",
                josa::euro(set)
            )
        },
        korean_untold: |why| format!("한글 자간을 확인할 수 없어요: {why}."),
        see_gap: "글자마다 옆이 벌어져 보이면:",
        set_already: |terminal, korean| {
            format!(
                "{terminal}에 한글 글꼴이 {korean}{} 정해져 있어요. 그 설정을 지워 \
                              주시면 알맞은 글꼴을 설정할 수 있어요",
                josa::euro(korean)
            )
        },
        cannot_write_down: |font| {
            format!("{font}{}는 이름은 설정에 적을 수 없어요", josa::ira(font))
        },
        ghostty_order: "Ghostty 글꼴이 설정에서 불러오는 다른 파일에 정해져 있어서, 제가 쓰는 \
                        줄이 그보다 먼저 읽혀요",
        not_made: "D2Coding으로 글꼴을 만들지 못했어요",
        taken_back: |terminal| {
            format!(
                "{terminal}{} 만든 글꼴로 한글을 그리지 않아서 되돌렸어요",
                josa::i(terminal)
            )
        },
        nothing_to_take_back: "되돌릴 것이 없어요. 한글은 터미널이 원래 그리는 대로예요.",
        no_place: "설정을 둘 곳이 없어요",
        last_missing: |at| format!("{at}에서 제가 쓴 마지막 줄을 찾을 수 없어요. 직접 지워 주세요"),
        step_font: |font| {
            format!(
                "1. “{font}” 글꼴 만들기: 글자 폭이 두 칸에 꼭 맞는 \
                            D2Coding이에요. 개인 글꼴 폴더에 넣고, 만드는 데 8.5 MB를 받아요."
            )
        },
        step_file: |file, terminal| {
            format!(
                "2. {file} 파일 추가하기: {terminal}만 읽는 파일이고, {terminal} \
                            설정은 그대로예요:"
            )
        },
        step_lines: |file| {
            format!("2. {file} 끝에 아래 내용 추가하기. 지금 파일은 따로 복사해 둬요:")
        },
        step_lines_through: |file, real| {
            format!(
                "2. {file}(실제 파일은 {real}) 끝에 아래 내용 추가하기. \
                                     지금 파일은 따로 복사해 둬요:"
            )
        },
        latin_stay: |font, undo| {
            format!(
                "영문은 그대로 {font}{} 보이고, 한글은 조금 커져요. {undo}{} 모두 \
                             되돌릴 수 있어요.",
                josa::euro(font),
                josa::euro(undo)
            )
        },
        korean_set: |terminal| {
            format!(
                "{terminal}의 한글 자간을 맞췄어요. {terminal}{} 껐다가 다시 켜면 \
                             보여요.",
                josa::eul(terminal)
            )
        },
        korean_back: "한글을 원래대로 되돌렸어요. 터미널을 껐다가 다시 켜면 보여요.",
        mac_fonts: "macOS는 어떤 글꼴을 쓰는지 알려 주지 않아요",
        which_terminal: "이 터미널이 무엇인지 알 수 없어요",
        cannot_read_settings: |terminal| format!("{terminal}의 설정은 읽을 수 없어요"),
        name_one: |terminal| {
            format!(
                "{terminal}{} 내장 글꼴을 쓰고 있어요. 먼저 설정에서 글꼴을 정해 주세요",
                josa::i(terminal)
            )
        },
        no_such_font: |font| format!("{font}{}는 글꼴이 여기에 없어요", josa::ira(font)),
        width_unknown: |font| format!("{font} 글자의 폭을 알 수 없어요"),
        no_korean: "한글이 있는 글꼴이 없어요",
        too_far_apart: |terminal, korean, share, main| {
            format!(
                "{terminal}에서 한글 자간이 너무 넓어요. 한 글자가 두 칸을 \
                                차지하는데, {korean} 글자는 {main} 두 칸의 {share:.0}%만 \
                                채워요."
            )
        },
        cannot_read: |file| format!("{file}{} 읽을 수 없어요", josa::eul(file)),
        includes: |file, value| {
            format!(
                "{file}{} {value}{} 불러와요",
                josa::i(file),
                josa::eul(value)
            )
        },
        uses: |file, key| format!("{file}{} {key}{} 써요", josa::i(file), josa::eul(key)),
        font_set_as: |value| format!("글꼴이 {value}{} 정해져 있어요", josa::euro(value)),
        last_line: |names, date, file| {
            format!(
                "{date}에 첫 화면에서 고르신 대로 {names}{} 추가했어요. 출처는 \
                            {file}에 있어요.",
                josa::eul(names)
            )
        },
        mac_mute: "macOS는 글꼴에 어떤 글자가 있는지 알려 주지 않아요",
    },
    scribe: Scribe {
        not_a_change: |said| format!("“{said}”{} 변경 번호가 아니에요", josa::eun(said)),
        nothing_proposed: "아직 제안된 변경이 없어요",
        approve_bare: "승인하면 적힌 그대로 반영해요. 고치고 싶으시면 이유와 함께 거절해 주세요",
        say_which: "승인하시려면 approve, 거절하시려면 reject와 이유를 적어 주세요",
        too_old: |id, target| {
            format!(
                "{id}{} 승인할 수 없어요. 바꾸기 전 내용을 저장해 두기 전에 나온 \
                          제안이라, 그 뒤에 {target}{} 바뀌었는지 알 수 없어요. 거절한 뒤 다시 \
                          제안을 받아 주세요",
                josa::eun(id),
                josa::i(target)
            )
        },
        being_written: |id, who| {
            format!(
                "{who}{} {id}{} World에 쓰고 있어요",
                josa::i(who),
                josa::eul(id)
            )
        },
        odd_header: |id| format!("{id}의 머리말이 특이하게 쓰여 있어서 목표 상태만 바꿀 수 없어요"),
        no_rule_picked: |offer| format!("{offer}에서 고르신 규칙이 없어요"),
        no_rule: |id| format!("{id}{} 지키는 규칙이 아니에요", josa::eun(id)),
        try_that_first: |id| {
            format!(
                "{id}에 승인하신 변경을 아직 쓰지 못했어요. 그 변경부터 다시 \
                                 시도해 주세요"
            )
        },
        nobody_decided: "직접 정하신 페이지가 아니에요",
        not_written_down: "규칙을 적지 못했어요. 어떤 규칙인지 다시 말씀해 주세요",
        no_world: |dir| format!("{dir}에 World가 없어요"),
        not_decided: "아직 결정하지 않은 변경이에요",
        still_draft: |why| {
            format!(
                "초안으로 적었지만, 직접 결정하신 내용이라고 표시하지 못했어요: \
                              {why}"
            )
        },
        altered: |files| {
            format!(
                "승인하신 원문과 조금 달라요. git 훅이나 필터가 저장하는 도중에 \
                          {files}{} 바꿨으니, 지금 내용을 확인해 주세요",
                josa::eul(files)
            )
        },
        adrift: "지금은 브랜치가 아니라 커밋 하나를 체크아웃한 상태라, 방금 커밋한 내용이 어느 \
                 브랜치에도 없어요. `git switch -c <name>`으로 이 커밋에서 브랜치를 만들 수 \
                 있어요",
        no_purpose: "이 프로젝트의 목적이 아직 적혀 있지 않아서 연결할 곳이 없어요",
        old_changed: "바꾸려던 원래 규칙이 그 뒤에 달라졌어요. 어떤 규칙을 지킬지 다시 말씀해 \
                      주세요",
        no_rule_now: |id| format!("{id}에 이제 규칙이 적혀 있지 않아요"),
        changed: |id| {
            format!(
                "여쭤본 뒤에 {id}{} 바뀌어서 아무것도 하지 않았어요",
                josa::i(id)
            )
        },
        not_a_goal: |id| format!("{id}{} 목표가 아니에요", josa::eun(id)),
        dropped_for_good: "완전히 그만둔 목표예요. 새 목표로 다시 세워 주세요",
        under_way: "이미 진행 중인 목표예요",
        reached: "이미 달성한 목표예요",
        is_dropped: "이미 그만둔 목표예요",
        will_write: |target| format!("{target}의 변경을 승인하셨어요. World에 쓰고 있어요."),
        is_rejected: |target| format!("{target}의 변경을 거절하셨어요. 바뀐 것은 없어요"),
        found_first: |said| {
            format!(
                "{said}. 페이지에 커밋하지 않은 내용이 있어서, 그 내용을 먼저 \
                              git에 그대로 저장했어요"
            )
        },
        and: |most, last| format!("{most}, {last}"),
        restored: |to| {
            format!(
                "페이지를 직접 정하신 내용으로 되돌렸어요{to}. 규칙은 그동안에도 \
                           그대로 지켰어요"
            )
        },
        dropped: |to| format!("규칙을 없앴어요{to}. 진행 중인 작업은 계속 이 규칙을 따라요"),
        kept: |to| format!("규칙을 저장했어요{to}. 지금부터 시작하는 작업은 이 규칙을 지켜요"),
        to_branch: |branch| format!("\x20({branch} 브랜치에 커밋)"),
        to_none: "\x20(커밋했지만 브랜치에는 없음)",
        goal_set: |page| {
            format!(
                "목표를 세웠어요. 이제부터 이 목표를 위해 작업할 수 있어요. {page}에 \
                           적었어요"
            )
        },
        goal_reached: |page| format!("목표를 달성한 것으로 표시했어요. {page}에 적었어요"),
        goal_dropped: |page| format!("목표를 그만뒀어요. {page}에 적었어요"),
        goal_reopened: |page| format!("목표를 다시 시작했어요. {page}에 적었어요"),
        applied: |page| {
            format!(
                "변경을 승인하셨고, {page}{} World에 반영했어요",
                josa::eul(page)
            )
        },
        refused: |page, why| {
            format!(
                "{page}의 변경을 반영하지 못했어요: {why}. 바뀐 것은 없고, 이 제안은 \
                          닫았어요. 여전히 필요하시면 다시 요청해 주세요"
            )
        },
        halted: |page, why| {
            format!(
                "{page}의 변경을 승인하셨지만 아직 World에 반영하지 못했어요: {why}. \
                         해결되는 대로 반영할게요"
            )
        },
        failed: |page, why| {
            format!(
                "{page}의 변경을 승인하셨지만 아직 World에 반영하지 못했어요: {why}. \
                         다시 시도하시도록 그대로 남겨 뒀어요"
            )
        },
        not_in_logbook: |said, why| format!("{said}. 로그북에는 아직 적지 못했어요: {why}"),
        no_day: |day| {
            format!(
                "“{day}”{} 날짜가 아니에요. 2027-01-31처럼 적어 주세요",
                josa::eun(day)
            )
        },
        goal_length: |most| format!("목표는 1자에서 {most}자까지 적을 수 있어요"),
    },
    speech: Speech {
        set_to: |lang| {
            format!("이제 버튼과 안내를 {lang}로 보여 드려요. 대화는 어떤 언어로 하셔도 돼요.")
        },
        follows: "이제 버튼과 안내를 쓰시는 언어에 맞춰요.",
        not_saved: |said, why| {
            format!("{said} 저장하지 못해서 Theseus를 닫을 때까지만 유지돼요: {why}")
        },
        is: |lang| format!("지금 버튼과 안내는 {lang}예요."),
        because_set: "직접 정하신 언어예요.",
        because_words: "쓰시는 언어를 따라요. 아직 쓰신 말이 없으면 이 컴퓨터의 언어를 따라요.",
        how: "/language ko나 /language en으로 정하고, /language auto로 쓰시는 언어를 따르게 할 \
              수 있어요. 말로 하셔도 돼요.",
        kept_in: |file| format!("{file}의 `[bridge]` 아래 `language`에 저장돼요."),
        no_config: "이 시스템에는 설정을 둘 폴더가 없어요",
        not_a_table: |file| format!("{file}: `bridge`가 테이블이 아니에요"),
        cannot_edit: |file, why| {
            format!(
                "{file}{} 읽을 수 없어서 바꾸지 않았어요: {why}",
                josa::eul(file)
            )
        },
        english: "영어",
        korean: "한국어",
    },
    connect: Connect {
        no_key: "키 없음",
        not_signed_in: "로그인하지 않음",
        needs: |what| format!("{what} 필요"),
        sign_in_again: "다시 로그인해야 함",
        store_unreadable: "auth.json을 읽을 수 없음",
        file_unreadable: "models.toml을 읽을 수 없음",
        no_model: "모델 없음",
        unknown_model: "모르는 모델",
        none_yet: "아직 연결된 모델이 없어요. /models에서 연결할 수 있어요",
        connects: |why| format!("{why}. /models에서 연결할 수 있어요"),
        names_none: |alias| format!("`{alias}`에 아직 정한 모델이 없어요"),
        no_such: |name| format!("`{name}`{}는 모델이 없어요", josa::ira(name)),
        is_and: |name, model, why| format!("`{name}`{} {model}인데, {why}", josa::eun(name)),
        has_no_key: |name| format!("{name}의 키가 없어요"),
        is_not_signed_in: |name| format!("{name}에 로그인하지 않았어요"),
        it_needs: |name, what| format!("{name}{} 쓰려면 {what} 값이 필요해요", josa::eul(name)),
        new_sign_in: |name, why| format!("{name}에 다시 로그인해야 해요: {why}"),
        no_alias: |alias| {
            format!(
                "“{alias}”{} 별칭으로 쓸 수 없는 이름이에요",
                josa::eun(alias)
            )
        },
        no_place: "홈 폴더가 없어요. --catalog <file>로 파일을 정해 주세요",
        no_provider: |id| {
            format!(
                "`{id}`{}는 제공자가 없어요. `theseus login`으로 목록을 볼 수 있어요",
                josa::ira(id)
            )
        },
        cannot_edit: "models.toml을 고칠 수 없어요",
        no_table: "models.toml의 `aliases`가 테이블이 아니에요",
        alias_is: |alias, model| format!("{alias}에 {model}{} 연결했어요", josa::eul(model)),
        both_jobs: |model, alias, others| {
            format!(
                "{model}{} {alias}{} {others}{} 모두 맡아요 · /models에서 각각 바꿀 \
                            수 있어요",
                josa::i(model),
                josa::wa(alias),
                josa::eul(others)
            )
        },
        running: "준비됨 · 이 컴퓨터에서 실행 중",
        not_running: "이 컴퓨터에서 실행 중이 아님",
        looking: "찾고 있어요…",
        ready: |source| format!("준비됨 · {source}"),
    },
    role: Role {
        read: "파일 읽기",
        change: "파일 고치기",
        run: "명령 실행",
        suggest: "기억할 내용 제안",
        offer: "새 작업 제안",
        ask: |who| format!("{who}에게 질문"),
        ask_you: "직접 여쭤보기",
        only_reads: "Theseus가 아는 내용 읽기만",
        may: |what| format!("하는 일: {what}"),
        on: |models| format!("모델: {models}"),
        or_else: ", 안 되면\x20",
        one_in_full: "/crew scout처럼 이름을 붙이면 그 역할을 자세히 볼 수 있어요.",
        l_may: "하는 일",
        l_models: "모델",
        l_grant: "권한",
        l_turns: "턴",
        at_most: |n| format!("최대 {n}번"),
        no_limit: "한도 없음",
        l_keywords: "키워드",
        l_reviews: "검토",
        alone: "독립적으로: 검토하는 작업을 한 제공자의 모델은 쓰지 않아요",
        l_defined: "정의",
        then: ", 그다음\x20",
        auditor: "끝난 작업을 새로운 눈으로 확인해요. 읽고, 테스트를 돌려 보고, 원칙에 맞는지 \
                  따져요.",
        cartographer: "Theseus가 아는 내용을 정리해요. 종류에 이름을 붙이고, 겹치거나 어긋나는 \
                       내용을 바로잡자고 제안해요.",
        crew: "역할을 정하지 않은 작업을 맡아요. 모든 기능을 쓸 수 있어요.",
        herald: "보고를 맡아요. 한 일과 알게 된 것을 요약하고, 내용마다 어디서 나왔는지 밝혀요.",
        logician: "설계를 증명해요. TLA+로 적어 확인하고, 무엇이 잘못되는지 설명해요.",
        navigator: "계획을 세워요. 작업을 세부 작업으로 나누고, 맡을 역할과 순서를 정해요.",
        scout: "파일과 Theseus가 아는 내용에서 찾아봐요. 아무것도 바꾸지 않고, 결과로 보고서를 \
                써요.",
        shipwright: "만드는 일을 해요. 코드와 문서 같은 파일을 쓰고, 제대로 되는지 돌려 봐요.",
        theseus: "대화를 맡아요. 프로젝트와 거기에 대해 아는 내용을 읽고 작업을 제안해요. 직접 \
                  작업하지는 않아요.",
    },
    lineage: Lineage {
        retired: "폐기됨",
        restores: |version| format!("v{version}{} 되돌림", josa::eul(version)),
        commit: |id| format!("커밋 {id}"),
        seed: "처음부터 있던 부분",
        rollback: |id, title, why| format!("{id} “{title}” 되돌림: {why}"),
        regressed: |post, baseline| {
            format!(
                "실제 실행의 성공률이 {baseline}에서 {post}{} 바뀌었어요",
                josa::euro(post)
            )
        },
        just_regressed: "결과가 나빠짐",
        expected: "기대",
        author: "작성",
        gate: "관문",
        no_gate: "거치지 않음",
        approved: "승인",
        approved_in: |petition| format!("{petition}에서 직접"),
        practice: "연습",
        no_practice: "없음",
        motive: "계기",
        canary_clean: "유출 검사 통과",
        canary_leaked: "시험 문제 유출",
        exam: |now, before, by| format!("시험 {now} (기준 {before}, {by})"),
        exam_is: |verdict| format!("시험 {verdict}"),
        tests_are: |verdict| format!("테스트 {verdict}"),
        tlc_is: |verdict| format!("TLC {verdict}"),
        auditor: |model, verdict| format!("감사 {model} {verdict}"),
        passed: "통과",
        failed: "실패",
        agreed: "승인",
        objected: "반대",
        gates_pending: "제안됨, 관문을 거치지 않음",
        gates_failed: "제안됨, 관문 통과 실패",
        gates_passed: "제안됨, 관문 통과",
        gates_approved: |petition| format!("제안됨, 관문 통과, {petition}에서 승인"),
        at_gate: "관문에서 거절됨",
        quarantined: "격리됨: 시험 문제가 새어 들어갔어요",
        declined: |petition| format!("{petition}에서 직접 거절"),
        applied: |version, mode, health| {
            format!("v{version}{} 적용 · {mode} · {health}", josa::euro(version))
        },
        watching: "지켜보는 중",
        kept: "이상 없음",
        unwell: "결과가 나빠짐",
        rolled_back: |version| format!("v{version} 되돌림"),
        to: |version| format!(", v{version}{}", josa::euro(version)),
        by_itself: ", 자동으로",
        by_you: |petition| format!(", {petition}에서 직접"),
        dreamt: |run, from, until, call, source| {
            format!("돌아보기 {run}에서 제안 ({from} ~ {until}, {call}), 근거 {source}")
        },
        not_dreamt: "돌아보기 기록 밖에서 제안",
        never_rehearsed: "연습한 적 없음",
        rehearsed: |n| format!("돌아보기에서 {n}번 연습:"),
        no_rehearsal: "연습 기록 없음",
        on: |what| format!("· {what}"),
        real: |failure| format!("실제 실패 {failure}"),
        fantasy: |id, what, anchor| format!("상상 {id} ({what}), 바탕 {anchor}"),
        no_fantasy: |id| format!("상상 {id}, 기록 없음"),
        motivated: |n| format!("계기가 된 실제 실행 {n}개:"),
        of_task: |run, task, title| format!("{task} “{title}”의 {run}"),
        reported: |status, summary| format!("보고 {status}: {summary}"),
        returned: "결과를 돌려줌",
        threw: |name, message| format!("오류 {name}: {message}"),
        diverged: |seq| format!("#{seq}에서 기록과 달라짐"),
        parked: "보류됨",
        none_yet: |plank| {
            format!(
                "{plank}{}는 부분이 없어요. 아직 개선한 기록이 없어요",
                josa::ira(plank)
            )
        },
        no_such: |plank| format!("{plank}{}는 부분이 없어요", josa::ira(plank)),
        no_records: "아직 기록이 없어요",
    },
    log: Log {
        night: "야간 당직 ☾",
        day: "주간 당직",
        corrects: |entry| format!("정정 ↑{entry} —\x20"),
        empty: "(로그북이 비어 있어요)",
        nothing: |date| format!("{date}의 로그북 기록이 없어서 마감할 것이 없어요"),
        sealed: |n, place, commit| {
            format!(
                "로그북의 하루를 마감하고 기록 {n}개를 {place}에 저장했어요. 커밋 \
                         {commit}"
            )
        },
    },
    went: Went {
        went_with: "함께 보낸 말",
        from: "원본",
        clipboard: "클립보드",
        sent_as: "보낸 형태",
        anew: "새로 저장해서 보냈어요. 찍은 곳과 시각 등 파일의 다른 정보는 보내지 않았어요",
        nobody: "아무에게도 보내지 않았어요",
        sent_to: "받은 모델",
        kept_from: "보내지 않은 모델",
        bytes: |size| format!("{size}바이트"),
    },
    os: Os {
        not_found: "그런 파일이나 폴더가 없어요",
        denied: "권한이 없어요",
        exists: "이미 있어요",
        full: "디스크가 가득 찼어요",
        read_only: "읽기 전용이라 쓸 수 없어요",
        is_folder: "파일이 아니라 폴더예요",
        no_folder: "폴더가 아니라 파일이에요",
        is_ledger: |db| {
            format!(
                "제 기록이 담긴 파일이라 SQLite로만 열 수 있어요. 기록을 보려면 \
                            셸에서 `theseus --db '{db}' log`나 `theseus --db '{db}' why \
                            <ref>`를 실행해 주세요"
            )
        },
    },
    before_yolo: BeforeYolo {
        no_room: "전체를 보여 드릴 자리가 없어요 · 창을 키워 주세요",
        pick_first: "먼저 ← → 로 골라 주세요",
        enter_picks: |button| {
            format!(
                "Enter를 누르면 “{button}”{} 골라요 · Esc는 그대로 두기",
                josa::eul(button)
            )
        },
        stay_in: |mode| format!("{mode} 그대로"),
        on_to: |mode| format!("{mode}{}", josa::euro(mode)),
    },
    behind: Behind {
        say_which: "어떤 작업인지 적어 주세요 (예: /talk task/4)",
        no_such_work: |id| format!("{id}{}는 작업이 없어요", josa::ira(id)),
        nothing_yet: "아직 기록이 없어요",
        unread: "읽지 못했어요. 다시 시도해 주세요",
        rest_unread: "나머지를 읽지 못했어요. 다시 시도해 주세요",
        no_talk: "대화에서 제안한 작업이 아니라서 보여 드릴 대화가 없어요",
        offered_here: "여기서 작업을 제안했어요",
        offered_then_later: "여기서 작업을 제안했어요. 아래는 그 뒤에 나눈 이야기예요",
        title: |work| format!("“{work}” 작업이 시작된 대화"),
        from: |at, words| format!("{at}에 하신 말: “{words}”"),
        open_it: "시작된 대화 보기",
        from_talk: |at, words| format!("시작된 대화 · {at}: “{words}”"),
        passed_on: "대화에서 전한 말",
        passed_on_to_all: |work| format!("“{work}” 전체에 대화에서 전한 말"),
    },
    limit: Limit {
        page: |page| format!("World의 {page}(`turns`)"),
        config: "설정 파일(`[budget]`의 `run.turns`)",
    },
    reason: Reason {
        goal_set: "직접 정하신 목표예요.",
        goal_reached: "이 목표를 이뤘다고 하셨어요.",
        goal_dropped: "이 목표를 그만두기로 하셨어요.",
        goal_reopened: "이 목표를 다시 시작하기로 하셨어요.",
        rule_kept: |pick| format!("앞으로 작업이 이 규칙을 지키게 하기로 하셨어요({pick})."),
        rule_dropped: "이 규칙을 없애기로 하셨어요.",
        voyage: |work, goal| {
            format!(
                "“{work}” 작업을 시작했어요. “{goal}”{} 위한 작업인데, 이 작업에 \
                         맞는 더 가까운 목표가 아직 없어서 하나 제안해요.",
                josa::eul(goal)
            )
        },
        seen_once: |what, dream| format!("{what}: 작업 기록 1개에서 봤어요(돌아보기 {dream})."),
        seen: |what, count, dream| {
            format!("{what}: 작업 기록 {count}개에서 봤어요(돌아보기 {dream}).")
        },
        call_failed: |name, error| format!("`{name}` 실패: {error}"),
        threw: |error| format!("스크립트 오류: {error}"),
        diverged: "다시 실행했을 때 기록과 달라진 작업",
        reported: |status| format!("크루가 보고한 결과: {status}"),
        declined: "거절된 요청",
        lessons: "되풀이된 오류에서 얻은 교훈",
    },
    night: Night {
        asleep: |n| format!("끝난 작업을 돌아보기 시작했어요. 살펴볼 기록은 {n}개예요."),
        nothing_kept: |phase, what| format!("{phase}: {what}. 이 단계에서 남긴 것은 없어요."),
        gave_way_alone: |phase| format!("{phase} 단계가 이유 없이 멈췄어요"),
        phase_failed: |phase, why| format!("{phase} 단계에 실패했어요: {why}"),
        did_not_run: |phase| format!("{phase} 단계를 하지 못했어요"),
        last_night: |from, to, spent| format!("지난 돌아보기(UTC {from}–{to}): {spent}."),
        spent_of: |spent, cap, percent| {
            format!("한도 {cap}토큰 중 {spent}토큰을 썼어요({percent:.1}%)")
        },
        spent: |spent| format!("{spent}토큰을 썼고, 정해 둔 한도는 없어요"),
        gave_way: |times| format!("도중에 자리를 비켰다가 멈춘 곳부터 이어서 했어요: {times}."),
        to_captain: |phase, time| format!("UTC {time} {phase} 단계에서 말씀을 들으려고"),
        to_crew: |phase, time| format!("UTC {time} {phase} 단계에서 크루가 일하도록"),
        cut_off: |what| format!("끝까지 하지 못한 일: {what}."),
        cut_budget: "한도 부족",
        cut_off_by: "돌아보기를 끔",
        cut_refused: "받아들이지 않음",
        cut_failed: "실패",
        woke: |time| {
            format!(
                "UTC {time}에 돌아보기를 마쳤어요. 준비한 것은 진행 중인 작업이 없을 때 \
                       적용해요."
            )
        },
        digested: |n, observations, risks| {
            format!(
                "작업 기록 {n}개를 돌아보고, 관찰 {observations}건과 위험 {risks}건을 \
                           World에 더하자고 제안했어요."
            )
        },
        deferred: |what, n, why| format!("{what}(기록 {n}개): 다음 돌아보기로 미뤘어요. {why}"),
        no_budget_to_read: "남은 한도로는 읽을 수 없었어요",
        model_failed: |why| format!("모델이 답하지 못했어요: {why}"),
        canon_refused: |what, why| format!("{what}: World에 더할 수 없는 제안이었어요: {why}"),
        no_habit: |times, scripts| {
            format!("습관: 성공한 스크립트 {scripts}개 중에 {times}번 되풀이된 것은 없어요.")
        },
        habits: |n, names, scripts| {
            format!(
                "습관: 성공한 스크립트 {scripts}개에서 절차로 만들 만한 것을 {n}개 \
                         찾았어요({names})."
            )
        },
        no_rehearser: "연습: 연습을 맡을 역할이 없어서 건너뛰었어요.",
        nothing_next: "내다보기: 다음에 바로 시작할 수 있는 작업이 없어요.",
        briefed_one: |task| format!("내다보기: {task} 작업에 필요한 내용을 미리 모아 두었어요."),
        briefed: |n, tasks| {
            format!("내다보기: 작업 {n}개에 필요한 내용을 미리 모아 두었어요({tasks}).")
        },
        not_admitted_of: |n, most| {
            format!(
                "연습 문제 {n}개를 쓰지 못했어요: 문제에 쓸 수 있는 \
                                  {most}토큰을 다 썼어요"
            )
        },
        not_admitted: |n| {
            format!(
                "연습 문제 {n}개를 쓰지 못했어요: 문제에 쓸 수 있는 토큰을 다 \
                               썼어요"
            )
        },
        unanswered: |n| {
            format!(
                "연습 문제 {n}개를 쓰지 못했어요: 난이도를 재 줄 모델이 답하지 \
                             않았어요"
            )
        },
        rehearsed: |n, failures, fantasies, rejected, passed, attempts| {
            format!(
                "연습: 후보 {n}개를 실제 실패 {failures}건과 연습 문제 \
                            {fantasies}개로 시험했어요(쓰지 않은 문제 {rejected}개). \
                            {attempts}번 중 {passed}번 제대로 끝났어요."
            )
        },
        fantasies_of: |spent, most| {
            format!("연습 문제에는 한도 {most}토큰 중 {spent}토큰을 썼어요.")
        },
        fantasies: |spent| format!("연습 문제에는 {spent}토큰을 썼고, 정해 둔 한도는 없어요."),
        known: |n| format!("후보 {n}개는 이미 쓰고 있거나 전에 제안한 것이에요."),
        discarded: |n| format!("갑자기 멈춰서 끝내지 못한 연습 {n}번은 버렸어요."),
        no_motive: |source| format!("{source}: 근거가 되는 작업 기록이 없어요"),
        proposed_nothing: "이번에는 새로 제안할 것이 없었어요.",
        proposed: |id, title, what, motives, practice, gates, next| {
            format!(
                "{id} “{title}” 변경을 제안했어요({what}). 근거는 {motives}이고, \
                           {practice}. {gates}{next}"
            )
        },
        rigging: |plank| format!("rigging, {plank}"),
        patch: |layer| format!("{layer}, 패치"),
        not_rehearsed: "연습해 볼 거리가 없어서 연습은 하지 않았어요",
        rehearsed_it: |n, passed| format!("{n}번 연습해서 {passed}번 제대로 끝났어요"),
        gates_ran: "관문은 전에 거쳤어요",
        gates_wait: |why| format!("관문은 아직 거치지 못했어요: {why}"),
        gates_passed: |exam, baseline| format!("관문을 통과했어요(시험 {exam}, 기준 {baseline})"),
        quarantined: "시험 문제의 표식이 들어 있어서 격리했어요",
        gates_broke: |why| format!("관문을 거치게 하지 못했어요: {why}"),
        gates_failed: |gates, exam, baseline| {
            format!("관문을 통과하지 못했어요({gates}, 시험 {exam}, 기준 {baseline})")
        },
        then_approval: ". 승인하시면 적용할게요.",
        then_applied: ". 곧 알아서 적용할게요.",
        no_auditor: "검토를 맡을 역할이 없어요",
        no_other_model: |role, author| {
            format!("{role} 역할에 {author} 말고 다른 제공자의 모델이 없어요")
        },
        no_reviewer: "검토할 모델이 없어요",
        no_budget_to_review: "남은 한도로는 검토할 수 없었어요",
        review_failed: |why| format!("검토하지 못했어요: {why}"),
        review_stopped: "검토하는 중에 돌아오셨어요",
        bad_review: |answer| {
            format!(
                "검토한 모델이 APPROVE나 REJECT 대신 {answer}{}고 답했어요",
                josa::ira(answer)
            )
        },
        no_writer: "고칠 방법을 써 줄 모델이 없어요",
        no_budget_to_write: "남은 한도로는 고칠 방법을 쓸 수 없었어요",
        no_change: |why| format!("모델의 답이 변경의 형식에 맞지 않아요: {why}"),
        no_author: |why| format!("서명할 작성자를 알 수 없어요: {why}"),
        kept: |id, post, baseline| {
            format!(
                "{id} 변경을 그대로 두었어요. 실제 작업의 성공률은 {post}, 그전에는 \
                       {baseline}였어요."
            )
        },
        regressed: |id, post, baseline| {
            format!(
                "{id} 변경을 되돌렸어요. 실제 작업의 성공률은 {post}, 그전에는 \
                            {baseline}였어요."
            )
        },
        regressed_to: |id, post, baseline, plank| {
            format!(
                "{id} 변경을 되돌렸어요. 실제 작업의 성공률은 {post}, 그전에는 \
                               {baseline}였어요. {plank}에서 예전 내용을 되살렸어요."
            )
        },
        asks_rollback: |id, post, baseline, petition| {
            format!(
                "{id} 변경 뒤로 결과가 나빠졌어요({baseline}에서 {post}). \
                                되돌려도 될지 {petition}에서 여쭤봤어요."
            )
        },
        not_watched: |id, why| format!("{id} 변경의 결과를 지켜보지 못했어요: {why}."),
        applied: |what, plank| {
            format!(
                "{what} 변경을 {plank}{} 적용했어요. 실제 작업의 결과를 지켜볼게요.",
                josa::euro(plank)
            )
        },
        asks_approval: |what, petition| {
            format!("{what} 변경은 승인이 필요해서 {petition}에서 여쭤봤어요.")
        },
        rejected: |what, why| format!("{what} 변경은 적용하지 않기로 했어요: {why}."),
        rolled_back: |what| format!("{what} 변경을 되돌렸어요."),
        rolled_back_to: |what, plank| {
            format!("{what} 변경을 {plank}{} 되돌렸어요.", josa::euro(plank))
        },
        not_advanced: |what, why| format!("{what} 변경을 진행하지 못했어요: {why}."),
        gate_failed: "관문을 통과하지 못했어요",
        in_quarantine: "시험 문제의 표식이 들어 있어요",
        declined: |petition| format!("{petition}에서 거절하셨어요"),
        the_habit: |name| format!("{name} 습관"),
        what_was_seen: |title| format!("돌아보며 찾은 “{title}”"),
    },
    shield: Shield {
        marker: "보호막",
        is_off: "보호막은 꺼져 있어요. 직접 켜셔야만 켜져요. 크루가 실행하는 명령은 사용자 \
                 권한으로 할 수 있는 것이면 무엇이든 바꿀 수 있어요.",
        with_it: "켜면 크루의 명령이 제 기록, 설정, 프로그램을 바꾸거나 로그인 정보를 읽을 수 \
                  없어요.",
        limits: "실수나 뻔한 시도는 막아 줘요. 작정하고 빠져나가는 프로그램까지 막지는 못하고, \
                 컴퓨터의 나머지 부분은 전과 똑같이 크루에게 열려 있어요.",
        how_on: "/shield on으로 켜요. 모든 창과 프로젝트에 적용되고, 끄실 때까지 켜져 있어요.",
        is_up: "보호막이 켜져 있어요. 크루가 실행하는 명령은 제 기록을 읽을 수는 있지만 바꿀 \
                수는 없어요.",
        trying: "보호막을 켰고, 제대로 막는지 확인하고 있어요.",
        turned_off: "보호막을 껐어요. 이제 크루가 실행하는 명령은 제 기록과 설정까지, 사용자 \
                     권한으로 무엇이든 바꿀 수 있어요. 이미 실행 중인 명령은 끝날 때까지 보호막 \
                     안에서 돌아요.",
        turned_on: "보호막을 켰어요. 이제 크루가 실행하는 명령은 제 기록, 설정, 프로그램을 \
                    바꾸거나 로그인 정보를 읽을 수 없어요. 이미 실행 중인 명령은 하던 대로 \
                    계속돼요. 실수는 막지만 작정하고 빠져나가는 프로그램은 막지 못해요. /shield \
                    off로 꺼요.",
        down: |why| {
            format!(
                "보호막을 켜셨지만 크루의 명령은 보호막 없이 실행돼요. {why} 그래도 \
                       크루의 파일 읽기와 쓰기 기능은 제 파일을 건드릴 수 없어요."
            )
        },
        again: |why| format!("{why} 그다음 /shield on을 입력하시면 다시 해 볼게요."),
        since: |at, how| format!("{at}에 켜셨어요 ({how})."),
        keeps: "지키는 것:",
        open_anyway: "그래도 열려 있는 것:",
        outside: "명령이 PATH나 셸 설정에 넣어 둔 프로그램을 직접 실행하시면 보호막 밖에서 \
                  돌아요.",
        not_behind: "보호막 안에서는 sudo, 자체 샌드박스를 만드는 프로그램(Chrome은 \
                     --no-sandbox로 실행하면 돼요), 데스크톱 세션에 요청하는 것(systemctl \
                     --user, 키링)이 작동하지 않아요.",
        how_off: "/shield off로 꺼요. ~/.config/theseus/config.toml의 `[crew]` 아래에 `shield = \
                  false`를 적어도 꺼져요. 프로젝트에 있는 설정 파일에 적으면 효과가 없어요.",
        no_home: "HOME이 정해져 있지 않아 설정 파일이 어디 있는지 알 수 없어요",
        broken: "TOML 형식이 잘못되어 읽을 수 없어요. 그 파일을 먼저 고쳐 주세요",
        no_table: "`crew`가 테이블이 아니에요",
        unsaid: |said, why| format!("{said} 누가 그렇게 했는지는 기록하지 못했어요: {why}"),
        root: "지금 root로 실행 중인데, root가 실행하는 것은 막을 방법이 없어요.",
        replaceable: |name, path| {
            format!(
                "{name} 프로그램이 {path}에만 있는데, 크루의 명령이 바꿔치기할 수 \
                              있는 자리라 쓰지 않아요. 시스템에 설치된 것이 필요해요."
            )
        },
        no_place: |why| format!("보호막에 쓸 폴더를 준비하지 못했어요: {why}."),
        stays_open: |what| {
            format!("bwrap은 실행되지만 지켜야 할 것이 열려 있어서 쓰지 않아요: {what}.")
        },
        another_view: "명령이 파일에 닿는 다른 길을 만들 수 있음",
        can_read: |path| format!("{path}{} 읽을 수 있음", josa::eul(path)),
        can_change: |path| format!("{path}{} 바꿀 수 있음", josa::eul(path)),
        no_end: "확인하는 명령이 끝까지 실행되지 않음",
        no_spaces: "bwrap에 필요한 격리 공간을 프로그램이 만들지 못하게 이 시스템이 막고 있어요.",
        allow: |command| {
            format!(
                "이 명령을 실행하면 시스템을 다시 시작할 때까지 모든 프로그램이 만들 수 \
                        있어요: `{command}`."
            )
        },
        inside: "이미 보호막 안에서 실행 중이라, 그 안에 보호막을 또 만들 수 없어요.",
        cannot: |said| format!("여기서는 bwrap으로 보호막을 만들 수 없어요: {said}."),
        cannot_silent: "여기서는 bwrap으로 보호막을 만들 수 없는데, 이유가 나오지 않았어요.",
        absent: |name| format!("보호막에는 {name} 프로그램이 필요한데 설치되어 있지 않아요."),
        install_by: |command| format!("`{command}` 명령으로 설치해 주세요."),
        install: |package| format!("{package} 패키지를 설치해 주세요."),
        calls_only: |system| {
            format!(
                "{system}에서는 크루의 파일 읽기와 쓰기 기능만 막을 수 있고, 크루가 \
                             실행하는 명령은 막을 수 없어요."
            )
        },
        untold: "아직 확인하고 있어요.",
        link: |path| {
            format!(
                "{path}{} 명령이 다른 곳으로 돌려놓을 수 있는 링크예요.",
                josa::eun(path)
            )
        },
        second_name: |path| {
            format!("{path} 파일에는 다른 이름이 하나 더 있는데, 그쪽은 열려 있어요.")
        },
        not_ours: |path| {
            format!(
                "{path}{} 이미 있는데, 직접 만드신 전용 폴더가 아니에요",
                josa::i(path)
            )
        },
        full: |path| format!("{path} 폴더가 가득 찼어요"),
        told_all: |of| format!("명령 {of}개를 모두 보호막 안에서 실행"),
        told_some: |up, of| format!("명령 {of}개 중 {up}개를 보호막 안에서 실행"),
        told_off: |told, n| format!("{told}, {n}개는 꺼진 상태로 실행"),
        told_without: |told, n, why| format!("{told}, {n}개는 켰지만 보호막 없이 실행: {why}"),
    },
    panel: Panel {
        shown: "창 너비가 156칸 이상이면 진행 중인 일을 대화 옆에 보여 드려요. 더 좁으면 입력창 \
                위에 한 줄로 줄여 보여 드려요.",
        hidden: "패널을 숨겼어요. 작업이 진행되는 동안 입력창 위에 한 줄로 줄여 보여 드려요. \
                 /panel on으로 다시 볼 수 있어요.",
        is_shown: "보여 드리고",
        is_hidden: "숨겨 두고",
        what: |now| {
            format!(
                "지금은 패널을 {now} 있어요. 확인할 일, 진행 중인 작업, 최근에 끝난 \
                       작업을 대화 옆에 보여 드리는 자리예요. 창 너비가 156칸은 되어야 하고, 더 \
                       좁거나 숨겨 두셨을 때는 입력창 위에 한 줄로 줄여 보여 드려요."
            )
        },
        hides: "/panel off로 숨길 수 있고, Theseus를 닫으실 때까지 그대로예요.",
        shows: "/panel on으로 다시 볼 수 있고, Theseus를 닫으실 때까지 그대로예요.",
        never: "항상 패널 없이 시작하려면 ~/.config/theseus/config.toml의 `[bridge]` 아래에 \
                `panel = false`를 적어 주세요.",
        heading: |n| format!("확인할 일 {n}개"),
        answer: "답하기",
        read: "읽기",
        change: "World 변경",
        other: "그 밖의 작업",
        thinking: "생각하는 중",
        its_turn: "순서를 기다리는 중",
        asks: "아래에서 질문이 기다려요",
        dream: "끝난 작업 돌아보기",
        moment: "1분 미만",
        lasts: |long| format!("{long}째"),
        ended: "끝난 작업",
        quiet: |long| format!("{long}째 조용함"),
        more: |n| format!("{n}개 더"),
        failed: |n| format!("{n}개 실패"),
        waits: |n| format!("{n}개 대기 중"),
    },
};
