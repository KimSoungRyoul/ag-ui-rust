//! Inspecting stored events without decoding their payloads.

use std::borrow::Cow;

use serde::Deserialize;

use crate::{Error, EventType, RunId, ThreadId};

/// The top-level routing fields of a stored JSON event.
///
/// A relay can decide where a run starts and ends, then forward the original
/// text including extensions it does not understand. This reads only the
/// header. Use [`crate::Event`] when the payload itself matters.
///
/// ```
/// use ag_ui::{EventHeader, EventKind, EventType};
///
/// let text = r#"{"type":"RUN_STARTED","threadId":"t","runId":"r","input":{}}"#;
/// let header = EventHeader::decode(text)?;
/// assert_eq!(header.kind, EventKind::Known(EventType::RunStarted));
/// assert_eq!(header.run_id.as_deref(), Some("r"));
///
/// let future = EventHeader::decode(r#"{"type":"FUTURE_EVENT","extra":1}"#)?;
/// assert!(matches!(future.kind, EventKind::Unknown(tag) if tag == "FUTURE_EVENT"));
/// # Ok::<(), ag_ui::Error>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct EventHeader<'a> {
    /// The wire discriminator, including tags this version does not know.
    pub kind: EventKind<'a>,
    /// The top-level thread id, when present.
    pub thread_id: Option<ThreadId>,
    /// The top-level run id, when present. AG-UI 1.0 `RUN_ERROR` carries
    /// neither id, so its run is determined by stream order.
    pub run_id: Option<RunId>,
}

/// A relay can forward tags outside the closed [`EventType`] vocabulary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EventKind<'a> {
    /// A tag this SDK recognizes.
    Known(EventType),
    /// The original tag, borrowed when the JSON string needs no unescaping.
    Unknown(Cow<'a, str>),
}

impl<'a> EventHeader<'a> {
    /// Reads one JSON object, skipping all values except `type`, `threadId`
    /// and `runId`. This does not validate the event against the schema.
    ///
    /// # Errors
    ///
    /// Rejects malformed JSON, a missing or non-string `type`, duplicate
    /// header fields and non-string ids other than null.
    pub fn decode(text: &'a str) -> crate::Result<Self> {
        // A derived struct also accepts a positional array. Only an object
        // can carry a named discriminator.
        if !text.trim_start().starts_with('{') {
            return Err(Error::Protocol("expected a JSON event object".into()));
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Fields<'a> {
            #[serde(rename = "type", borrow)]
            tag: Cow<'a, str>,
            thread_id: Option<ThreadId>,
            run_id: Option<RunId>,
        }
        let fields: Fields<'_> = serde_json::from_str(text)?;
        Ok(Self {
            kind: match EventType::from_tag(&fields.tag) {
                Some(kind) => EventKind::Known(kind),
                None => EventKind::Unknown(fields.tag),
            },
            thread_id: fields.thread_id,
            run_id: fields.run_id,
        })
    }
}
