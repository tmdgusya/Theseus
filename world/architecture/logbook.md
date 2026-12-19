---
type: Design
title: 항해일지 (Logbook)
description: 배의 하루를 사람의 말로 남기는 기록. 새 진실의 원천이 아니라 Ledger와 Canon을 보여 주는 화면이다. 모든 문장은 출처를 인용하고, 서명과 꿈 표시는 엔진이 찍고, 틀린 줄은 지우지 않고 정정을 덧붙이며, 당직이 끝나면 Canon에 봉인한다.
status: draft
tags: [logbook, tracing, herald, tui]
generated: {by: "claude-code/opus-5.5", at: "2026-12-19T20:00:00Z"}
theseus:
  relations:
    - {rel: derived_from, to: ../decisions/2026-12-19-logbook.md}
    - {rel: embodies, to: ../philosophy/ariadnes-thread.md}
    - {rel: embodies, to: ../philosophy/ship-of-theseus.md}
    - {rel: embodies, to: ../philosophy/charter.md}
    - {rel: depends_on, to: harness-engine.md}
    - {rel: depends_on, to: fantasy-tasks.md}
    - {rel: depends_on, to: dreaming.md}
---

# 항해일지 (Logbook)

> 일지는 지우지 않는다. 틀린 줄에는 한 줄을 긋고, 정정을 적고, 서명한다.

## 0. 왜 필요한가

Theseus에는 추적에 필요한 기록이 이미 다 있다. 하지만 모두 기계를 위한 것이다.

| 기록 | 성격 | 읽는 쪽 |
|---|---|---|
| Ledger / 저널 | 실행 하나하나, 바이트 단위 | 엔진 |
| `world/log.md` | Canon 변경 이력 (OKF 규격) | 도구 |
| `theseus why` | 물어야 답한다 | 궁금한 사람 |
| **항해일지** | **배의 하루를 사람의 말로** | **사용자, 그리고 미래의 Theseus** |

항해일지는 추적의 **사람 쪽 입구**다. 일지의 모든 줄은 링크이고, 링크를 따라가면 실행, 저널 seq, commit, `theseus why`로 내려간다.

일지는 **새 진실의 원천이 아니다.** Ledger와 Canon에 이미 있는 것만 사람의 말로 옮긴다.

## 1. 실제 항해일지에서 가져온 규칙

| 바다의 관습 | Theseus |
|---|---|
| 지우지 않는다. 틀린 줄에 한 줄을 긋고 정정을 적는다 | 항목은 append-only다. 정정은 원본을 가리키는 새 항목이고, 원본은 그대로다(판자) |
| 당직자가 서명한다 | 서명은 **엔진이 찍는다**. Crew 역할과 모델 alias가 들어간다. 모델이 서명을 고를 수 없다 |
| 함장이 서명한 줄은 함장의 것이다 | `함장` 서명은 사용자의 결정(Petition 답, 승인, 설정 변경)을 옮긴 줄에만 붙는다. Theseus는 함장의 서명을 위조할 수 없다 |
| 정해진 칸: 시각, 위치, 침로, 기상 | 시각 · **위치**(Voyage › Task, 곧 Vision까지 가는 해도 위의 좌표) · **침로**(지금 섬기는 Goal) · **기상**(예산, provider 상태, 오류율) |
| 당직 단위로 쓰고, 당직이 끝나면 서명해 닫는다 | **낮 당직**과 **밤 당직**(꿈). 당직이 끝나면 Canon에 **봉인**한다 |
| 함장의 명령은 반드시 기록한다 | 사용자의 결정은 빠짐없이 일지에 오른다 |

## 2. 한 줄도 꾸미지 않기

Herald는 이야기를 쓰는 모델이다. 문장을 다듬다 보면 꾸미기 쉽다. 그래서 일지에는 기계적인 장치를 둔다.

1. **출처 없는 문장은 쓸 수 없다.** `log.write`는 `cites`가 비었거나 존재하지 않는 출처를 가리키면 거절한다.
2. **숫자와 식별자는 출처에서 채운다.** 문장 안의 수치, 실행 ID, 버전은 `{exec/8790#14.status}` 같은 자리표시로 쓰고, 엔진이 인용된 기록에서 채운다. Herald는 숫자를 직접 타이핑하지 않는다.
3. **꿈 표시는 엔진이 찍는다.** 인용한 출처 중 하나라도 `origin = dream`이면 항목에 ☾가 붙는다. 꿈이 현실 행세를 하지 않는다([공상 과제와 계보](fantasy-tasks.md)).
4. **Auditor가 표본을 검사한다.** 꿈마다 일지 항목 일부를 뽑아, 문장이 인용한 기록과 맞는지 다른 provider의 모델이 대조한다. 어긋나면 정정 항목이 붙고 아침 보고서에 오른다(제5조).

## 3. 모양

