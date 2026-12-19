---
type: Ontology
title: World 번들 구조
description: Theseus가 사용자 프로젝트마다 만드는 OKF 번들의 표준 디렉터리 구조.
status: stable
tags: [okf, layout]
generated: {by: "claude-code/opus-5.5", at: "2026-12-19T00:00:00Z"}
verified:
  - {by: "human:owner", at: "2026-12-19T15:00:00Z"}
theseus:
  relations:
    - {rel: part_of, to: meta-model.md}
---

# World 번들 구조

사용자 프로젝트 하나 = World 하나 = git 저장소 하나(또는 그 안의 `world/` 디렉터리).

```
<world>/
├── index.md              # okf_version: "0.3", title, description
├── log.md
├── world.md              # type: World — Vision
├── philosophy/           # 정체성 층. 변경하려면 사용자 검증 필요
│   ├── index.md
│   ├── principles/*.md   # type: Principle
│   ├── charter.md        # type: Charter
│   └── non-goals/*.md    # type: Non-Goal
├── ontology/             # 지식 층: 도메인 정의
│   ├── index.md
│   ├── kinds/*.md        # type: Kind
│   └── relations.md      # World 전용 관계 어휘 (선택)
├── atlas/                # 지식 층: 도메인 인스턴스 (Kind별 하위 디렉터리)
│   └── <kind>/*.md       # type: <Kind title>
├── thread/               # 항해 층: 목표 계보
│   ├── index.md
│   ├── epochs/*.md       # type: Goal, horizon: epoch
│   └── voyages/*.md      # type: Goal, horizon: voyage
├── decisions/*.md        # type: Decision
├── observations/*.md     # type: Observation
├── risks/*.md            # type: Risk
├── specs/*.md            # type: Specification (resource → *.tla)
├── retros/*.md           # type: Retrospective
└── crew/*.md             # type: Crew Role (World가 기본 Crew를 덮어쓸 때)
```

- **Concept ID = 경로**(OKF 규칙). 그래서 파일 이동은 ID 변경이다.
  Theseus는 파일을 옮기는 대신 새 파일을 만들고 옛 파일을 `superseded_by`로 연결한다([판자 원칙](../philosophy/ship-of-theseus.md)).
- 파일명은 `kebab-case` slug를 쓰고, 날짜가 의미 있는 경우 `2026-12-19-` 접두사를 붙인다(decisions, observations, retros).
- `.theseus/`는 번들 밖의 운영 데이터 디렉터리로, git에 넣지 않는다. Ledger와 Index가 여기에 산다.
