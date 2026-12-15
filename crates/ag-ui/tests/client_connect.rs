//! A join reads the same stream pipeline without starting or answering a run.
#![cfg(feature = "client")]

use std::collections::VecDeque;
use std::sync::Mutex;

use ag_ui::client::transport::{ReplayTransport, Transport, TransportFuture, TransportStream};
use ag_ui::client::{Error, RunEnd, SubmissionStatus, Thread, Update};
use ag_ui::{Event, Interrupt, Message, PatchOperation, RunAgentInput, TextMessageRole, ThreadId};
use futures_util::{StreamExt, stream};
use serde_json::json;

#[derive(Default)]
struct Log {
    streams: Mutex<VecDeque<TransportStream>>,
    joins: Mutex<Vec<(ThreadId, Option<String>)>>,
    runs: Mutex<Vec<RunAgentInput>>,
}

impl Log {
    fn new(streams: impl IntoIterator<Item = TransportStream>) -> Self {
        Self {
            streams: Mutex::new(streams.into_iter().collect()),
            ..Default::default()
        }
    }

    fn next(&self) -> TransportFuture {
        let stream = self
            .streams
            .lock()
            .unwrap()
            .pop_front()
            .expect("unexpected dispatch");
        Box::pin(async { Ok(stream) })
    }
}

impl Transport for Log {
    fn run(&self, input: RunAgentInput) -> TransportFuture {
        self.runs.lock().unwrap().push(input);
        self.next()
    }

    fn connect(&self, thread_id: ThreadId, after: Option<String>) -> TransportFuture {
        self.joins.lock().unwrap().push((thread_id, after));
        self.next()
    }
}

fn typed(events: impl IntoIterator<Item = Event>) -> TransportStream {
    TransportStream::typed(stream::iter(events.into_iter().map(Ok).collect::<Vec<_>>()))
}

