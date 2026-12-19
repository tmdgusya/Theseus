---
type: Design
title: 공상 과제와 계보 (Fantasy Tasks & Lineage)
description: 꿈의 연습 단계에서 Theseus가 스스로 만드는 연습 과제. 모든 공상은 실제 실행에 닻을 내리고, 기계 판정기와 함께 태어나며, 지식이 되지도 관문이 되지도 않는다. 어떤 행동이든 판자 → 개선 → 관문 → 연습 → 실제 닻 → Vision까지 거슬러 오른다.
status: draft
tags: [dreaming, fantasy, lineage, tracing, self-improvement]
generated: {by: "claude-code/opus-5.5", at: "2026-12-19T19:00:00Z"}
sources:
  - https://arxiv.org/abs/2006.08381
  - https://arxiv.org/abs/2505.22954
  - https://www.nature.com/articles/s41586-024-07566-y
  - https://arxiv.org/abs/2206.04615
theseus:
  relations:
    - {rel: derived_from, to: ../decisions/2026-12-19-fantasy-tasks.md}
    - {rel: part_of, to: dreaming.md}
    - {rel: embodies, to: ../philosophy/ariadnes-thread.md}
    - {rel: embodies, to: ../philosophy/ship-of-theseus.md}
    - {rel: embodies, to: ../philosophy/daedalus-blueprint.md}
    - {rel: depends_on, to: harness-engine.md}
    - {rel: depends_on, to: self-improvement.md}
---

# 공상 과제와 계보

> 꿈은 현실에 닻을 내려야 하고, 꿈이 현실 행세를 해서는 안 된다.

이 설계는 철학팀 네 명이 각자 따로 낸 안을 합친 것이다. 배·실·설계도 세 원리에서 한 명씩, 그리고 반대편에 선 비판자 한 명이다. 네 안은 따로 출발했지만 같은 두 결론에 이르렀다.
- **꿈의 실행이 실제 경험으로 둔갑하면 실이 허구에 닿는다.**
- **문제와 채점은 결정론적이어야 한다.**

## 0. 가장 큰 위험: 꿈의 근친교배

