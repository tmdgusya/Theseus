---
type: Design
title: 자기 개선
description: Theseus가 자기 삭구와 선체를 갈아 끼우는 구조. 관찰 → 제안 → 관문 → 반영 → 감시 → 되돌림. 용골은 스스로 바꾸지 못한다.
status: draft
tags: [rsi, self-improvement, eval, procedures]
generated: {by: "claude-code/opus-5.5", at: "2026-12-19T17:00:00Z"}
theseus:
  relations:
    - {rel: derived_from, to: ../decisions/2026-12-19-self-improvement.md}
    - {rel: embodies, to: ../philosophy/charter.md}
    - {rel: embodies, to: ../philosophy/ship-of-theseus.md}
    - {rel: depends_on, to: harness-engine.md}
    - {rel: depends_on, to: cultivation-loop.md}
---

# 자기 개선

Theseus는 사용자의 World를 가꾸듯 자기 자신도 가꾼다. 자기 자신을 **Theseus라는 World**로 다룬다.
같은 Canon 거버넌스, 같은 Ledger, 같은 명세 규율이 적용된다. 다른 점은 무엇을 스스로 바꿀 수 있는지를 정하는 층뿐이다.

## 1. 층

```
        ┌──────────── 삭구 Rigging ─────────────┐   관문 통과 → 자동 반영
        │ 역할 프롬프트 · host API 설명 · 절차     │
        ├──────────── 선체 Hull ────────────────┤   주권식(기본): 관문 + Petition
        │ 엔진 코드 · 정책 · 새 host 함수         │   YOLO식(선택): 관문 통과 → 자동 반영
        ├──────────── 용골 Keel ────────────────┤   언제나 주권자만
        │ 헌장 · TLA+ 명세 · 평가 기준 · 저널 의미론 · 모드 설정 │
        └────────────────────────────────────────┘
```

선체 모드는 사용자가 정한다. 설정 `self_improve.hull = "sovereign" | "auto"` 또는 TUI의 `/improve hull auto`로 바꾸고,
처음부터 `auto`로 시작해도 된다. 모드 설정 자체가 용골이므로 Theseus는 전환을 Petition으로 **제안**만 할 수 있다.

## 2. 순환

```
관찰 ─▶ 제안 ─▶ 관문 ─▶ (승인) ─▶ 반영 ─▶ 감시 ─▶ 퇴행이면 되돌림
 L0       Improvement   평가·테스트·TLC·Auditor    새 판자   지표 비교   이전 판자를 다시 대는 새 변경
```

1. **관찰**: Ledger의 실행 기록, 저널, Retrospective, 실패한 `report`, Petition 거절 이유에서 패턴을 찾는다. 경작 루프의 Review 단계 뒤에 붙는다.
2. **제안**: 개선안은 `Improvement` 개념으로 Canon에 들어간다. 층, 근거(어떤 실행들에서 나왔는지), 기대 효과를 가진다.
3. **관문**:

   | 관문 | 삭구 | 선체 | 용골 |
   |---|---|---|---|
   | 평가 세트 | ✓ | ✓ | ✓ |
   | 테스트 | — | ✓ | ✓ |
   | `spec/check.sh` (TLC) | — | ✓ | ✓ |
   | Auditor 독립 검토 (다른 모델) | ✓ | ✓ | ✓ |
   | 주권자 승인 | — | 주권식일 때 | ✓ |

4. **반영**: 새 판자를 대고, 이전 판자는 보관한다.
   - 삭구는 Canon 문서가 바뀐다.
   - 선체는 Shipwright가 Theseus 저장소에 브랜치를 만들고, 관문을 통과하면 새 바이너리를 빌드한다.
   - 이전 바이너리와 저널은 호환을 유지한다. 저널 의미론은 용골이라 선체 변경으로 바뀌지 않는다.
5. **감시**: 반영 전후의 지표(평가 점수, 실패율, 비용, Petition 거절률)를 비교한다.
6. **되돌림**: 지표가 떨어지면 삭구와 선체는 스스로 이전 판자를 다시 댄다. 용골의 퇴행은 주권자에게 Petition으로 올라간다.

## 3. 절차 라이브러리: code mode의 자기 개선

가장 싸고 효과가 큰 자기 개선은 삭구 층의 **절차**다.

- 같은 모양의 스크립트가 여러 번 `report({status: "done"})`로 끝나면, Cartographer가 그것을 `Procedure`로 승격하자고 제안한다.
- 절차는 이름, 타입 시그니처, 효과 등급(포함한 host 호출 중 가장 강한 등급), 출처 실행을 가진다.
- 관문(평가 세트에서 원래 스크립트와 같은 결과, Auditor 검토)을 통과하면 host API 선언에 `procedures.*`로 나타난다. 모델은 다음부터 그것을 함수처럼 부른다.
- 절차 안의 host 호출도 저널을 그대로 지난다. 절차는 실행 경로가 아니라 이름 붙은 스크립트일 뿐이다.
- 쓰이지 않거나 퇴행한 절차는 `deprecated`가 된다.

쓸수록 어휘가 늘어나는 배가 된다.

## 4. 평가 세트

평가 세트가 없으면 자기 개선은 무작위 변경이다. 그래서 평가 세트는 자기 개선의 전제 조건이고, 용골에 둔다.

- 출처는 세 가지다: 사용자가 지정한 과제, 과거 실행 중 사용자가 결과를 확인한 것, Logician이 명세에서 만든 반례 시나리오.
- 평가는 mock provider가 아니라 실제 모델로 돌린다. 비용은 예산(제6조)에서 따로 잡는다.
- 평가 세트를 늘리는 것은 Theseus가 제안할 수 있다. 바꾸거나 빼는 것은 주권자만 한다.

## 5. 명세가 보장하는 것

[`spec/SelfImprove.tla`](../../spec/SelfImprove.tla)는 다음을 모두 탐색한다.
- 세 층에 걸친 변경 제안
- 관문의 성공과 실패
- 주권자의 승인과 거절
- 반영 뒤의 퇴행
- 사용자가 아무 때나 하는 모드 전환

이 공간 전체에서 아래 성질을 검사했다. 104,120개 상태에서 통과했고, 일부러 버그를 넣은 변형 다섯 개는 모두 해당 성질이 잡아냈다.

| 성질 | 뜻 |
|---|---|
| `KeelOnlyBySovereign` | 용골은 주권자의 승인 없이 바뀌지 않는다 |
| `HullSovereignWhileGuarded` | 주권식인 동안 반영된 선체 변경은 모두 승인을 받았다 |
| `GatesBeforeApply` | 관문을 통과하지 않은 변경은 반영되지 않는다 |
| `ModeOnlyByHuman` | 선체 모드를 바꾸는 단계는 언제나 주권자의 단계다 |
| `ChangesAppendOnly` | 변경 기록은 지워지지 않고, 끝난 변경은 되살아나지 않는다 |
| `RegressionHealed` | 삭구와 선체의 퇴행은 결국 되돌려진다 |

## 6. 구현 순서

엔진이 먼저다. 자기 개선은 고칠 대상이 생긴 뒤에 층 순서대로 들어간다.

1. 관찰: 실행 지표와 Retrospective (엔진과 함께)
2. 평가 세트의 첫 판 (용골)
3. 삭구: 절차 라이브러리, 프롬프트 개선
4. 선체: 주권식부터. YOLO식은 사용자가 원할 때 설정 하나로 켠다
