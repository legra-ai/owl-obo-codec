//! Reading whole documents.
#![allow(dead_code, reason = "not every test file uses every helper")]

use {
    crate::support::Pieces,
    owl_obo_codec::{Limits, OboEvent, OboReader, ReadError, Relations},
    std::num::NonZeroUsize,
};

pub fn size(bytes: usize) -> NonZeroUsize {
    NonZeroUsize::new(bytes).unwrap()
}

pub fn limits() -> Limits {
    Limits::uniform(size(1 << 20))
}

pub async fn relations(document: &str) -> Result<Relations, ReadError> {
    let source = Pieces::new(document.as_bytes(), 7);
    OboReader::declared_relations(source, limits(), size(1 << 20)).await
}

/// All events but the end, after both passes.
pub async fn events(document: &str) -> Result<Vec<OboEvent>, ReadError> {
    let relations = relations(document).await?;
    events_with(document, limits(), relations).await
}

pub async fn events_with(
    document: &str,
    limits: Limits,
    relations: Relations,
) -> Result<Vec<OboEvent>, ReadError> {
    let mut reader = OboReader::new(Pieces::new(document.as_bytes(), 7), limits, relations);
    let mut events = Vec::new();
    loop {
        match reader.next_event().await? {
            OboEvent::End => return Ok(events),
            event => events.push(event),
        }
    }
}