fn located(events: impl IntoIterator<Item = (Event, &'static str)>) -> TransportStream {
    let frames: Vec<_> = events
        .into_iter()
        .map(|(e, id)| Ok((e, Some(id.to_owned()))))
        .collect();
    TransportStream::typed_with_cursors(stream::iter(frames))
}

#[tokio::test]
async fn a_run_only_transport_refuses_a_join_without_falling_back_to_run() {
    let transport = ReplayTransport::new([]);
    let mut thread = Thread::new(transport.clone(), "t");
    let updates: Vec<_> = thread.connect().unwrap().collect().await;
    assert!(matches!(
        &updates[..],
        [
            Update::Error(Error::Unsupported(_)),
            Update::Done(RunEnd::Failed { .. })
        ]
    ));
    assert!(transport.last_request().is_none());
    assert!(thread.messages().is_empty());
    assert!(thread.reconnect().is_err());
}

#[tokio::test]
async fn joining_is_lazy_and_observes_sequential_runs_without_consuming_local_ids() {
    let log = Box::new(Log::new([
        typed([
            Event::run_started("t", "first"),
            Event::messages_snapshot([Message::user("u", "question")]),
            Event::run_finished_interrupt("t", "first", [Interrupt::new("i", "confirm")]),
            Event::run_started("t", "second"),
            Event::text_message_chunk(Some("m".into()), Some("answer".into())),
            Event::run_finished_success("t", "second"),
        ]),
        typed([
            Event::run_started("t", "reserved"),
            Event::run_finished_success("t", "reserved"),
        ]),
    ]));
    let mut thread = Thread::<_>::builder(&log, "t")
        .id_generator(|| panic!("unexpected local id"))
        .build()
        .unwrap();
    thread.set_next_run_id("reserved");
    drop(thread.connect().unwrap());
    assert!(log.joins.lock().unwrap().is_empty());
    let report = thread.connect().unwrap().collect_report().await;
    assert_eq!(report.end, RunEnd::Success { result: None });
    assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
    assert_eq!(report.runs.len(), 2);
    assert!(report.runs.iter().all(|run| !run.requested));
    assert!(matches!(report.runs[0].end, RunEnd::Interrupted { .. }));
    assert!(thread.interrupts().is_empty());
    assert_eq!(thread.applier().text_of("m"), Some("answer"));
    assert!(thread.snapshot().run_ids.is_empty());
    assert!(log.runs.lock().unwrap().is_empty());
    assert_eq!(*log.joins.lock().unwrap(), [(ThreadId::new("t"), None)]);
    assert!(thread.run().unwrap().collect_report().await.runs[0].requested);
    assert_eq!(log.runs.lock().unwrap()[0].run_id, "reserved");
}

#[tokio::test]
async fn a_cursor_follows_application_instead_of_decoding_or_warning_delivery() {
    let frames = [
        (
            json!({"type":"RUN_STARTED","threadId":"t","runId":"r"}),
            "start",
        ),
        (
            json!({"type":"STATE_SNAPSHOT","snapshot":{"a":1},"newField":true}),
            "applied",
        ),
        (json!({"type":"FUTURE"}), "dropped"),
        (
            json!({"type":"STATE_DELTA","delta":[{"op":"remove","path":"/missing"}]}),
            "failed patch",
        ),
        (
            json!({"type":"TEXT_MESSAGE_CONTENT","messageId":"unknown","delta":"bad"}),
            "out of order",
        ),
    ];
    let source = TransportStream::json_with_cursors(stream::iter(
        frames
            .into_iter()
            .map(|(value, cursor)| Ok((value, Some(cursor.to_owned())))),
    ));
    let mut thread = Thread::new(Log::new([source]), "t");
    let mut run = thread.connect().unwrap();
    assert!(matches!(run.next().await, Some(Update::Warning(_))));
    assert_eq!(run.thread().cursor(), Some("start"));
    assert!(matches!(run.next().await, Some(Update::State(_))));
    assert_eq!(run.thread().cursor(), Some("applied"));
    assert!(matches!(run.next().await, Some(Update::Warning(_))));
    assert!(matches!(
        run.next().await,
        Some(Update::Error(Error::Patch { .. }))
    ));
    assert!(matches!(
        run.next().await,
        Some(Update::Error(Error::Protocol(_)))
    ));
    assert!(matches!(
        run.collect_report().await.end,
        RunEnd::Failed { .. }
    ));
    assert_eq!(thread.cursor(), Some("applied"));
    assert_eq!(thread.raw_state(), &json!({"a":1}));
}

#[tokio::test]
async fn a_cursor_survives_an_interruption_and_snapshot_and_can_be_reset() {
    let log = Log::new([
        located([
            (Event::run_started("t", "r"), "start"),
            (
                Event::text_message_start("m", TextMessageRole::Assistant),
                "open",
            ),
            (Event::text_message_content("m", "A"), "position/a"),
        ])
        .enforced(),
        typed([Event::run_started("t", "r")]),
        located([
            (Event::run_started("t", "r"), "resume"),
            (
                Event::text_message_start("m", TextMessageRole::Assistant),
                "reopened",
            ),
            (Event::text_message_content("m", "B"), "position/b"),
            (Event::text_message_end("m"), "closed"),
            (Event::run_finished_success("t", "r"), ""),
        ]),
    ]);
    let mut thread = Thread::new(&log, "t");
    thread.set_next_run_id("r");
    assert!(matches!(
        thread.run().unwrap().collect_report().await.end,
        RunEnd::Failed { .. }
    ));
    let saved = serde_json::to_vec(&thread.snapshot()).unwrap();
    let mut thread = Thread::<_>::restore(&log, serde_json::from_slice(&saved).unwrap()).unwrap();
    assert_eq!(thread.cursor(), Some("position/a"));
    // A reconnect that drops again in the id-less prelude stays retryable.
    let report = thread.reconnect().unwrap().collect_report().await;
    assert!(matches!(report.end, RunEnd::Failed { .. }));
    assert_eq!(thread.cursor(), Some("position/a"));
    let report = thread.reconnect().unwrap().collect_report().await;
    assert_eq!(report.end, RunEnd::Success { result: None });
    assert!(!report.runs[0].requested);
    assert_eq!(thread.applier().text_of("m"), Some("AB"));
    assert_eq!(thread.cursor(), None);
    assert!(thread.reconnect().is_err());
    assert_eq!(log.runs.lock().unwrap().len(), 1);
    assert_eq!(
        *log.joins.lock().unwrap(),
        [
            ("t".into(), Some("position/a".to_owned())),
            ("t".into(), Some("position/a".to_owned())),
        ]
    );
}

#[tokio::test]
async fn joins_can_observe_a_paused_thread_but_never_settle_a_resume_submission() {
    let question = Interrupt::new("i", "confirm");
    let log = Log::new([
        typed([
            Event::run_started("t", "first"),
            Event::run_finished_interrupt("t", "first", [question.clone()]),
        ]),
        typed([Event::run_started("t", "answer")]),
        typed([
            Event::run_started("t", "answer"),
            Event::run_finished_success("t", "answer"),
        ]),
        typed([Event::run_error("failed before start")]),
    ]);
    let mut thread = Thread::new(&log, "t");
    let paused = thread.connect().unwrap().collect_report().await;
    assert!(matches!(paused.end, RunEnd::Interrupted { .. }));
    assert_eq!(thread.interrupts(), std::slice::from_ref(&question));
    thread.set_next_run_id("answer");
    thread
        .resume(&question, true)
        .unwrap()
        .collect_report()
        .await;
    assert_eq!(
        thread.submission().unwrap().status,
        SubmissionStatus::Unconfirmed
    );
    let report = thread.connect().unwrap().collect_report().await;
    assert!(!report.runs[0].requested);
    assert_eq!(report.diagnostics[0].kind, "warning");
    assert_eq!(thread.interrupts(), [question]);
    let failed = thread.connect().unwrap().collect_report().await;
    assert!(matches!(failed.end, RunEnd::Failed { .. }));
    assert!(!failed.runs[0].requested);
    assert_eq!(
        thread.submission().unwrap().status,
        SubmissionStatus::Unconfirmed
    );
    assert_eq!(log.runs.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_join_checks_thread_identity_even_with_verification_disabled() {
    let transport = Log::new([
        located([(Event::run_started("other", "r"), "wrong")]),
        located([(
            Event::state_delta([PatchOperation::add("/x", 1)]),
            "missing start",
        )]),
        located([
            (Event::run_started("t", "r"), "accepted"),
            (Event::run_finished_success("t", "other"), "wrong end"),
        ]),
    ]);
    let mut thread = Thread::new(transport, "t");
    thread.set_verify(false);
    for expected in [None, None, Some("accepted")] {
        let report = thread.connect().unwrap().collect_report().await;
        assert!(matches!(report.end, RunEnd::Failed { .. }));
        assert_eq!(report.diagnostics[0].kind, "protocol");
        assert_eq!(thread.raw_state(), &json!({}));
        assert_eq!(thread.cursor(), expected);
    }
}

/// Exercise both sides of a transport boundary at every cut in the same
/// log, including restoration while a parentless call has partial arguments.
#[cfg(feature = "server")]
#[tokio::test]
async fn resuming_a_saved_prefix_matches_an_uninterrupted_reader_at_every_cut() {
    use ag_ui::server::RunProgress;
    let events = vec![
        Event::run_started("t", "r"),
        Event::state_snapshot(json!([1])),
        Event::activity_snapshot("a", "work", Default::default()),
        Event::activity_delta("a", "work", [PatchOperation::add("/count", 1)]),
        Event::text_message_chunk(Some("text".into()), Some("Hel".into())),
        Event::text_message_chunk(None, Some("lo".into())),
        Event::tool_call_chunk(Some("c".into()), Some("search".into()), Some("{".into())),
        Event::tool_call_chunk(None, None, Some("}".into())),
        Event::tool_call_result("result", "c", "ok"),
        Event::state_delta([PatchOperation::add("/-", 2)]),
        Event::run_finished_success("t", "r"),
    ];
    let mut full = Thread::new(Log::new([typed(events.clone())]), "t");
    let whole = full.connect().unwrap().collect_report().await;
    assert!(whole.diagnostics.is_empty(), "{whole:?}");
    for cut in 1..events.len() {
        let (prefix, suffix) = events.split_at(cut);
        let mut progress = RunProgress::with_base(json!({}), []);
        progress.replay(prefix).unwrap();
        assert!(progress.can_reopen_only());
        let mut tail = progress.prelude().reopen_only().into_events();
        tail.extend_from_slice(suffix);
        let log = Log::new([
            located(
                progress
                    .prelude()
                    .into_events()
                    .into_iter()
                    .map(|e| (e, "cut")),
            )
            .enforced(),
            typed(tail).enforced(),
        ]);
        let mut thread = Thread::new(&log, "t");
        let incomplete = thread.connect().unwrap().collect_report().await;
        assert!(matches!(incomplete.end, RunEnd::Failed { .. }));
        let mut thread = Thread::<_>::restore(&log, thread.snapshot()).unwrap();
        let report = thread.reconnect().unwrap().collect_report().await;
        assert_eq!(report.end, whole.end, "cut {cut}: {report:?}");
        assert!(report.diagnostics.is_empty(), "cut {cut}: {report:?}");
        assert_eq!(thread.messages(), full.messages(), "cut {cut}");
        assert_eq!(thread.raw_state(), full.raw_state(), "cut {cut}");
    }
}

#[tokio::test]
async fn reconnecting_preserves_the_ownership_of_messages_omitted_from_the_prelude() {
    let log = Log::new([
        located([
            (Event::run_started("t", "r"), "start"),
            (
                Event::activity_snapshot("a", "search", Default::default())
                    .with_subagent_run_id("owner"),
                "held",
            ),
        ]),
        typed([
            Event::run_started("t", "r"),
            Event::activity_delta("a", "search", [PatchOperation::add("/count", 2)])
                .with_subagent_run_id("other"),
            Event::run_finished_success("t", "r"),
        ]),
    ]);
    let mut thread = Thread::new(log, "t");
    thread.connect().unwrap().collect_report().await;
    let report = thread.reconnect().unwrap().collect_report().await;
    assert!(matches!(report.end, RunEnd::Failed { .. }), "{report:?}");
    assert_eq!(report.diagnostics[0].kind, "protocol");
    let Message::Activity(a) = &thread.messages()[0] else {
        panic!()
    };
    assert!(a.content.is_empty());
}

#[tokio::test]
async fn a_translated_frame_is_acknowledged_only_after_its_last_event() {
    let frames = [
        (
            json!({"type":"RUN_STARTED","threadId":"t","runId":"r"}),
            "start",
        ),
        (json!({"type":"THINKING_START"}), "block"),
        // The compatibility boundary synthesizes a message start before the content.
        (
            json!({"type":"THINKING_TEXT_MESSAGE_CONTENT","delta":"idea"}),
            "text",
        ),
        (json!({"type":"THINKING_END"}), "end"),
    ];
    let source = TransportStream::json_with_cursors(stream::iter(
        frames
            .into_iter()
            .map(|(value, cursor)| Ok((value, Some(cursor.to_owned())))),
    ));
    let mut thread = Thread::new(Log::new([source]), "t");
    let mut run = thread.connect().unwrap();
    assert!(matches!(run.next().await, Some(Update::Warning(_))));
    assert_eq!(run.thread().cursor(), Some("start"));
    assert!(matches!(run.next().await, Some(Update::Warning(_))));
    assert!(matches!(run.next().await, Some(Update::Reasoning(_))));
    assert_eq!(run.thread().cursor(), Some("block"));
    assert!(matches!(run.next().await,Some(Update::Reasoning(change)) if change.text == "idea"));
    assert_eq!(run.thread().cursor(), Some("text"));
    run.abort();
    assert_eq!(run.collect_report().await.end, RunEnd::Aborted);
    assert_eq!(thread.cursor(), Some("text"));
}

#[cfg(feature = "server")]
#[tokio::test]
async fn resuming_after_a_snapshot_dropped_an_open_item_does_not_restore_it() {
    let prefix = [
        Event::run_started("t", "r"),
        Event::text_message_start("a", TextMessageRole::Assistant),
        Event::text_message_content("a", "removed"),
        Event::messages_snapshot([Message::user("u", "keep")]),
    ];
    let suffix = [
        Event::text_message_content("a", "tail"),
        Event::text_message_end("a"),
        Event::run_finished_success("t", "r"),
    ];
    let mut progress = ag_ui::server::RunProgress::with_base(json!({}), []);
    progress.replay(&prefix).unwrap();
    assert!(!progress.can_reopen_only());
    let mut tail = progress.prelude().into_events();
    progress.replay(&suffix).unwrap();
    assert!(progress.can_reopen_only());
    tail.extend(suffix.clone());
    let log = Log::new([
        located(prefix.clone().into_iter().zip(["1", "2", "3", "4"])),
        typed(tail).enforced(),
    ]);
    let mut thread = Thread::new(log, "t");
    thread.connect().unwrap().collect_report().await;
    assert_eq!(thread.cursor(), Some("4"));
    let report = thread.reconnect().unwrap().collect_report().await;
    assert_eq!(report.end, RunEnd::Success { result: None });
    let mut full = Thread::new(Log::new([typed(prefix.into_iter().chain(suffix))]), "t");
    full.connect().unwrap().collect_report().await;
    assert_eq!(thread.messages(), [Message::user("u", "keep")]);
    assert_eq!(thread.messages(), full.messages());
}