```
━━ 1219 · 낮 당직 ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
09:12  위치 Voyage "레포 위생" › Task "이슈 분류"   침로 유지보수 부담 절반
       기상 예산 72% · provider 정상
09:40  gh가 빈 응답을 돌려줌. 실패로 보고하고 재시도 Petition.  [exec/8790#14]
                                                     — 당직 Navigator (opus-5.5)
11:05  함장 결정: 재시도 승인.                         [petition/122]  — 함장
14:20  정정 ↑09:40 — 원인은 토큰 만료였음.             [exec/8801#3]
                                                     — 당직 Scout (sonnet-5.5)
━━ 1220 · 밤 당직 ☾ ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
03:00  잠듦. 소화할 실행 34개.                         [dream/57]
03:22☾ 공상 12개로 triageIssues 후보 연습.             [dream/57/rehearse]
03:41  절차 triageIssues@v2 반영 (시험 +3).            [imp/31]
```

- 꿈 안에서 일어난 일(연습)은 ☾로 표시된다.
- 꿈이 끝난 뒤의 반영은 시험 세트와 실제 동기에 근거하므로 ☾가 붙지 않는다.

## 4. 저장: Ledger에 쓰고, 당직이 끝나면 Canon에 봉인

| 단계 | 어디에 | 성질 |
|---|---|---|
| 당직 중 | Ledger `logbook(id, at, watch, kind, text, cites, signer, dream, corrects)` | append-only. 실시간으로 TUI에 보인다 |
| 당직 끝 | Canon `world/logbook/YYYY-MM-DD.md` (OKF `type: Logbook`), git commit | **봉인**: 다시 열지 않는다. 봉인 뒤의 정정은 다음 당직의 정정 항목이 된다 |

봉인된 일지는 Canon의 일부라서 다른 개념처럼 링크되고 검색되며, 미래의 Theseus가 읽는다. 일지는 되새김의 **입력이 아니다.** 되새김은 원본인 Ledger를 읽는다. 일지는 요약본일 뿐이고, 요약을 다시 요약하는 일을 막기 위해서다.

## 5. host API

```ts
declare const log: {
  write(e: { kind: "position" | "event" | "decision" | "weather" | "note";
             text: string;          // {ref.field} 자리표시는 엔진이 채운다
             cites: Ref[] }): Promise<EntryId>;                     // safe
  correct(of: EntryId, e: { text: string; cites: Ref[] }): Promise<EntryId>; // safe
};
```

- 모든 Crew 역할에 `log`가 바인딩된다. 각자 자기 당직의 일을 적는다.
- Herald는 당직 요약과 봉인을 맡는다.
- `signer`, `watch`, `dream`, `at`은 엔진이 채운다. 인자에 없다.
- 함장의 결정은 엔진이 Petition 응답 이벤트에서 직접 옮겨 적는다. 모델을 거치지 않는다.

## 6. TUI

TUI의 **Log** 뷰는 **일지** 뷰가 된다.
- 왼쪽에는 당직 목록(☀ 낮 · ☾ 밤)이, 가운데에는 항목이 나온다.
- 인용을 선택하고 `Enter`를 누르면 그 출처의 `theseus why` 사슬이 펼쳐진다.
- `c`는 정정 요청을 Petition으로 보낸다. 사용자도 일지를 지울 수는 없지만, 정정할 수는 있다.
- 사용자가 돌아오면 첫 화면은 지난 밤 당직의 일지다(아침 보고서).

## 7. 무엇을 일지에 올리나

사용자 결정(2026-12-19, 추천안 채택).

| 항상 한 줄로 | 당직 요약으로 묶기 | 일지에 올리지 않음 (Ledger에만) |
|---|---|---|
| 함장의 결정(Petition 답, 승인, 설정 변경) | 성공한 실행들 (몇 개, 어느 Task) | 개별 host 호출, 저널 seq |
| 위치·침로 변경 (Voyage·Task 시작과 끝, Goal 변경) | 예산과 provider 상태의 흐름 | 재시도, 재생 |
| 실패, 막힘, 그리고 그 정정 | 새로 생긴 Observation 수 | 모델 호출 단위의 비용 |
| 판자 교체와 되돌림 | | |
| 잠듦, 깨어남, 아침 보고서 | | |

요약 줄도 출처를 인용한다. 묶인 실행들의 목록이 출처다.

## 8. 명세가 보장하는 것

[`spec/Logbook.tla`](../../spec/Logbook.tla)는 낮과 밤, 실제 일·꿈·함장의 결정, 쓰기와 정정을 함께 탐색했다(161만 상태). 일부러 버그를 넣은 변형 여섯 개는 모두 해당 성질이 잡아냈다.

| 성질 | 뜻 | 잡은 변형 |
|---|---|---|
| `EveryEntryCited` | 출처 없는 항목은 없다 | 인용 없이 쓰기 |
| `DreamMarked` | 꿈을 인용한 항목은 꿈으로 표시된다 | 꿈 표시 숨기기 |
| `CaptainNotForged` | 함장의 서명은 함장의 결정에만 | 아무 줄에나 함장 서명 |
| `CorrectionsPointBack` | 정정은 앞선 항목을 가리킨다 | 미래를 가리키는 정정 |
| `LogAppendOnly` | 일지는 지워지지도 고쳐지지도 않는다 | 제자리 수정 |
| `CaptainLogged` | 함장의 결정은 결국 모두 일지에 오른다 | 옮겨 적기 의무 제거 |
