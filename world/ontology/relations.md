---
type: Ontology
title: 관계 어휘
description: World 개념 사이의 타입 있는 관계. OKF의 타입 없는 링크를 theseus 확장 키로 보강한다.
status: stable
tags: [ontology, relations, okf-extension]
generated: {by: "claude-code/opus-5.5", at: "2026-12-19T00:00:00Z"}
verified:
  - {by: "human:owner", at: "2026-12-19T15:00:00Z"}
theseus:
  relations:
    - {rel: part_of, to: meta-model.md}
---

# 관계 어휘

## OKF와의 관계

OKF 0.3에서 관계는 **Markdown 링크**로 표현하고, 링크에는 방향만 있고 타입은 없다.
Theseus는 두 가지를 함께 쓴다.

1. **frontmatter `theseus.relations`**: 기계가 읽는 타입 있는 엣지. 목록 형태의 `{rel, to}`이고,
   `to`는 파일 자신의 디렉터리 기준 상대 경로다(OKF 0.3 경로 규칙과 같다).
2. **본문 링크**: 사람과 일반 OKF 도구가 읽는 엣지.

**규칙: `theseus.relations`에 있는 엣지는 본문에도 링크로 나타나야 한다(SHOULD).**
그래야 Theseus를 모르는 OKF 도구로 읽어도 그래프가 유지된다.
OKF는 모르는 키를 거부하지 말고 보존하라고 규정한다. 따라서 `theseus:` 네임스페이스는 표준을 깨지 않는다.

## 어휘

| rel | 방향 | 의미 | 역관계(Index가 생성) |
|---|---|---|---|
| `serves` | Goal → Goal/World | 하위 목표가 상위 목표에 봉사한다 (**실**) | `served_by` |
| `embodies` | Goal/Decision → Principle | 원칙을 구현하거나 따른다 | `embodied_by` |
| `grounded_in` / `grounds` | World ↔ Principle | 철학적 근거 | — |
| `derived_from` | * → * | 다른 개념에서 도출되었다 | `derives` |
| `is_a` | instance → Kind | 명시적 분류 (`type`으로 대신할 수 있음) | `has_instance` |
| `extends` | Kind → Kind | 하위 클래스 | `extended_by` |
| `part_of` | * → * | 구성 관계 | `has_part` |
| `depends_on` | Goal → Goal | 선행 조건 | `blocks` |
| `evidences` | Observation → * | 근거를 제공한다 | `evidenced_by` |
| `contradicts` | * → * | 서로 상충한다 (Theseus가 해소 대상으로 추적) | 대칭 |
| `threatens` | Risk → Goal | 위협한다 (**미노타우로스**) | `threatened_by` |
| `mitigates` | Goal/Decision → Risk | 위험을 줄인다 | `mitigated_by` |
| `produces` | Goal → Artifact | 산출물 | `produced_by` |
| `governed_by` | * → Charter | 규칙의 적용을 받는다 | — |
| `formalizes` | Specification → * | 대상의 행동을 형식 명세로 옮긴다 | `formalized_by` |

어휘는 닫혀 있지 않다. World가 새 관계를 쓰려면 `ontology/relations.md`에 정의를 추가하면 되고,
정의되지 않은 `rel`은 Index에서 경고로 표시된다.

## 검사되는 불변식

- 모든 `Goal`(horizon ≠ vision)은 `serves` 경로로 `World`까지 닿는다. ([헌장 제2조](../philosophy/charter.md))
- 모든 `Decision`은 `embodies`를 하나 이상 가진다.
- `contradicts` 엣지가 있는 개념 쌍은 TUI의 "해소 대기" 목록에 오른다.
