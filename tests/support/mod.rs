//! Helpers of the tests: a source that gives few bytes at a time.
#![allow(dead_code, reason = "not every test file uses every helper")]

use {
    owl_obo_codec::{Clause, ClauseReader, FrameKind, Item, ReadError, SyntaxError, Value},
    std::{
        num::NonZeroUsize,
        pin::Pin,
        task::{Context, Poll},
    },
    tokio::io::{AsyncRead, ReadBuf},
};

/// Gives at most `piece` bytes at a time, and is pending before each.
pub struct Pieces<'a> {
    rest: &'a [u8],
    piece: usize,
    pending: bool,
}

impl<'a> Pieces<'a> {
    pub fn new(document: &'a [u8], piece: usize) -> Self {
        Self {
            rest: document,
            piece,
            pending: false,
        }
    }
}

impl AsyncRead for Pieces<'_> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        self.pending = !self.pending;
        if self.pending {
            context.waker().wake_by_ref();
            return Poll::Pending;
        }
        let length = self.piece.min(self.rest.len()).min(buffer.remaining());
        let (now, rest) = self.rest.split_at(length);
        buffer.put_slice(now);
        self.rest = rest;
        Poll::Ready(Ok(()))
    }
}

pub fn reader(document: &[u8], piece: usize) -> ClauseReader<Pieces<'_>> {
    ClauseReader::new(
        Pieces::new(document, piece),
        NonZeroUsize::new(4096).unwrap(),
    )
}

/// Read the value of a document of one clause.
pub async fn value<T>(document: &str, read: impl FnOnce(Value<'_>) -> T) -> T {
    let mut reader = reader(document.as_bytes(), 3);
    match reader.next().await.unwrap() {
        Some(Item::Clause(clause)) => read(clause.into_value()),
        other => panic!("{document:?}: expected a clause, not {other:?}"),
    }
}

/// The error in the document, with the byte it is at.
pub fn syntax<T: std::fmt::Debug>(result: Result<T, ReadError>) -> (SyntaxError, u64) {
    match result {
        Err(ReadError::Syntax { position, error }) => (error, position.byte_offset()),
        other => panic!("expected a syntax error, not {other:?}"),
    }
}

/// Every item as text: a frame as `[Name]`, a clause as `byte tag=value`.
pub async fn items(document: &[u8], piece: usize) -> Vec<String> {
    let mut reader = reader(document, piece);
    let mut items = Vec::new();
    while let Some(item) = reader.next().await.unwrap() {
        items.push(match item {
            Item::Frame(frame) => match frame.kind {
                FrameKind::Other(name) => format!("[other {name}]"),
                kind => format!("[{kind:?}]"),
            },
            Item::Clause(clause) => clause_text(clause),
        });
    }
    items
}

fn clause_text(clause: Clause<'_>) -> String {
    let (tag, at) = (clause.tag().as_str(), clause.position().byte_offset());
    let value = clause.into_value().unquoted();
    format!("{at} {tag}={value}")
}
