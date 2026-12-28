//! Lines, frames and clauses: sections 2.2, 2.3 and 3.1 of the OBO 1.4
//! syntax, and the 1.4 guide on comments and escaped line ends.

mod support;

use {
    owl_obo_codec::{ClauseReader, ReadError, SyntaxError},
    std::num::NonZeroUsize,
    support::{Pieces, items, reader, syntax},
};

async fn same_in_all_pieces(document: &str) -> Vec<String> {
    let whole = items(document.as_bytes(), usize::MAX).await;
    for piece in [1, 2, 3, 7] {
        let pieces = items(document.as_bytes(), piece).await;
        assert_eq!(pieces, whole, "{piece} bytes at a time");
    }
    whole
}

/// Section 3.1: a header, then frames.
#[tokio::test]
async fn a_document_is_a_header_and_frames() {
    let document = "format-version: 1.4\n\n[Term]\nid: GO:1\n\n[Typedef]\n\
                    id: part_of\n[Instance]\nid: x\n[Annotation]\nid: y";
    assert_eq!(
        same_in_all_pieces(document).await,
        [
            "0 format-version=1.4",
            "[Term]",
            "28 id=GO:1",
            "[Typedef]",
            "48 id=part_of",
            "[Instance]",
            "71 id=x",
            "[other Annotation]",
            "90 id=y",
        ]
    );
}

/// Section 2.2.1: a line ends with CR, LF or FF; CR LF is one line end.
#[tokio::test]
async fn every_line_end_ends_a_line() {
    assert_eq!(
        same_in_all_pieces("a: 1\nb: 2\r\nc: 3\rd: 4\x0Ce: 5\r").await,
        ["0 a=1", "5 b=2", "11 c=3", "16 d=4", "21 e=5"]
    );
}

/// Section 2.3 and the guide: a comment is a line of its own or ends a line.
#[tokio::test]
async fn comments_say_nothing() {
    let document = "! first\na: 1 ! one\n  ! more\nb: 2! two\nc: \\!3\n!";
    assert_eq!(
        same_in_all_pieces(document).await,
        ["8 a=1", "28 b=2", "38 c=!3"]
    );
}

/// The guide: a backslash before a line end is no value, except in a
/// comment. Positions still count every byte.
#[tokio::test]
async fn an_escaped_line_end_continues_the_clause() {
    for end in ["\n", "\r\n", "\r"] {
        let document = format!("a: one \\{end}two \\{end}three\nb: 2 ! no\\{end}c: 3\\\\{end}d: 4");
        let read = same_in_all_pieces(&document).await;
        let values: Vec<_> = read
            .iter()
            .map(|item| item.split_once(' ').unwrap().1)
            .collect();
        assert_eq!(values, ["a=one two three", "b=2", "c=3\\", "d=4"]);
        let last = document.rfind('d').unwrap();
        assert!(read[3].starts_with(&format!("{last} ")));
    }
}

/// Section 2.1: UTF-8. A byte order mark is not part of the first tag.
#[tokio::test]
async fn a_byte_order_mark_is_skipped() {
    assert_eq!(same_in_all_pieces("\u{FEFF}a: é中").await, ["3 a=é中"]);
}

/// Elsewhere it would become part of a tag, which then means something else.
#[tokio::test]
async fn another_byte_order_mark_is_an_error_at_its_place() {
    for (document, at) in [
        ("\u{FEFF}\u{FEFF}a: 1", 3),
        ("\n\u{FEFF}a: 1", 1),
        ("! first\n  \u{FEFF}a: 1", 10),
        ("\n\u{FEFF}[Term]\nid: A:1", 1),
    ] {
        for piece in [1, 2, 3, 7, usize::MAX] {
            let mut reader = reader(document.as_bytes(), piece);
            let error = syntax(reader.next().await);
            assert_eq!(error, (SyntaxError::ByteOrderMark, at), "{document:?}");
        }
    }
    let inside = "a: \u{FEFF}1\n! \u{FEFF}";
    assert_eq!(same_in_all_pieces(inside).await, ["0 a=\u{FEFF}1"]);
}

#[tokio::test]
async fn an_empty_document_has_nothing() {
    for document in ["", "\n\n", "! only this", "\u{FEFF}\n"] {
        assert_eq!(same_in_all_pieces(document).await, [""; 0]);
    }
}

#[tokio::test]
async fn a_line_that_is_not_obo_stops_the_reader() {
    for (line, error, at) in [
        (&b"no colon"[..], SyntaxError::Tag, 0),
        (b"  : value", SyntaxError::Tag, 2),
        (b"[Term", SyntaxError::FrameEnd, 5),
        (b"[Term] id: x", SyntaxError::EndOfLine, 7),
        (b"a: \xFF", SyntaxError::Utf8, 3),
    ] {
        let document = [b"ok: 1\n", line, b"\nnext: 1\n"].concat();
        let mut reader = reader(&document, 2);
        assert!(reader.next().await.unwrap().is_some());
        assert_eq!(syntax(reader.next().await), (error, at + 6));
        assert!(matches!(reader.next().await, Err(ReadError::Stopped)));
    }
}

/// The limit counts the bytes of one clause, also over several lines.
#[tokio::test]
async fn a_clause_is_held_up_to_the_limit() {
    let limit = NonZeroUsize::new(8).unwrap();
    for (document, fits) in [
        ("a: 1234\nb: 1234\n", true),
        ("a: 1234\nb: 12345\n", false),
        ("a: 1234\nb: 1\\\n23\n", false),
    ] {
        let mut reader = ClauseReader::new(Pieces::new(document.as_bytes(), 3), limit);
        assert!(reader.next().await.unwrap().is_some());
        match reader.next().await {
            Ok(Some(_)) => assert!(fits),
            Err(ReadError::ClauseLimit { position, limit: 8 }) => {
                assert!(!fits);
                assert_eq!((position.byte_offset(), position.line().get()), (8, 2));
            }
            other => panic!("{document:?}: {other:?}"),
        }
    }
}

/// Dropping the future of a read loses nothing.
#[tokio::test]
async fn a_read_can_be_given_up() {
    let mut reader = reader(b"a: 1\nb: 2\n", 1);
    let mut found = 0;
    for _ in 0..200 {
        tokio::select! {
            biased;
            item = reader.next() => match item.unwrap() {
                Some(_) => found += 1,
                None => break,
            },
            () = std::future::ready(()) => {},
        }
    }
    assert_eq!(found, 2);
}
