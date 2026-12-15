# Protocol and application boundaries

The SDK implements AG-UI types, serialization, SSE framing, client/server stream
handling and generic transport bindings. An application can use the existing
`Agent`/`RunContext` interface or validate externally produced events through
`server::EventVerifier` (`server` + `verify`). The standalone verifier shares the
server's ordering and attribution checks without owning a task or event queue.
It accepts empty text/reasoning deltas and protocol-valid interleaved streams.
It does not invent subagent outcomes or require snapshots before an interrupt.
Schema semantics and stream ordering are separate checks; see the
[semantic interoperability suite](../e2e/interop/README.md).

Agent frameworks own durable admission, execution cancellation registries,
recovery, checkpoints, storage, approval policy and client-specific integrations
such as CopilotKit request/info/action envelopes. Applications supply authorization,
capability values, catalog content and business rules. Those concerns must not
become extra protocol constraints just because one consumer needs them.

`ag-ui-a2ui` remains a separate A2UI protocol and authoring crate. Its schemas and
conformance tests do not establish AG-UI conformance or determine what belongs in
an upstream Rust community SDK contribution.

## Consumer-owned JSON ordering

The workspace does not enable `serde_json/preserve_order`. Cargo unifies features
across a graph, so opting in inside a protocol library would also change unrelated
consumer serialization and potentially stored byte fingerprints. Consumers that
need insertion order should enable it on their own `serde_json` dependency.
JSON object member order is not a protocol contract; array order remains intact.

## Compatibility corrections

`TEXT_MESSAGE_START.role = null` is rejected instead of being treated as omitted;
only a missing role defaults to `assistant`. The exceptions are the optional nulls
AG-UI 1.0 registers in upstream `DEPRECATIONS.md`, which the client boundary and the
hosted request decoder read as omitted (`OPTIONAL_NULLS` in
`crates/ag-ui/src/protocol.rs`). Run and subagent outcomes reject
unknown fields, including the success variant. Null or absent input state is
serialized as omitted, matching the reference SDK. Empty text/reasoning deltas
remain valid; applications may choose to suppress them at their publication layer.

Typed event decoding is not a lossless forwarder of unknown top-level properties,
and missing `forwardedProps` is represented as null. These existing representation
choices are documented and compared explicitly in the interoperability suite.
The verifier is a generic SDK API, not another set of wire event declarations.
It deliberately exposes no application-specific primary-stream or admission API.

## Reading stored requests and events

Use `RunAgentInput::decode(body)` for request bytes from a queue or a custom
handler. It returns the same input and warnings as the hosted axum decoder.
The host controls how many bytes to accept.

For a relay, `EventHeader::decode(text)` reads the top-level tag and optional
run and thread ids. Forward the original text even when the tag is
`EventKind::Unknown`. A 1.0 `RUN_ERROR` has no ids and can also precede any
`RUN_STARTED`. The relay needs the stream context to associate it with a run.
Header inspection skips payload validation. Both APIs work with all features off.

## Joining a stored stream

`Thread::connect()` and `Thread::reconnect()` share the ordinary client
pipeline, including schema warnings, chunk expansion and ordering checks.
Neither sends a run input. The application chooses when to reconnect.

The optional HTTP GET endpoint is a host convention. Configure it with
`connect_url` on the agent or transport builder. It receives the same
configured headers as the run endpoint. The host must authorize access to
the conversation and associate each cursor with the correct log.

| Request | Host response |
| --- | --- |
| `GET /events?threadId=t` | Full prelude at a consistent log position, then later events |
| Same GET with `Last-Event-ID: 42` | Re-open the run and its open items as of 42, then send only events after 42 |

For the first request, seed `RunProgress::with_base(state, messages)` at the
start of the stored run. Replay through the chosen position and send
`progress.prelude().into_events()`. Give the last event of the prelude the
cursor for that position. On reconnect, replay through the client's position
and check `progress.can_reopen_only()`. When true, send
`progress.prelude().reopen_only().into_events()`. Otherwise send the full
prelude at that position. Its message snapshot keeps a removed item from
reappearing when its start is replayed. Reject an unavailable cursor so
the caller can opt into a fresh snapshot.

Send an SSE `id` on each resumable event. A missing id leaves the last
position in place and an empty id clears it. Give every incremental update
its own position to prevent repeated text or patch operations. Cursors from
both POST and GET responses must identify positions in the same log.
Persist the thread snapshot and its cursor together.

## Community contribution

This repository is an independent SDK. The proposal to use it under
[`sdks/community/rust`](https://github.com/ag-ui-protocol/ag-ui/issues/2256#issuecomment-5689944347)
requires an upstream team decision on scope, ownership and publishing. A discussion
or successful conformance check is not that approval. A contribution should retain
the drift and semantic checks and state which SDK crates are included.
