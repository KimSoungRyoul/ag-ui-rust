---
title: Documentation versions
description: Choose the Rust SDK guide that matches your dependency version.
---

Choose the guide that matches your `Cargo.lock`. You can switch versions from
the dropdown in the header while staying on the same page.

## 1.0.0-alpha.4 · SDK prerelease

This release adds stored request decoding, event header inspection and
[joining a conversation from a saved position](https://github.com/KimSoungRyoul/ag-ui-rust/blob/main/docs/protocol-boundary.md#joining-a-stored-stream).
The prefix `1.0.0` identifies the AG-UI specification and `alpha.4` is the SDK
version. Pin both crates with `=1.0.0-alpha.4` to select this prerelease.

## 1.0.0 · stable

The [1.0.0 guide](/ag-ui-rust/v1.0.0/start/) covers AG-UI 1.0, detached
runs and the A2UI companion crate.
See the [migration notes](https://github.com/KimSoungRyoul/ag-ui-rust/blob/v1.0.0/docs/migration-0.5.md#changes-in-100)
when moving from alpha.3.

## 0.5.0-alpha.3 · previous prerelease

AG-UI 1.0 plus A2UI streaming corrections, renderer validation, and form
snapshots. A2UI's AG-UI adapter is now an explicit feature.
[Open the alpha.3 guide](/ag-ui-rust/v0.5.0-alpha.3/start/) or read the
[migration notes](https://github.com/KimSoungRyoul/ag-ui-rust/blob/main/docs/migration-0.5.md).

## 0.5.0-alpha.2 · previous prerelease

AG-UI 1.0 events, structured tool results, and new run outcomes, with the Rust
1.85 dependency fix. The [alpha.2 guide](/ag-ui-rust/v0.5.0-alpha.2/start/) preserves
that release's A2UI APIs and default features.

## 0.4.5 · previous stable

The previous conversation and A2UI APIs. [Open the 0.4.5 guide](/ag-ui-rust/v0.4.5/start/).
These pages are frozen from the [`v0.4.5` tag](https://github.com/KimSoungRyoul/ag-ui-rust/tree/v0.4.5/website/src/content/docs).

## 0.5.0-alpha.1 · superseded

The initial 0.5 candidate can fail with fresh Rust 1.85 dependency resolution.
Use 1.0.0 for new projects. The [alpha.1 guide](/ag-ui-rust/v0.5.0-alpha.1/start/)
remains available for existing pins.
