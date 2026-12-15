//! Join a conversation over a real socket, including a truncated response.
#![cfg(feature = "http")]

use std::time::Duration;

use ag_ui::client::transport::{HttpTransport, Transport};
use ag_ui::client::{Error, HttpAgent, RunEnd};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;

const LIMIT: Duration = Duration::from_secs(5);

/// Write one HTTP response and close the socket. Omitting part of a declared
/// body lets the test distinguish a failed transfer from a clean EOF.
async fn respond(listener: &TcpListener, body: &str, missing: usize) -> String {
    let (socket, _) = tokio::time::timeout(LIMIT, listener.accept())
        .await
        .unwrap()
        .unwrap();
    let mut socket = BufReader::new(socket);
    let mut request = String::new();
    while !request.ends_with("\r\n\r\n") {
        assert_ne!(socket.read_line(&mut request).await.unwrap(), 0);
    }
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len() + missing
    );
    socket.write_all(response.as_bytes()).await.unwrap();
    socket.shutdown().await.unwrap();
    request
}

#[tokio::test]
async fn a_get_uses_the_configured_endpoint_and_only_applied_ids() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let start =
            "data: {\"type\":\"RUN_STARTED\",\"threadId\":\"t /+?&한\",\"runId\":\"r\"}\n\n";
        let open = "data: {\"type\":\"TEXT_MESSAGE_START\",\"messageId\":\"m\"}\n\n";
        let prefix = format!(
            "{start}data: {{\"type\":\"STATE_SNAPSHOT\",\"snapshot\":[0]}}\n\n{open}\
             id: log/7+α\r\ndata: {{\"type\":\"TEXT_MESSAGE_CONTENT\",\"messageId\":\"m\",\"delta\":\"Hel\"}}\r\n\r\n\
             id: not-applied\ndata: {{\"type\":\"TEXT_"
        );
        let first = respond(&listener, &prefix, 100).await;
        let resume = format!(
            "{start}{open}id: 8\ndata: {{\"type\":\"TEXT_MESSAGE_CONTENT\",\"messageId\":\"m\",\"delta\":\"lo\"}}\n\n\
             data: {{\"type\":\"TEXT_MESSAGE_END\",\"messageId\":\"m\"}}\n\n\
             id: 9\ndata: {{\"type\":\"STATE_DELTA\",\"delta\":[{{\"op\":\"add\",\"path\":\"/-\",\"value\":1}}]}}\n\n\
             data: {{\"type\":\"RUN_FINISHED\",\"threadId\":\"t /+?&한\",\"runId\":\"r\"}}\n\n"
        );
        let second = respond(&listener, &resume, 0).await;
        [first, second]
    });
    let agent = HttpAgent::builder(format!("{base}/run"))
        .connect_url(format!("{base}/join?tenant=example"))
        .header("x-example", "shared")
        .header("last-event-id", "stale")
        .timeout(LIMIT)
        .build()
        .unwrap();
    let mut thread = agent.thread("t /+?&한");
    let interrupted = thread.connect().unwrap().collect_report().await;
    assert!(matches!(interrupted.end, RunEnd::Failed { .. }));
    assert_eq!(interrupted.diagnostics[0].kind, "transport");
    assert_eq!(thread.applier().text_of("m"), Some("Hel"));
    assert_eq!(thread.cursor(), Some("log/7+α"));
    let resumed = thread.reconnect().unwrap().collect_report().await;
    assert_eq!(resumed.end, RunEnd::Success { result: None }, "{resumed:?}");
    assert!(resumed.diagnostics.is_empty());
    assert_eq!(thread.applier().text_of("m"), Some("Hello"));
    assert_eq!(thread.raw_state(), &serde_json::json!([0, 1]));
    assert_eq!(thread.cursor(), Some("9"));

    let [first, second] = server.await.unwrap();
    for request in [&first, &second] {
        let line = request.lines().next().unwrap();
        assert!(
            line.starts_with("GET /join?tenant=example&threadId="),
            "{line}"
        );
        let url = reqwest::Url::parse(&format!(
            "{base}{}",
            line.split_whitespace().nth(1).unwrap()
        ))
        .unwrap();
        let query: Vec<_> = url.query_pairs().collect();
        assert_eq!(query.len(), 2);
        assert_eq!(query[1].1, thread.thread_id().as_str());
        assert!(
            request.contains("accept: text/event-stream\r\n"),
            "{request}"
        );
        assert!(request.contains("x-example: shared\r\n"));
    }
    assert!(!first.contains("last-event-id:"));
    assert!(second.contains("last-event-id: log/7+α\r\n"), "{second}");
    assert_eq!(second.matches("last-event-id:").count(), 1);
}

#[tokio::test]
async fn an_http_join_is_opt_in_and_refuses_invalid_headers_before_sending() {
    let endpoint = "https://example.com/run";
    let transport = HttpTransport::new(endpoint).unwrap();
    assert!(matches!(
        transport.connect("t".into(), None).await,
        Err(Error::Unsupported(_))
    ));
    let transport = HttpTransport::builder(endpoint)
        .connect_url("https://example.com/join?token=private-query")
        .build()
        .unwrap();
    assert!(!format!("{transport:?}").contains("private-query"));
    let error = transport
        .connect("t".into(), Some("secret\r\nx-bad: data".into()))
        .await
        .unwrap_err();
    assert!(matches!(error, Error::Config(_)));
    assert!(!error.to_string().contains("secret"));
}

#[test]
fn a_join_url_is_validated_including_its_implicit_query() {
    let builder = HttpAgent::builder("https://example.com/run");
    for invalid in [
        "ftp://example.com/events",
        "http://example.com/events",
        "https://example.com/events?threadId=ambiguous",
    ] {
        assert!(
            builder.clone().connect_url(invalid).build().is_err(),
            "{invalid}"
        );
    }
    assert!(
        builder
            .connect_url("http://example.com/events")
            .allow_insecure_http(true)
            .build()
            .is_ok()
    );
}
