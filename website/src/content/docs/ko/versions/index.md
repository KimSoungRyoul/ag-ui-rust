---
title: 문서 버전 선택
description: 사용하는 Rust SDK 버전에 맞는 가이드를 선택합니다.
---

애플리케이션의 `Cargo.lock`에 기록된 버전에 맞는 문서를 선택하세요. 헤더의
드롭다운에서 버전을 바꾸면 현재 보고 있는 페이지에 그대로 머무릅니다.

## 1.0.0-alpha.4 · SDK 프리릴리스

저장된 요청을 해석하고 이벤트 헤더를 읽거나
[마지막으로 적용한 이벤트부터 대화에 다시 연결](https://github.com/KimSoungRyoul/ag-ui-rust/blob/main/docs/protocol-boundary.md#joining-a-stored-stream)할 수 있습니다.
앞의 `1.0.0`은 AG-UI 규격 버전이고 `alpha.4`는 SDK 버전입니다.
이 프리릴리스를 사용하려면 두 크레이트의 버전을 `=1.0.0-alpha.4`로 고정하세요.

## 1.0.0 · 안정 버전

[1.0.0 가이드](/ag-ui-rust/ko/v1.0.0/start/)는 AG-UI 1.0, 클라이언트 연결과
독립적으로 실행할 수 있는 run, A2UI companion crate를 다룹니다. alpha.3에서 업그레이드할 때는
[마이그레이션 문서](https://github.com/KimSoungRyoul/ag-ui-rust/blob/v1.0.0/docs/migration-0.5.md#changes-in-100)를 참고하세요.

## 0.5.0-alpha.3 · 이전 프리릴리스

AG-UI 1.0과 A2UI 스트리밍 수정, renderer 메시지 검증, 폼 snapshot을 다룹니다.
A2UI의 AG-UI adapter는 이제 feature로 명시적으로 활성화합니다.
[alpha.3 가이드](/ag-ui-rust/ko/v0.5.0-alpha.3/start/)와
[마이그레이션 노트](https://github.com/KimSoungRyoul/ag-ui-rust/blob/main/docs/migration-0.5.md)를 보세요.

## 0.5.0-alpha.2 · 이전 프리릴리스

AG-UI 1.0 이벤트, 구조화된 도구 결과, 새 run 결과와 Rust 1.85 의존성 수정을 포함합니다.
[alpha.2 가이드](/ag-ui-rust/ko/v0.5.0-alpha.2/start/)는 해당 릴리스의 A2UI API와
기본 feature를 보존합니다.

## 0.4.5 · 이전 안정 버전

기존 대화·A2UI API를 설명합니다. [0.4.5 가이드](/ag-ui-rust/ko/v0.4.5/start/)는
[`v0.4.5` 태그](https://github.com/KimSoungRyoul/ag-ui-rust/tree/v0.4.5/website/src/content/docs)의
문서를 보존했습니다.

## 0.5.0-alpha.1 · 교체됨

초기 0.5 후보 버전은 새 Rust 1.85 의존성 해석 시 빌드에 실패할 수 있습니다.
새 프로젝트에는 1.0.0을 사용하세요. 기존 pin을 위한
[alpha.1 가이드](/ag-ui-rust/ko/v0.5.0-alpha.1/start/)는 유지합니다.
