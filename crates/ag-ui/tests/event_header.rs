//! A relay reads only the routing fields and keeps the original event.

use std::borrow::Cow;

use ag_ui::{Event, EventHeader, EventKind, EventType};

#[test]
fn every_known_tag_uses_the_event_vocabulary_without_requiring_a_payload() {
    for &kind in EventType::ALL {
        let text = format!(r#"{{"type":"{kind}"}}"#);
        let header = EventHeader::decode(&text).unwrap();
        assert_eq!(header.kind, EventKind::Known(kind));
        assert_eq!((header.thread_id, header.run_id), (None, None));
    }
}

#[test]
fn boundaries_use_top_level_ids_only() {
    for kind in [EventType::RunStarted, EventType::RunFinished] {
        let text = format!(
            r#" {{
                "input":{{"threadId":"nested","runId":"nested","type":"RUN_ERROR"}},
                "runId":"r\u0031","type":"{kind}","threadId":"t","extra":true
            }}"#
        );
        let header = EventHeader::decode(&text).unwrap();
        assert_eq!(header.kind, EventKind::Known(kind));
        assert_eq!(header.thread_id.as_deref(), Some("t"));
        assert_eq!(header.run_id.as_deref(), Some("r1"));
    }

    let text = serde_json::to_string(&Event::run_error("failed")).unwrap();
    let header = EventHeader::decode(&text).unwrap();
    assert_eq!(header.kind, EventKind::Known(EventType::RunError));
    assert_eq!((header.thread_id, header.run_id), (None, None));
}

#[test]
fn future_tags_do_not_widen_event_or_require_a_payload_copy() {
    let text = r#"{"type":"FUTURE","data":[{"id":"n"}]}"#;
    assert!(serde_json::from_str::<Event>(text).is_err());
    assert!(matches!(
        EventHeader::decode(text).unwrap().kind,
        EventKind::Unknown(Cow::Borrowed("FUTURE"))
    ));
    let text = r#"{"type":"NEW\u005fEVENT"}"#;
    assert_eq!(
        EventHeader::decode(text).unwrap().kind,
        EventKind::Unknown("NEW_EVENT".into())
    );
}

#[test]
fn a_header_needs_one_object_with_an_unambiguous_string_tag() {
    for text in [
        "",
        "null",
        r#"["RUN_STARTED","t","r"]"#,
        r#"{"data":{"type":"CUSTOM"}}"#,
        r#"{"type":null}"#,
        r#"{"type":42}"#,
        r#"{"type":"CUSTOM","type":"RUN_ERROR"}"#,
        r#"{"type":"RUN_STARTED","runId":1}"#,
        r#"{"type":"CUSTOM","other":[}"#,
        r#"{"type":"CUSTOM"} {}"#,
    ] {
        assert!(EventHeader::decode(text).is_err(), "{text}");
    }
}
