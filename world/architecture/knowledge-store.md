---
type: Decision
title: 지식 저장소 — Canon / Ledger / Index
description: 정본은 OKF+git, 운영 상태는 SQLite Ledger, 그래프·검색·임베딩은 Canon에서 다시 만들 수 있는 Index.
status: stable
tags: [storage, database, graph]
generated: {by: "claude-code/opus-5.5", at: "2026-12-19T00:00:00Z"}
verified:
  - {by: "human:owner", at: "2026-12-19T15:00:00Z"}
theseus:
  rationale: 사람이 읽을 수 있는 정본, 쉽게 바뀌는 운영 상태, 버려도 되는 파생 데이터를 분리해 각자 맞는 엔진에 맡긴다.
  alternatives:
    - 그래프 DB(Neo4j 등)를 정본으로 사용 — 사람이 읽고 고치기 어렵고, git diff와 리뷰가 불가능
    - RDF 트리플스토어를 정본으로 사용 — 온톨로지 표현력은 높지만 사용자와 LLM 모두에게 마찰이 큼
    - 모든 것을 Markdown에 저장 — Task·실행 로그 같은 고빈도 상태로 git 히스토리가 오염됨
  relations:
    - {rel: embodies, to: ../philosophy/ship-of-theseus.md}
    - {rel: embodies, to: ../philosophy/ariadnes-thread.md}
---

# 지식 저장소

[테세우스의 배](../philosophy/ship-of-theseus.md)와 [아리아드네의 실](../philosophy/ariadnes-thread.md)을 구현하는 결정이다.

```
                 ┌────────────────────────────────────────────┐
  사람·LLM ◀────▶ │ CANON   OKF 0.3 Markdown 번들 + git         │  느린 기억 · 진실의 원천
                 │         (철학, 온톨로지, 목표, 결정, 관찰)    │
                 └──────────────┬─────────────────────────────┘
                                │ ingest (파일 변경 감지 → 파싱)
                 ┌──────────────▼─────────────────────────────┐
                 │ INDEX   SQLite (파생 · 언제든 재생성 가능)    │  질의용 투영
                 │  nodes / edges / FTS5 / vec(임베딩)          │
                 └──────────────┬─────────────────────────────┘
                                │ 참조 (concept_id)
                 ┌──────────────▼─────────────────────────────┐
  Theseus·Crew ◀▶│ LEDGER  SQLite (운영 상태 · 백업 대상)       │  빠른 기억
                 │  tasks / runs / events / proposals / budget  │
                 └────────────────────────────────────────────┘
```

## Canon — OKF + git

- 사람과 에이전트가 **같은 텍스트**를 읽는다. LLM은 Markdown을 가장 잘 다루고, 사용자는 에디터로 바로 고칠 수 있다.
- git 커밋 = 판자 교체. `git log world/thread/`만으로 목표가 어떻게 변해 왔는지 볼 수 있다.
- `index.md`의 단계적 공개(progressive disclosure) 덕분에 Crew는 필요한 부분만 읽어 컨텍스트를 아낀다.
- Canon에 쓸 수 있는 것은 Theseus(Captain)의 **Inscribe** 단계 하나뿐이다. Crew는 Proposal만 낸다.

## Index — SQLite (파생)

Canon을 파싱해서 만드는 질의 전용 투영이다. **지워도 `theseus reindex` 한 번이면 복원된다.**

| 테이블 | 내용 |
|---|---|
| `nodes` | concept_id(경로), type, title, status, horizon, state, frontmatter JSON, content hash |
| `edges` | src, rel, dst, origin(`typed` = theseus.relations / `link` = 본문 링크) |
| `nodes_fts` | FTS5 전문 검색 |
| `nodes_vec` | 임베딩 (sqlite-vec). 의미 검색과 중복·모순 후보 탐지용 |
| `violations` | 헌장 불변식 위반, Kind 제약 위반, 끊어진 실 |

그래프 순회(실 따라가기, 영향 범위 계산)는 **재귀 CTE**로 한다. World 하나의 규모는 수천에서 수만 노드이므로 충분하다.

## Ledger — SQLite (운영)

| 테이블 | 내용 |
|---|---|
| `tasks` | id, goal_id(→Canon), title, state, crew_role, priority, attempts, budget |
| `runs` | Crew 실행 하나. 입력 컨텍스트, 출력, 토큰·시간, 결과 |
| `proposals` | Crew가 낸 Canon 변경안 (diff). Inscribe 전까지 대기한다 |
| `events` | 모든 상태 전이의 append-only 로그. TUI 타임라인의 원천 |
| `budget` | World·Voyage별 시간·토큰·비용 한도와 사용량 |

Ledger는 파생 데이터가 아니므로 백업 대상이다. 다만 Task가 끝나 **세계에 의미 있는 결과**를 남기면,
그 결과는 반드시 Canon으로 승격된다(Observation, Decision, Artifact). Ledger만 기억하는 진실은 없어야 한다.

## 왜 그래프 DB가 아닌가

- 그래프는 **데이터 모델**이지 반드시 별도 엔진일 필요는 없다. Canon 자체가 그래프(파일 = 노드, 관계 = 엣지)다.
- 단일 사용자 로컬 TUI 에이전트에게 서버형 DB는 운영 부담이고, 임베디드 그래프 DB 생태계는 아직 유동적이다.
- SQLite 하나로 Index와 Ledger를 모두 처리하면 배포는 바이너리 하나와 `.theseus/` 디렉터리 하나로 끝난다.
- **확장 지점**: 형식 추론(OWL)이나 SHACL 검증이 필요해지면 Canon → RDF 투영기를 붙여 임베디드 트리플스토어에 싣는다.
  Index와 마찬가지로 파생 데이터이므로 정본 구조는 바뀌지 않는다. ([열린 질문 Q3](../open-questions.md))
