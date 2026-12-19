# Theseus

> 부품이 모두 바뀌어도 같은 배인가? — 테세우스의 배

Theseus는 사용자의 목표를 받아 **세계관(World)**을 만들고, 그 세계관을 떠받칠 **철학(Philosophy)**을 세우고,
그 위에 **온톨로지(Ontology)**를 쌓아 가는 자율형 AI 에이전트다.
Theseus는 이 지식과 계속 주고받으면서 프로젝트를 짓는다. 단기·장기 목표를 끊임없이 만들고 추적하며,
에이전트들(Crew)을 swarm으로 띄워 일을 맡긴다.
사용자는 TUI로 Theseus와 대화하면서 세계관이 어떻게 자라는지 지켜보고 함께 구상한다.

## 현재 단계: 세계관 설계

코드를 쓰기 전에 Theseus 자신의 세계관부터 정한다.
설계 문서는 [`world/`](world/index.md)에 있다. 이 디렉터리는 그대로 **OKF 0.3 번들**이어서,
Theseus가 앞으로 프로젝트마다 만들 World와 같은 형식을 따른다.

| 영역 | 문서 |
|---|---|
| 철학 | [테세우스의 배](world/philosophy/ship-of-theseus.md) · [아리아드네의 실](world/philosophy/ariadnes-thread.md) · [다이달로스의 설계도](world/philosophy/daedalus-blueprint.md) · [헌장](world/philosophy/charter.md) |
| 온톨로지 | [메타 모델](world/ontology/meta-model.md) · [관계 어휘](world/ontology/relations.md) · [World 번들 구조](world/ontology/world-bundle.md) |
| 아키텍처 | [**최상위 아키텍처**](world/architecture/overview.md) ([시각화](docs/architecture.html), [엔진](docs/engine.html), [꿈](docs/dreaming.html), [항해일지](docs/logbook.html)) · [지식 저장소](world/architecture/knowledge-store.md) · [경작 루프](world/architecture/cultivation-loop.md) · [Crew Swarm](world/architecture/crew-swarm.md) · [TUI](world/architecture/tui.md) ([디자인 시안](docs/tui.html)) · [자기 개선](world/architecture/self-improvement.md) · [꿈](world/architecture/dreaming.md) · [공상 과제와 계보](world/architecture/fantasy-tasks.md) · [항해일지](world/architecture/logbook.md) |
| 근간 | [형식 기반 (TLA+)](world/architecture/formal-foundation.md) · [`spec/`](spec/README.md) · [Harness Engine](world/architecture/harness-engine.md) · [결정: Rust + provider-agnostic](world/decisions/2026-12-19-rust-provider-agnostic-harness.md) |
| 열린 질문 | [open-questions](world/open-questions.md) |

## 핵심 결정 요약

- **Canon(정본) = OKF 번들 + git.** 사람과 에이전트가 함께 읽는 Markdown이 진실의 원천이다. git 히스토리는 "배의 판자 교체 기록"이 된다.
- **Ledger(장부) = SQLite.** 자주 바뀌는 작업·실행·이벤트 상태는 정본에 넣지 않는다.
- **Index(색인) = 파생 데이터.** 그래프 엣지, 전문 검색, 임베딩은 Canon에서 언제든 다시 만들 수 있다.
- **형식 명세가 근간이다.** 핵심 프로토콜은 TLA+로 먼저 쓰고 TLC로 검사한 뒤 구현한다. 헌장 조항은 명세의 불변식이다.
- **실행은 YOLO다.** 샌드박스도, 건별 승인도, 외부 행동 확인도 없다. 안전은 형식 검증한 골격(예산, 중단, 재실행 금지)으로 지킨다. 확인을 원하는 사용자를 위해 `guarded` 모드를 둔다.
- **Harness Engine은 provider-agnostic이다.** Rust로 직접 만들고, pi처럼 `ai → agent → app` 층으로 나눈다. 헌장은 hook으로 강제한다.
- **타입 있는 관계는 OKF 확장 키 `theseus:`에 둔다.** OKF 링크에는 타입이 없어서 확장 키를 쓴다. OKF는 모르는 키를 보존하라고 규정하므로 표준을 어기지 않는다.
