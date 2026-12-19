---
type: Design
title: 꿈 (Dreaming)
description: Theseus의 밤. 깨어 있는 동안 Ledger에 쌓인 경험을 잠든 동안 Canon의 지식과 절차로 옮기고, 개선안을 연습하고, 다음 항해를 미리 준비한다. 판자는 아무도 항해하지 않을 때만 간다.
status: draft
tags: [dreaming, consolidation, self-improvement, sleep-time]
generated: {by: "claude-code/opus-5.5", at: "2026-12-19T18:00:00Z"}
sources:
  - https://arxiv.org/abs/2006.08381
  - https://arxiv.org/abs/2504.13171
  - https://arxiv.org/abs/2510.04618
  - https://arxiv.org/abs/2605.20616
  - https://arxiv.org/abs/2606.03979
  - https://arxiv.org/abs/2507.19457
  - https://arxiv.org/abs/2505.22954
  - https://claude.com/blog/new-in-claude-managed-agents
theseus:
  relations:
    - {rel: derived_from, to: ../decisions/2026-12-19-dreaming.md}
    - {rel: embodies, to: ../philosophy/ship-of-theseus.md}
    - {rel: embodies, to: ../philosophy/ariadnes-thread.md}
    - {rel: embodies, to: ../philosophy/daedalus-blueprint.md}
    - {rel: embodies, to: ../philosophy/charter.md}
    - {rel: part_of, to: self-improvement.md}
    - {rel: depends_on, to: harness-engine.md}
    - {rel: depends_on, to: knowledge-store.md}
---

# 꿈 (Dreaming)

낮에는 항해하고, 밤에는 배를 손본다.

## 0. 핵심 비유: 해마와 신피질

신경과학의 **상보적 학습 시스템** 이론에서 뇌는 두 저장소를 쓴다.
- 해마는 일화를 빠르게 받아 적는다.
- 신피질은 지식을 천천히 쌓는다.
- 잠은 해마의 일화를 되새겨 신피질로 옮기는 시간이다.

Theseus는 이 구조를 처음부터 가지고 있다.

| 뇌 | Theseus | 성격 |
|---|---|---|
| 해마 | **Ledger** (실행, 저널, 이벤트) | 빠르고, 일화적이고, 운영 상태 |
| 신피질 | **Canon** (OKF 개념, 절차, 철학) | 느리고, 의미적이고, 검증된 지식 |
| 잠 | **Dreaming** | Ledger의 경험을 Canon의 지식으로 옮긴다 |

## 1. 연구에서 배운 것과 철학이 거른 것

