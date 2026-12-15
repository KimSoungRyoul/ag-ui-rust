//! Request compatibility is available to hosts with every feature off.

use ag_ui::{Error, RunAgentInput};
use serde_json::json;

#[test]
fn request_compatibility_matches_the_hosted_decoder() {
    let body = br#"{
        "threadId":"t", "runId":"r", "forwardedProps":null, "future":42,
        "state":{"forwardedProps":null},
        "messages":[{"id":"m","role":"user","content":[
            {"type":"binary","mimeType":"image/png","data":"abc"},
            {"type":"text","text":"hello"}
        ]}]
    }"#;
    let (input, warnings) = RunAgentInput::decode(body).unwrap();
    assert_eq!(input.state, json!({"forwardedProps":null}));
    assert_eq!(
        serde_json::to_value(&input.messages).unwrap()[0]["content"][0],
        json!({"type":"image","source":{"type":"data","value":"abc","mimeType":"image/png"}})
    );
    assert_eq!(
        warnings,
        [
            "deprecated forwardedProps: null on RunAgentInput read as an omitted field",
            "translated retired binary content part at /messages/0/content/0 to image",
            "unrecognised property at /future",
        ]
    );
    #[cfg(feature = "axum")]
    assert_eq!(
        ag_ui::axum::extract::decode_with_warnings(body).unwrap(),
        (input, warnings)
    );
}

#[test]
fn malformed_input_keeps_json_and_protocol_errors_distinct() {
    for body in [b"".as_slice(), b" \t", b"{", b"\xff"] {
        assert!(matches!(RunAgentInput::decode(body), Err(Error::Json(_))));
    }
    let body = br#"{"threadId":"t","runId":"r","messages":[],"state":null}"#;
    assert!(matches!(
        RunAgentInput::decode(body),
        Err(Error::Protocol(message)) if message.contains("/state")
    ));
}
