//! Cut-off and changed documents: never a panic, and every error has a place.

#[path = "support/ontology.rs"]
mod ontology;
mod support;

use {
    ontology::{limits, size},
    owl_obo_codec::{OboEvent, OboReader, ReadError, Relations},
};

/// One of each kind of clause, for what the other documents do not have.
const MORE: &str = "ontology: t\ndata-version: 1\nidspace: p http://p.org/ \"text\"\n\
     import: http://example.org/other\nsubsetdef: s \"a\"\nsynonymtypedef: y \"b\" EXACT\n\
     owl-axioms: Prefix(o:=<http://o.org/>)\\nOntology(\\nDisjointClasses(o:a o:b)\\n)\n\n\
     [Instance]\nid: A:1\ninstance_of: A:2\nrelationship: r A:3 {gci_relation=\"r\"}\n\n\
     [Typedef]\nid: r\nxref: RO:1 \"d\"\nequivalent_to_chain: r r {source=\"x\"}\n\n\
     [Other]\na: b\n";

const DOCUMENTS: [&str; 8] = [
    include_str!("robot/clauses.obo"),
    include_str!("robot/definitions.obo"),
    include_str!("robot/identifiers.obo"),
    include_str!("robot/macros.obo"),
    include_str!("robot/names.obo"),
    include_str!("robot/replaced.obo"),
    include_str!("robot/restrictions.obo"),
    MORE,
];

/// What is put into a document: all that has a meaning in the syntax.
const PARTS: [&[u8]; 27] = [
    b"\"",
    b"\\",
    b"{",
    b"}",
    b"[",
    b"]",
    b"!",
    b",",
    b":",
    b"=",
    b" ",
    b"\n",
    b"\r",
    b"(",
    b")",
    b"\xff",
    b"\xc3",
    b"\0",
    "\u{FEFF}".as_bytes(),
    "é".as_bytes(),
    b"[Term]\n",
    b"id: ",
    b"\nintersection_of: A:1\n",
    b"\nunion_of: r A:1\n",
    b"{cardinality=\"0\"}",
    b"%",
    b"_",
];

/// A fixed sequence of numbers, so that a failure can be repeated.
struct Numbers(u64);

impl Numbers {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % limit as u64).unwrap()
    }

    /// Up to four changes of a few bytes.
    fn damage(&mut self, document: &[u8]) -> Vec<u8> {
        let mut damaged = document.to_vec();
        for _ in 0..=self.below(4) {
            let from = self.below(damaged.len() + 1);
            let to = (from + self.below(6)).min(damaged.len());
            let part = match self.below(3) {
                0 => PARTS[self.below(PARTS.len())].to_vec(),
                1 => Vec::new(),
                _ => {
                    let from = self.below(document.len());
                    let to = (from + self.below(40)).min(document.len());
                    document[from..to].to_vec()
                }
            };
            damaged.splice(from..to, part);
        }
        damaged
    }
}

fn check(error: &ReadError, document: &[u8]) {
    let position = error.position().unwrap_or_else(|| panic!("{error}"));
    let text = String::from_utf8_lossy(document);
    let offset = usize::try_from(position.byte_offset()).unwrap();
    assert!(offset <= document.len(), "{error}: {text}");
    let lines = document.split_inclusive(|&byte| byte == b'\n').count() + 1;
    let line = usize::try_from(position.line().get()).unwrap();
    assert!(line <= lines, "{error}: {text}");
}

/// Read the document, also with `other` relations. Says whether it is right.
async fn read(document: &[u8], other: &Relations) -> bool {
    let declared = OboReader::declared_relations(document, limits(), size(1 << 20)).await;
    let mut right = true;
    let mut known = vec![other.clone()];
    match declared {
        Ok(relations) => known.push(relations),
        Err(error) => {
            check(&error, document);
            right = false;
        }
    }
    for relations in known {
        let mut reader = OboReader::new(document, limits(), relations);
        loop {
            match reader.next_event().await {
                Ok(OboEvent::End) => break,
                Ok(_) => {}
                Err(error) => {
                    check(&error, document);
                    assert!(matches!(reader.next_event().await, Err(ReadError::Stopped)));
                    right = false;
                    break;
                }
            }
        }
    }
    right
}

#[tokio::test]
async fn a_document_can_end_anywhere() {
    for document in DOCUMENTS {
        for end in 0..=document.len() {
            read(&document.as_bytes()[..end], &Relations::new()).await;
        }
    }
}

/// The relations of another document can be wrong here, and then so are the
/// axioms, but the reader goes on.
#[tokio::test]
async fn changed_documents_give_an_error_or_axioms() {
    let mut numbers = Numbers(0x5EED_0B0D_0C5A_11CE);
    let (mut right, mut wrong) = (0, 0);
    let mut others = Vec::new();
    for document in DOCUMENTS {
        let relations = OboReader::declared_relations(document.as_bytes(), limits(), size(1 << 20));
        others.push(relations.await.unwrap());
    }
    for turn in 0..8_000 {
        let document = DOCUMENTS[turn % DOCUMENTS.len()].as_bytes();
        let damaged = numbers.damage(document);
        let other = &others[numbers.below(others.len())];
        if read(&damaged, other).await {
            right += 1;
        } else {
            wrong += 1;
        }
    }
    // Both are tried often enough.
    assert!(right > 500 && wrong > 500, "{right} right, {wrong} wrong");
}
