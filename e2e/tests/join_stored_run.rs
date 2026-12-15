//! A POST reader that disconnects and a second window that joins later
//! must converge on the same conversation without starting another run.

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use ag_ui::client::{HttpAgent, RunEnd};
use ag_ui::server::RunProgress;
use ag_ui::{
    Event, EventHeader, EventKind, EventType, Message, PatchOperation, RunAgentInput,
    SSE_MEDIA_TYPE, TextMessageRole,
};
use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, Uri, header};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use serde_json::json;

const CUT: usize = 6;

struct Log {
    request: OnceLock<Bytes>,
    events: Vec<String>,
}

fn encode(event: Event) -> String {
    serde_json::to_string(&event).unwrap()
}

fn frames(events: &[String], offset: usize) -> String {
    events
        .iter()
        .enumerate()
        .map(|(index, text)| format!("id: {}\ndata: {text}\n\n", offset + index + 1))
        .collect()
}

async fn start(State(log): State<Arc<Log>>, body: Bytes) -> impl IntoResponse {
    log.request.set(body).expect("only one POST");
    // The HTTP response ends early, with the message still open.
    (
        [(header::CONTENT_TYPE, SSE_MEDIA_TYPE)],
        frames(&log.events[..CUT], 0),
    )
}

async fn join(State(log): State<Arc<Log>>, uri: Uri, headers: HeaderMap) -> impl IntoResponse {
    assert_eq!(uri.query(), Some("threadId=t"));
    let (input, warnings) = RunAgentInput::decode(log.request.get().unwrap()).unwrap();
    assert!(warnings.is_empty());
    let mut progress = RunProgress::with_base(input.state, input.messages);
    for text in &log.events[..CUT] {
        progress
            .observe(&serde_json::from_str(text).unwrap())
            .unwrap();
    }
    let mut prelude = progress.prelude();
    let resumed = headers.get("last-event-id");
    if let Some(id) = resumed {
        assert_eq!(id.to_str().unwrap().parse::<usize>().unwrap(), CUT);
        if progress.can_reopen_only() {
            prelude = prelude.reopen_only();
        }
    }
    let mut body = String::new();
    let events = prelude.into_events();
    assert!(matches!(events.first(), Some(Event::RunStarted(_))));
    let count = events.len();
    for (i, event) in events.into_iter().enumerate() {
        if i + 1 == count && resumed.is_none() {
            body.push_str(&format!("id: {CUT}\n"));
        }
        body.push_str(&format!("data: {}\n\n", encode(event)));
    }
    // The relay can identify boundaries and forward every stored record
    // unchanged, including a newer producer's unknown event.
    let tail = &log.events[CUT..];
    let first = EventHeader::decode(&tail[0]).unwrap();
    assert!(matches!(first.kind, EventKind::Unknown(_)));
    let end = EventHeader::decode(tail.last().unwrap()).unwrap();
    assert_eq!(end.kind, EventKind::Known(EventType::RunFinished));
    assert_eq!(end.run_id.as_ref(), Some(&input.run_id));
    body.push_str(&frames(tail, CUT));
    ([(header::CONTENT_TYPE, SSE_MEDIA_TYPE)], body)
}

#[tokio::test]
async fn a_resumed_post_and_a_fresh_get_see_the_same_stored_run() {
    let log = Log {
        request: OnceLock::new(),
        events: vec![
            encode(Event::run_started("t", "r")),
            encode(Event::state_delta([PatchOperation::add(
                "/steps/-", "start",
            )])),
            encode(Event::activity_snapshot("a", "work", Default::default())),
            encode(Event::activity_delta(
                "a",
                "work",
                [PatchOperation::add("/done", false)],
            )),
            encode(Event::text_message_start("m", TextMessageRole::Assistant)),
            encode(Event::text_message_content("m", "Hel")),
            r#"{"type":"FUTURE_KIND","v":42}"#.to_string(),
            encode(Event::text_message_content("m", "lo")),
            encode(Event::text_message_end("m")),
            encode(Event::state_delta([PatchOperation::add("/steps/-", "end")])),
            encode(Event::activity_delta(
                "a",
                "work",
                [PatchOperation::replace("/done", true)],
            )),
            encode(Event::run_finished_success("t", "r")),
        ],
    };
    let last = log.events.len().to_string();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let app = Router::new()
        .route("/run", post(start))
        .route("/events", get(join))
        .with_state(Arc::new(log));
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let agent = HttpAgent::builder(format!("{url}/run"))
        .connect_url(format!("{url}/events"))
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();
    let mut original = agent.thread("t");
    original.set_state(json!({"steps":[]})).unwrap();
    original.set_next_run_id("r");
    let interrupted = original.send("hello").unwrap().collect_report().await;
    assert!(matches!(interrupted.end, RunEnd::Failed { .. }));
    assert_eq!(original.cursor(), Some(CUT.to_string().as_str()));
    let mut window = agent.thread("t");
    let (resumed, joined) = tokio::join!(
        original.reconnect().unwrap().collect_report(),
        window.connect().unwrap().collect_report(),
    );
    server.abort();
    for report in [resumed, joined] {
        assert_eq!(report.end, RunEnd::Success { result: None }, "{report:?}");
        assert_eq!(report.diagnostics.len(), 1);
        assert_eq!(report.diagnostics[0].kind, "warning");
        assert!(report.diagnostics[0].message.contains("FUTURE_KIND"));
    }
    assert_eq!(original.messages(), window.messages());
    assert_eq!(original.raw_state(), window.raw_state());
    assert_eq!(window.applier().text_of("m"), Some("Hello"));
    assert_eq!(window.raw_state(), &json!({"steps":["start","end"]}));
    let Message::Activity(activity) = &window.messages()[1] else {
        panic!()
    };
    assert_eq!(activity.content["done"], true);
    assert_eq!(original.cursor(), Some(last.as_str()));
    assert_eq!(window.cursor(), original.cursor());
}