공상 과제로 연습한 개선이 Canon을 바꾸고, 바뀐 Canon에서 다시 공상 과제가 나온다. 이 고리를 몇 바퀴 돌면 다음 일이 생긴다.
- 과제 분포가 Theseus가 잘하는 쪽으로 좁아진다. 자기 출력을 다시 먹는 모델이 분포의 꼬리를 잃는 [모델 붕괴](https://www.nature.com/articles/s41586-024-07566-y)와 같은 모양이다.
- 계보는 형식상 끊김 없이 이어지지만, 끝까지 따라가도 현실이 나오지 않는다.

**추적이 "완전한" 것과 추적이 "세계에 닿은" 것은 다르다.** 아래 규칙은 모두 두 번째를 지키기 위한 것이다.

## 1. 양보할 수 없는 규칙 다섯

| # | 규칙 | 지키는 장치 | 명세 |
|---|---|---|---|
| 1 | **실행의 기원은 엔진이 찍는다.** 모든 실행은 `origin: waking \| dream \| gate`를 가진다. 모델은 이 값을 쓸 수 없고, 이 의미론은 용골이다 | 엔진이 Run 생성 시 기록. 꿈 실행은 `dream/` ID 공간 | `LineageAppendOnly` |
| 2 | **꿈은 지식이 되지 않는다.** 되새김, 절차 승격 횟수, 사용 통계는 `waking`만 센다. 공상에서 나올 수 있는 것은 `Improvement` 후보뿐이다 | host grant: 되새김 역할의 Ledger 질의는 `origin = waking`으로 고정. Inscribe는 출처 사슬이 `dream/`에 닿는 지식 Proposal을 거부 | `DreamNeverConsolidated` |
| 3 | **모든 공상은 실제 실행에 닻을 내린다.** 공상의 공상은 없다(세대 깊이 1) | `dream.fantasize()`는 `waking` 닻이 없으면 거절 | `AnchorIsReal` |
| 4 | **판정기가 먼저다.** 기계 판정기가 없는 공상은 없다. 판정기는 참조 풀이를 통과시키고 빈 풀이를 떨어뜨려야 한다 | 받아들이기(Admit) 검사 | `AdmittedDiscriminates`, `AttemptOnlyAdmitted` |
| 5 | **공상은 관문이 되지 않고, 바꿀 이유도 되지 않는다.** 개선의 동기(`motivated_by`)는 실제 실행이고, 반영의 근거(`gate_evidence`)는 시험 세트 실행뿐이다. 공상은 연습의 증거(`practice_evidence`)일 뿐이다 | `Improvement` 스키마에서 세 칸을 분리 | `MotivatedByReality`, `FantasyNeverGates`, `AppliedIsTraceable` |

## 2. 공상 과제는 어디서 오는가

과제를 먼저 쓰고 채점법을 나중에 찾지 않는다. 판정기를 먼저 고르고, 그 판정기가 판정할 수 있는 입력을 실제 기록에서 변형해 만든다. 기계로 판정하기 쉬운 순서대로 정리하면 다음과 같다.

| 등급 | 종류 | 닻 | 만드는 법 | 판정기 |
|---|---|---|---|---|
| M0 | **저널 섭동** | 실제 실행(execution, seq) | 기록된 저널에서 host 결과 하나를 바꾼다(오류, 빈 결과, timeout, `interrupted`). 그 뒤는 재생으로 진행한다. 결정론 shim 덕분에 저널이 곧 fixture다 | 기대 `report.status`, 저널 불변식. 예: `once` 실패 뒤 `done`을 보고하면 탈락 |
| M0 | **명세 반례** | Specification, TLC 반례 | 반례 trace를 시나리오로 만든다. 명세 변이도 포함 | TLC |
| M1 | **절차 경계** | Procedure와 그 `derived_from_runs` | 시그니처의 경계 입력. 타입이 맞는 절차들을 조합해 먼저 돌리고, 결과로 과제를 거꾸로 만든다(DreamCoder). 정답이 함께 생긴다 | 원 스크립트와의 출력 차분, 기존 테스트 |
| M1 | **판자 차이** | `superseded_by`로 바뀐 개념 쌍 | "옛 판자로는 틀리고 새 판자로는 맞는" 과제. 대체가 정말 개선이었는지 계속 연습한다 | 고정한 commit 위의 질의, 테스트 |
| M2 | **다음 Task 예행** | Thread의 다음 Task | Task에 이미 테스트나 수용 기준이 있을 때만 만든다 | 해당 테스트 |

- 서술형 과제(브리핑, 회고 쓰기)는 공상 과제로 만들지 않는다. 모델 채점은 모델을 갈아 끼울 때 잣대도 함께 바뀌기 때문이다(판자).
- 예산은 **활성 Goal에 묶인 닻부터** 나눈다. 공상도 결국 누군가의 목표를 섬긴다.

## 3. 기록: 기록만으로 다시 만들 수 있게

해답은 확률적이어도 된다. 하지만 어떤 문제를 냈고 무엇으로 채점했는지는 기록만으로 바이트 단위까지 다시 만들 수 있어야 한다. 공상 과제는 많고 자주 바뀌는 운영 상태라서 Ledger에 둔다.

```sql
fantasies(
  id,                 -- content_hash
  dream_id, gen_execution_id,        -- 이 과제를 만든 꿈과 생성 스크립트 실행 (생성도 저널된 Run)
  kind, mech_level,                  -- journal_perturb | spec_cex | proc_boundary | plank_diff | next_task
  anchor,                            -- (execution_id, seq) 또는 ConceptId. origin = waking이어야 한다
  canon_commit, ledger_seq_hi,       -- 입력 스냅샷: 특정 시점의 판자에 묶인다
  generator_hash, seed,              -- seed는 Math.random shim에 주입
  fixture_ref,                       -- 기준 저널 + 섭동 patch, 또는 worktree tree hash
  oracle_kind, oracle_hash,          -- test | tlc | journal_invariant | diff | query
  reference_exec,                    -- 참조 풀이 실행
  admit_checks,                      -- [{name, result}]
  status, retired_reason, superseded_by
)
rehearsals(fantasy_id, candidate_id, execution_id, verdict, oracle_hash)
```

판정기는 **잠들기 전 commit에 고정**한다. 후보가 Canon을 고쳐도 잣대는 바뀌지 않는다.

## 4. 받아들이기 (Admit)

공상 과제는 다음을 모두 통과해야 연습에 쓰인다. 하나라도 실패하면 `rejected`로 남긴다. 지우지 않는다.

1. **재생성 동일성**: 기록만으로 다시 생성해서 내용 해시가 같아야 한다.
2. **변별력**: 참조 풀이는 통과하고, 빈 풀이와 입력을 그대로 돌려주는 풀이는 떨어져야 한다.
3. **난이도 띠**: 지금의 판자로 k번 풀어서 전부 통과하거나 전부 실패하면 버린다. 신호가 없거나 과제가 잘못 만들어졌다.
4. **시험 세트 충돌**: 꿈은 시험 세트를 볼 수 없다. 그래서 관문 하네스가 대신 근접 중복(AST, n-gram)을 눈가림으로 검사하고 예/아니오만 돌려준다.
5. **효과 격리**: 연습 실행은 fixture worktree 안에서만 돈다.
   - `once` 효과는 기록된 저널로 응답하거나 stub으로 바꾼다.
   - `petition`과 외부 행동 바인딩은 없다.
   - YOLO는 깨어 있을 때만 적용된다. 공상이 주권자를 깨우거나 세계를 건드리는 일은 없다.

## 5. 수명

```
born ─▶ admitted ─▶ retired (saturated | stale | orphaned)
  └──▶ rejected (사산, 남긴다)
```

- **saturated**: 파레토 전선의 모든 후보가 계속 푼다. 더는 후보를 가르지 못하므로 은퇴한다.
- **stale**: 닻이나 씨앗 판자가 `deprecated`되었다. 새 판자로 다시 만든 과제가 `superseded_by`로 잇는다.
- **orphaned**: 닻이 사라졌다. 끊긴 실로 보고한다.
- **승격**: 후보들을 꾸준히 가르고 실제 실패와도 맞아떨어진 과제는 사용자 확인을 거쳐 **연습 세트**로 올라갈 수 있다. **시험 세트로는 영원히 갈 수 없다**(용골).

## 6. 시험 세트는 꿈에게 숫자 하나로만 말한다

비판자가 찾은 누출 경로는 셋이다. 셋 다 막는다.

| 누출 경로 | 막는 법 |
|---|---|
| 관문 실행이 Ledger에 남아 다음 되새김이 읽는다 | 관문 실행은 `origin = gate`로 따로 둔다. 꿈 역할에게 바인딩하지 않는다 |
| 보고서나 Improvement에 문항 내용이 묻는다 | 꿈과 Canon으로 돌아오는 것은 점수와 통과/실패 같은 스칼라뿐이다. 문항 ID와 서술은 돌아오지 않는다 |
| Auditor의 피드백에 시험 문항이 섞인다 | 시험 문항마다 canary 문자열을 둔다([BIG-bench 방식](https://arxiv.org/abs/2206.04615)). 후보·공상·절차 코드를 대조해 걸리면 후보를 격리하고, 문항 교체는 Petition으로 올린다 |

## 7. 근친교배를 막는 계기판

아침 보고서에 다음을 드러낸다(제5조).

- **실제 닻 비율과 닻의 나이 분포**: 공상이 얼마나 최근의 현실에 묶여 있는지 보여 준다.
- **공상 분포와 실제 일 분포의 차이(KL)**: 공상이 실제로 하는 일에서 얼마나 멀어졌는지 보여 준다.
- **공상과 시험 사이의 전이**: 생성기별로 공상 점수 향상과 시험 점수 향상의 상관을 잰다. 관문 하네스가 스칼라 하나로 돌려준다.
  - 상관이 낮은 생성기는 은퇴한다.
  - 공상에서 얻은 이득이 3번 연속 시험으로 옮겨 가지 않으면 공상 생성을 멈추고 보고한다.

그 밖의 한도는 다음과 같다.
- 공상은 연습 재료의 **1/3을 넘지 못한다**.
- 공상은 연습 예산의 **30%를 넘지 못한다**. 하네스가 강제한다.
- 끝나지 않은 공상은 이어 가지 않고 버리며, 버린 개수를 보고한다.
- 파레토 전선의 축은 **연습 세트와 실제 실패 사례**뿐이다. 공상은 반성의 재료일 뿐, 점수 축이 되지 않는다.

## 8. 끝에서 끝까지: `theseus why`

모든 실행은 그때 쓰인 판자 벡터 `plank_set`을 기록한다. 삭구 버전, 절차 버전, 바이너리 sha가 들어 있다. 이 벡터가 있어서 "지금의 행동"에서 거꾸로 오를 수 있다.

```
$ theseus why exec/8812
이 실행은 어제와 판자 하나가 다르다: procedures.triageIssues@v2
  ◀ Improvement imp/31     (2026-12-20 03:41 반영, 삭구, 자동)
     ├ 관문      시험 세트 41/44 (+3), TLC 통과, Auditor(다른 provider) 승인
     ├ 연습      공상 12개 (저널 섭동 9, 절차 경계 3)
     └ 동기      실제 실행 exec/8790#14, exec/8795#9 — gh 응답이 비었을 때 done을 보고함
                   ◀ Task "이슈 분류 자동화" ◀ Voyage "레포 위생" ◀ Epoch "유지보수 부담 절반" ◀ Vision
```

거꾸로(`theseus why`)도, 앞으로(`theseus lineage exec/8790`: 이 실패에서 무엇이 태어났나)도 걸을 수 있다. 계보는 지워지지 않는다.

## 9. 명세

[`spec/Fantasy.tla`](../../spec/Fantasy.tla)는 실제 실행, 공상의 탄생과 받아들이기, 연습, 되새김, 개선안, 관문, 반영을 함께 탐색한다(66만 상태). 일부러 버그를 넣은 변형 여덟 개는 모두 해당 성질이 잡아냈다.

| 변형 | 잡은 성질 |
|---|---|
| 공상 실행에 닻을 내림 | `AnchorIsReal` |
| 되새김이 꿈 실행을 읽음 | `DreamNeverConsolidated` |
| 판정기 검사 없이 받아들임 | `AdmittedDiscriminates` |
| 연습 실행을 관문 근거로 씀 | `FantasyNeverGates` |
| 공상만으로 개선 동기를 만듦 | `MotivatedByReality` |
| 받아들이지 않은 과제를 풂 | `AttemptOnlyAdmitted` |
| 은퇴하며 닻을 바꿔 씀 | `LineageAppendOnly` |
| 관문 없이 반영 | `AppliedIsTraceable` |
