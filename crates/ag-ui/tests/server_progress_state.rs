//! Running with just `server` exercises the same fold used for client updates.
#![cfg(feature = "server")]

use ag_ui::server::{Rule, RunProgress};
use ag_ui::{ActivityMessage, ActivitySnapshotEvent, Event, JsonObject, Message, PatchOperation};
use serde_json::{Value, json};

fn object(value: Value) -> JsonObject {
    value.as_object().unwrap().clone()
}

fn activity(id: &str, count: i32) -> Message {
    Message::Activity(ActivityMessage {
        id: id.into(),
        activity_type: "search".into(),
        content: object(json!({"count":count})),
        ..Default::default()
    })
}

#[test]
fn replay_patches_both_documents_and_restates_the_current_conversation() {
    let user = Message::user("u", "search");
    let mut progress =
        RunProgress::with_base(json!({"steps":[]}), [user.clone(), activity("a", 1)]);
    let start = Event::run_started("t", "r");
    let mut ignored = ActivitySnapshotEvent::new("a", "ignored", JsonObject::new());
    ignored.replace = false;
    progress
        .replay(&[
            start.clone(),
            Event::state_delta([PatchOperation::add("/steps/-", "query")]),
            ignored.into(),
            Event::activity_delta("a", "results", [PatchOperation::replace("/count", 2)])
                .with_metadata(object(json!({"phase":2}))),
            Event::activity_snapshot("b", "search", object(json!({"count":0}))),
        ])
        .unwrap();
    let Message::Activity(mut result) = activity("a", 2) else {
        unreachable!()
    };
    result.activity_type = "results".into();
    result.metadata = Some(object(json!({"phase":2})));
    let messages = vec![user, Message::Activity(result), activity("b", 0)];
    let state = json!({"steps":["query"]});
    assert_eq!(progress.messages(), Some(messages.as_slice()));
    assert_eq!(progress.state(), Some(&state));
    assert_eq!(
        progress.prelude().into_events(),
        [
            start.clone(),
            Event::messages_snapshot(messages),
            Event::state_snapshot(state)
        ]
    );
    assert_eq!(
        progress
            .prelude()
            .messages([])
            .state(json!(false))
            .into_events(),
        [
            start.clone(),
            Event::messages_snapshot([]),
            Event::state_snapshot(false)
        ]
    );
    assert_eq!(
        progress
            .prelude()
            .messages([])
            .state(false)
            .reopen_only()
            .into_events(),
        [start]
    );
}

#[test]
fn snapshots_replace_the_base_and_the_next_run_continues_from_there() {
    let mut progress = RunProgress::with_base(json!(true), [activity("old", 1)]);
    progress
        .replay(&[
            Event::run_started("t", "first"),
            Event::state_snapshot(json!([0])),
            Event::messages_snapshot([activity("new", 1)]),
            Event::run_finished_success("t", "first"),
            Event::run_started("t", "next"),
            Event::messages_snapshot([]),
            Event::activity_delta("new", "search", [PatchOperation::replace("/count", 3)]),
            Event::state_delta([PatchOperation::add("/-", 2)]),
        ])
        .unwrap();
    assert_eq!(progress.state(), Some(&json!([0, 2])));
    assert_eq!(progress.messages().unwrap(), &[activity("new", 3)]);
}

#[test]
fn a_rejected_patch_does_not_close_a_chunk_or_change_the_document() {
    let mut progress = RunProgress::with_base(json!({"keep":true}), [activity("a", 1)]);
    progress
        .replay(&[
            Event::run_started("t", "r"),
            Event::text_message_chunk(Some("m".into()), Some("A".into())),
        ])
        .unwrap();
    let before = progress.prelude().into_events();
    for bad in [
        Event::state_delta([
            PatchOperation::remove("/keep"),
            PatchOperation::remove("/absent"),
        ]),
        Event::state_delta([PatchOperation::remove("bad pointer")]),
        Event::activity_delta("a", "bad", [PatchOperation::replace("", 7)]),
        Event::activity_delta(
            "a",
            "bad",
            [
                PatchOperation::remove("/count"),
                PatchOperation::remove("/absent"),
            ],
        ),
        Event::activity_delta("unknown", "bad", []),
    ] {
        let error = progress.observe(&bad).unwrap_err();
        assert_eq!(error.rule, Rule::InvalidPatch);
        assert_eq!(error.event, bad.event_type());
        assert_eq!(progress.prelude().into_events(), before);
    }
    progress
        .observe(&Event::text_message_chunk(None, Some("B".into())))
        .unwrap();
    progress
        .observe(&Event::run_finished_success("t", "r"))
        .unwrap();
    let Message::Assistant(message) = &progress.messages().unwrap()[1] else {
        panic!()
    };
    assert_eq!(message.content.as_deref(), Some("AB"));
}

#[cfg(feature = "verify")]
#[test]
fn an_ordering_rejection_does_not_commit_a_valid_patch() {
    let mut progress = RunProgress::with_base(json!({}), [activity("a", 1)]);
    let event = Event::state_delta([PatchOperation::add("/x", 1)]);
    assert_eq!(progress.observe(&event).unwrap_err().rule, Rule::OutOfOrder);
    assert_eq!(progress.state(), Some(&json!({})));
    progress.observe(&Event::run_started("t", "r")).unwrap();
    let wrong_owner = Event::activity_delta("a", "search", [PatchOperation::replace("/count", 7)])
        .with_subagent_run_id("other");
    assert_eq!(
        progress.observe(&wrong_owner).unwrap_err().rule,
        Rule::OwnerMismatch
    );
    assert_eq!(progress.messages().unwrap(), &[activity("a", 1)]);
}

#[test]
fn ordinary_progress_neither_keeps_a_base_nor_requires_one() {
    let mut progress = RunProgress::new();
    let start = Event::run_started("t", "r");
    progress
        .replay(&[
            start.clone(),
            Event::state_delta([PatchOperation::remove("/missing")]),
            Event::activity_snapshot("a", "search", JsonObject::new()),
        ])
        .unwrap();
    assert!(progress.state().is_none() && progress.messages().is_none());
    assert_eq!(progress.prelude().into_events(), [start]);
}
