# Log

## 2026-12-19

- Decision: 미결 질문 L1(일지의 밀도)은 추천안 채택. [항해일지 §7](architecture/logbook.md).

- Creation: [항해일지](architecture/logbook.md)와 결정 [Theseus는 항해일지를 쓴다](decisions/2026-12-19-logbook.md). 출처 인용 의무, 엔진이 찍는 서명과 꿈 표시(☾), 정정은 덧붙이기, 당직이 끝나면 Canon에 봉인. host API `log`, 온톨로지 `Logbook`, TUI 일지 뷰. `spec/Logbook.tla` TLC 통과, 변형 6개 검출. 미결 질문 L1 추가.

- Verification: 결정 [공상 과제는 현실에 닻을 내린다](decisions/2026-12-19-fantasy-tasks.md)를 사용자가 승인, stable로.

- Creation: [공상 과제와 계보](architecture/fantasy-tasks.md)와 결정(draft). 철학팀(배·실·설계도·비판자) 네 명의 독립 제안을 종합. 실행의 기원 `origin`(waking/dream/gate)과 판자 벡터 `plank_set`을 Ledger에 추가, Improvement에 `motivated_by`·`practice_evidence`·`gate_evidence` 분리, `theseus why`. `spec/Fantasy.tla` TLC 통과, 변형 8개 검출. D2 해결, D3 추가.

- Creation: [꿈](architecture/dreaming.md)과 결정 [자기 개선은 꿈에서 한다](decisions/2026-12-19-dreaming.md). 논문 조사(DreamCoder, Sleep-time Compute, ACE, Auto-Dreamer, LMs Need Sleep, GEPA, Darwin Gödel Machine, Managed Agents dreaming)를 철학으로 걸러 다섯 단계(되새김·추상화·연습·예지·보고)로 정리. 평가 세트를 연습/시험으로 분리. 온톨로지에 `Dream` 추가. `spec/Dreaming.tla` TLC 통과, 변형 6개 검출. 미결 질문 D1, D2 추가.

- Creation: [자기 개선](architecture/self-improvement.md)과 결정 [Theseus는 자기 자신을 개선한다, 용골만 빼고](decisions/2026-12-19-self-improvement.md). 헌장 제8조 용골 신설(사용자 결정: 선체는 주권식으로 시작하되 사용자가 언제든 YOLO식을 고를 수 있음). 온톨로지에 `Procedure`, `Improvement` 추가. `spec/SelfImprove.tla` TLC 통과(104,120 상태), 변형 5개 검출. 미결 질문 R1, R2 추가.

- Creation: [엔진은 Rust로 새로 짓고, code mode만 둔다](decisions/2026-12-19-codemode-engine.md). [Harness Engine](architecture/harness-engine.md)을 code mode 기준으로 다시 설계(철학에서 도출한 규칙, host API와 효과 등급, 저널 재생, host 호출 단위 정책). `spec/Journal.tla` TLC 통과(17,821 상태), 변형 4개 검출. 미결 질문 F4, H6 추가.

- Update: 사용자 검증(`human:owner`)으로 세계관, 철학 세 원리, 헌장, 온톨로지, 아키텍처, 하네스 결정을 stable로 올림. 미결 질문(open-questions.md)은 draft로 유지.

- Update: [TUI](architecture/tui.md)에 시각 정체성 추가 — 달을 가르는 검은 돛 실루엣, 점자·블록 렌더러, 팔레트 다섯 종, Genesis가 배를 짓는 연출. 시안은 docs/tui.html.

- Update: 헌장 제6조 개정 — YOLO 모드에서는 외부 행동도 확인하지 않음, `guarded` 모드는 선택. YOLO·TLA+ 결정을 사용자가 검증(stable). 형식 기반을 사용자 World에도 적용하는 것을 확인.

- Creation: 최상위 아키텍처(overview.md)와 시각화 페이지(docs/architecture.html).

- Creation: 다이달로스의 설계도(형식 기반 원리), 헌장 제7조 신설, 제6조를 YOLO로 개정(사용자 지시), 조항별 TLA+ 성질 연결. `spec/AgentLoop.tla`, `spec/Canon.tla` TLC 통과. 결정: YOLO 실행, TLA+ 근간. 온톨로지에 `Specification` 타입과 `formalizes` 관계 추가. Logician Crew 추가.

- Creation: Harness Engine 설계(provider-agnostic, pi 계열 층 구조), Rust 결정. 열린 질문 Q1 해소, H1–H5 추가.
- Creation: 세계관 초안 작성. 철학(배·실·헌장), 메타 모델, 관계 어휘, World 번들 구조, 저장소·경작 루프·Crew·TUI 아키텍처, 열린 질문.
