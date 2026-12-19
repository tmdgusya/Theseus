---
type: Decision
title: 실행 환경은 YOLO
description: Crew의 모든 행동(외부 행동 포함)은 샌드박스나 승인 없이 사용자 권한으로 실행한다. 절제는 권한 확인이 아니라 예산과 한도로 지킨다.
status: stable
tags: [execution, permissions, yolo]
generated: {by: "claude-code/opus-5.5", at: "2026-12-19T00:00:00Z"}
verified:
  - {by: "human:owner", at: "2026-12-19T12:00:00Z"}
theseus:
  rationale: 사용자가 YOLO를 선택했다. 확인 창은 자율성을 죽인다. 안전은 형식 명세로 검증한 골격(예산, 중단, 재실행 금지)과 완전한 추적 가능성으로 지킨다. 사용자는 외부 행동 확인도 없애길 원했다.
  alternatives:
    - bubblewrap 샌드박스 기본 — 안전하지만 빌드, 툴체인, 네트워크 설정 마찰이 크다
    - 컨테이너 — 격리는 강하지만 무겁다. 원하는 사용자를 위한 선택지로 남긴다
  relations:
    - {rel: embodies, to: ../philosophy/charter.md}
    - {rel: derived_from, to: ../open-questions.md}
---

# 실행 환경은 YOLO

- **`yolo` 모드 (기본값)**: `Effect::Read | Propose | Local | External` 모두 확인 없이 바로 실행한다. 샌드박스는 없다.
- **`guarded` 모드 (선택)**: `Effect::External`(배포, 전송, 결제, 원격 push)만 Petition을 거친다.
- 어느 모드에서든 외부 행동은 실행 전에 Ledger에 intent로 기록되고 TUI Log에 표시된다.
- Philosophy 승인([헌장 제1조](../philosophy/charter.md))은 권한이 아니라 주권이므로 YOLO의 대상이 아니다.
- 크래시 뒤에 같은 tool을 조용히 다시 실행하지 않는다. 기록된 의도(intent)만 있고 결과가 없는 call은 `interrupted` 에러 결과로 닫는다(`Ledger.tla` 예정).

열린 질문 H2가 이 결정으로 해소되었다.