| 연구 | 배운 것 | Theseus에서 | 철학의 판단 |
|---|---|---|---|
| [DreamCoder](https://arxiv.org/abs/2006.08381) (PLDI 2021) | 깨어서 문제를 풀고, 잠에서 풀이들의 공통 부분을 **라이브러리로 추상화**하고, 라이브러리에서 뽑은 **공상 과제**로 연습한다 | 추상화 단계(절차 승격), 연습 단계의 공상 과제 | code mode라서 그대로 맞는다. 풀이가 곧 스크립트다 |
| [Sleep-time Compute](https://arxiv.org/abs/2504.13171) (Letta, 2025) | 질문이 오기 전에 맥락을 미리 생각해 두면 질문 시점의 계산이 줄어든다. 질문을 **예측할 수 있을수록** 효과가 크다 | 예지 단계: 다음 Task 브리핑을 미리 만든다 | 아리아드네의 실 덕분에 다음 질문을 예측하기 쉽다. Thread에 다음 Task가 이미 있다 |
| [ACE](https://arxiv.org/abs/2510.04618) (ICLR 2026) | 쌓인 맥락을 LLM이 **통째로 다시 쓰면 붕괴**한다(세부가 사라진 짧은 요약). 증분 delta로 키우고 다듬어야 한다. 다만 ACE는 덧붙이기만 하고 가지치기를 못 한다 | 되새김의 모든 출력은 **증분 Proposal**이다. 전체 재작성은 금지 | 판자 원칙과 같다. 가지치기는 우리에게 이미 있다: `deprecated` + `superseded_by` |
| [Auto-Dreamer](https://arxiv.org/abs/2605.20616) (2026) | 기억의 한 영역을 **읽기 전용 증거**로 보고, 출처로 연결된 궤적을 확인한 뒤, 그 영역을 대체하는 압축본을 쓴다 | 되새김은 Ledger를 읽기만 하고, 결과는 출처(execution, seq)를 달고 이전 개념을 `superseded_by`로 대체한다 | 실과 판자를 모두 지킨다 |
| [Language Models Need Sleep](https://arxiv.org/abs/2606.03979) (2026) | **정리(consolidation)를 먼저** 하고 꿈꾸기를 해야 망각이 줄어든다. 다만 가중치를 고친다 | 단계 순서: 되새김 → 추상화 → 연습 | **가중치는 건드리지 않는다.** 모델은 판자다. 지식이 모델 안에 있으면 모델을 갈 때 함께 사라진다. 지식은 Canon에 산다 |
| [GEPA](https://arxiv.org/abs/2507.19457) (ICLR 2026) | 궤적을 자연어로 반성해 프롬프트를 고치고, **파레토 전선**을 유지해 국소 최적을 피한다 | 연습 단계의 삭구 개선(역할 프롬프트, host API 설명) | 후보는 지우지 않고 보관한다(판자) |
| [Darwin Gödel Machine](https://arxiv.org/abs/2505.22954) (ICLR 2026) | 자기 코드를 고친 변형들을 **아카이브**에 모두 보관하고 경험적으로 검증한다. 평가 지표를 속이는 **목표 해킹**이 관찰되었다 | 선체 개선의 후보 아카이브. 시험 세트는 꿈에게 보이지 않는다 | 평가 기준은 용골이다(제8조). 다른 모델의 Auditor가 검토한다 |
| [Claude Managed Agents의 dreaming](https://claude.com/blog/new-in-claude-managed-agents) (2026) | 예약된 과정이 지난 세션을 돌아보고 기억을 정리한다. 자동 반영이나 검토 후 반영을 고른다 | 삭구는 자동, 선체는 주권식(기본)이나 YOLO식 | [자기 개선](self-improvement.md)의 층과 같다 |

## 2. 언제 잠드는가

조건을 조합한다. 아무도 항해하지 않고 지난 잠에서 충분히 지났을 때, 다음 중 하나가 맞으면 잠든다.

| 조건 | 기본값 (설정 `dreaming.*`) |
|---|---|
| **정해진 시각**이 되었고 소화할 경험이 하나라도 있다 | 매일 03:00 (사용자 로컬 시각) |
| **충분히 한가하고** 경험이 **충분히 쌓였다** | 한가함 30분 이상, 그리고 끝난 실행 20개 이상이거나 Voyage 하나 이상 종료 |

| 한도 | 기본값 |
|---|---|
| 두 잠 사이 최소 간격 | 6시간 |
| 한 번의 잠 예산 | 하루 예산의 10% |

- **사용자나 Crew가 움직이면 꿈은 즉시 물러난다.** 꿈도 엔진 위의 Run이므로 진행은 저널에 남고, 다음 잠에서 [저널 재생](harness-engine.md)으로 이어진다.
- **잠은 미룰 수 있지만 무한히 미룰 수는 없다.** 경험이 한도까지 쌓였고 사용자가 없으면, Dispatcher는 다음 자율 Crew를 띄우기 전에 잠을 먼저 허락한다.
  Crew가 쉼 없이 돌아 Theseus가 영영 잠들지 못하는 일을 막는다.
- 사용자는 `/dream now`로 바로 재울 수 있고, `/dream off`로 끌 수 있다.

## 3. 꿈의 다섯 단계

```
잠든다 ─▶ ① 되새김 ─▶ ② 추상화 ─▶ ③ 연습 ─▶ ④ 예지 ─▶ ⑤ 보고 ─▶ 깨어난다 ─▶ (아무도 없을 때) 판자 교체
            Replay       Abstract      Rehearse     Anticipate    Report
          예산이 다하면 남은 단계를 건너뛰고 곧바로 ⑤로 간다
```

### ① 되새김 Replay — 일화를 지식으로

- **입력**: 지난 잠 이후의 Ledger(실행, 저널, 실패한 `report`, Petition과 그 답). **읽기만 한다.**
- **출력**: Canon에 대한 증분 Proposal.
  - 새 Observation과 Risk
  - Retrospective 갱신
  - `stale_after`가 지난 지식 표시
  - 서로 모순되는 개념에 `contradicts` 관계
- **규칙**:
  - 모든 출력에는 출처(execution, seq)가 붙는다.
  - 개념을 통째로 다시 쓰지 않는다(ACE의 붕괴 방지).
  - 오래된 개념은 지우지 않고 `superseded_by`로 대체한다.
  - Philosophy와 Vision에 닿는 제안은 Petition이 된다(제1조).
- 맡는 역할: Cartographer

### ② 추상화 Abstract — 습관 만들기

- 같은 모양으로 반복해서 `done`으로 끝난 스크립트를 찾는다. oxc AST로 구조 유사도를 본다.
- 공통 부분을 이름과 타입 시그니처를 가진 **절차 후보**로 만든다(DreamCoder의 라이브러리 학습).
- 반복된 실패의 공통 부분은 Risk나 Open Question 후보가 된다.
- 맡는 역할: Cartographer, Shipwright

### ③ 연습 Rehearse — 개선안을 시험하기

- **후보**: 절차 후보, 삭구 개선(역할 프롬프트, host API 설명), 선체 패치.
- **연습 재료**:
  - **연습 세트**(꿈에게 보인다)
  - 되새김에서 나온 실제 실패 사례
  - 실제 실행에 닻을 내린 **공상 과제**(DreamCoder의 dreaming). 자세한 규칙은 [공상 과제와 계보](fantasy-tasks.md)
- **방법**:
  - 반성으로 후보를 고친다(GEPA).
  - 과제마다 가장 나은 후보들을 파레토 전선으로 보관한다.
  - 진 후보도 지우지 않고 아카이브에 남긴다(DGM, 판자).
- **관문**:
  - 마지막에 **시험 세트**로 판정한다.
  - 시험 세트는 꿈을 꾸는 역할에게 바인딩되지 않는다. host grant로 막혀 있어서 꿈은 시험 문제를 볼 수 없다.
  - 판정은 관문 하네스와 다른 모델의 Auditor가 한다.
- 맡는 역할: Shipwright, Auditor, Logician(선체 후보의 TLC)

### ④ 예지 Anticipate — 다음 항해 준비

- Thread에서 다음에 출항할 Task들을 골라 **브리핑을 미리 만든다**(관련 Principle, `serves` 경로, 관련 개념, 지난 실패).
- Index를 다시 만들고 Vision까지의 경로를 미리 계산한다.
- Sleep-time Compute가 보여 준 대로, 다음 질문이 예측 가능할수록 효과가 크다. Theseus에서는 Thread가 그 예측을 준다.
- 맡는 역할: Navigator

### ⑤ 보고 Report — 아침 보고서

예산이 끊겨도 **반드시 거친다**(제5조). Herald가 쓴다.

```
어젯밤 꿈 (03:00–03:42, 예산 6.1% 사용)
  소화한 경험   실행 34개 · Voyage 1개
  새 지식       Observation 5 · Risk 1 · 대체된 개념 2
  습관          절차 승격 1: procedures.triageIssues  (시험 세트 +4.2%p)
  반영 대기     삭구 2건 (자동 반영 예정) · 선체 1건 (⚑ 승인 필요)
  예지          오늘 출항할 Task 3개의 브리핑 준비 완료
  끊긴 것       연습 단계 후보 2개는 예산 부족으로 다음 잠으로
```

보고서는 `Dream` 개념으로 Canon에 남고, 그대로 [항해일지](logbook.md)의 밤 당직이 된다. TUI는 사용자가 돌아왔을 때 이것부터 보여 준다.

## 4. 판자 교체: 깨어난 뒤, 아무도 항해하지 않을 때

- 꿈은 반영할 변경을 **준비만** 한다. 꿈속에서 판자를 갈지 않는다.
- 깨어난 뒤 사용자도 Crew도 없을 때 한꺼번에 반영한다.
- 어떤 변경이 자동이고 어떤 변경이 Petition인지는 [자기 개선](self-improvement.md)의 층(삭구 · 선체 · 용골)이 정한다.
- 반영 뒤에는 실제 작업의 지표로 감시하고, 퇴행하면 되돌린다.
- **항해 중에는 판자를 갈지 않는다.** 사용자가 보는 Theseus는 하루 동안 같은 배다.

## 5. 철학이 정한 경계

- **배**: 가중치를 고치지 않는다. 배운 것은 전부 Canon과 절차에 있으므로, 모델을 갈아 끼워도 배운 것이 남는다.
- **실**: 꿈의 모든 출력은 그것을 낳은 실행까지 거슬러 오른다. 꿈의 실행은 `origin = dream`으로 찍혀 다음 되새김의 입력이 되지 못한다. 꿈이 경험으로 둔갑하지 않는다([공상 과제와 계보](fantasy-tasks.md)).
  - 꿈 자체도 상설 Voyage "Theseus 가꾸기" 아래의 Run이다. Theseus 자신이 하나의 World다.
  - 고아 꿈은 없다.
- **설계도**: 언제 잠들고 깨는지는 [`spec/Dreaming.tla`](../../spec/Dreaming.tla), 무엇을 반영하는지는 [`SelfImprove.tla`](../../spec/SelfImprove.tla), 물러났다 이어지는 것은 [`Journal.tla`](../../spec/Journal.tla)가 정한다.
- **주권**: 사용자가 언제나 먼저다. 시험 세트와 평가 기준은 용골이다.
- **정직**: 꿈은 언제나 보고로 끝난다. 끊긴 일도 보고한다.

## 6. 명세가 보장하는 것

[`spec/Dreaming.tla`](../../spec/Dreaming.tla)는 다음을 모두 탐색한다.
- 사용자의 방문과 떠남
- Crew의 출항
- 시각 알람과 한가함
- 꿈 도중의 예산 소진

이 공간에서 아래 성질을 검사했다(1,078 상태). 일부러 버그를 넣은 변형 여섯 개는 모두 해당 성질이 잡아냈다.

| 성질 | 뜻 |
|---|---|
| `SailingMeansAwake` | 사용자나 Crew가 움직이면 Theseus는 깨어 있다 |
| `NoSwapWhileSailing` | 항해 중에는 판자를 갈지 않는다 |
| `DreamWithinBudget` | 한 번의 잠은 예산을 넘지 않는다 |
| `WakeOnlyAfterReport` | 스스로 깨어날 때는 언제나 보고를 거친다 |
| `PressureIsDigested` | 쌓인 경험은 결국 소화된다 |
| `StagedIsApplied` | 준비된 변경은 결국 반영 단계에 이른다 (반영할지 말지는 SelfImprove가 정한다) |
