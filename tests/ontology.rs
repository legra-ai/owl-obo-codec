//! What a document stands for, where that is not the same as in ROBOT, and
//! the errors and limits.

#[path = "support/ontology.rs"]
mod ontology;
mod support;

use {
    ontology::{events, events_with, limits, relations, size},
    owl_obo_codec::{
        Held, Limits, MeaningError, OboEvent, OboReader, ReadError, Relation, RelationLevel,
        RelationRole, Relations, SyntaxError, Untranslated,
    },
    owl_structural_model::{Axiom, ClassExpression, Individual},
    support::Pieces,
};

const HEADER: &str = "format-version: 1.4\nontology: test\n\n";

fn document(frames: &str) -> String {
    format!("{HEADER}{frames}")
}

/// The error in the frames, with the line it is at.
async fn meaning(frames: &str) -> (MeaningError, u64) {
    match events(&document(frames)).await {
        Err(ReadError::Meaning { position, error }) => (error, position.line().get()),
        other => panic!("{frames:?}: {other:?}"),
    }
}

async fn axioms(document: &str) -> Vec<Axiom> {
    let events = events(document).await.unwrap();
    let axioms = events.into_iter().filter_map(|event| match event {
        OboEvent::Axiom(axiom) => Some(*axiom),
        _ => None,
    });
    axioms.collect()
}

async fn untranslated(document: &str) -> Vec<Untranslated> {
    let events = events(document).await.unwrap();
    let missing = events.into_iter().filter_map(|event| match event {
        OboEvent::Untranslated(what) => Some(what),
        _ => None,
    });
    missing.collect()
}

/// A header clause with an unknown tag is an annotation, so a mark in its tag
/// would silently turn the name of the ontology into one.
#[tokio::test]
async fn a_second_byte_order_mark_does_not_change_the_header() {
    let header = "\u{FEFF}\u{FEFF}ontology: test\n";
    for error in [
        events(header).await.map(|_| ()).unwrap_err(),
        relations(header).await.map(|_| ()).unwrap_err(),
    ] {
        assert!(
            matches!(&error, ReadError::Syntax { position, error: SyntaxError::ByteOrderMark }
                if position.byte_offset() == 3),
            "{error}"
        );
    }
}

#[tokio::test]
async fn the_first_pass_finds_the_relations_at_the_end() {
    let relations = relations(&document(
        "[Term]\nid: A:1\nxref: Z:1\nis_metadata_tag: true\n\n\
         [Typedef]\nid: part_of\nxref: GOC:x\nxref: BFO:0000050\nxref: Z:2\n\n\
         [Typedef]\nid: note\n\n[Typedef]\nid: note\nis_metadata_tag: true\n\n\
         [Typedef]\nid: RO:1\nxref: RO:2\nis_class_level: true\nis_metadata_tag: false\n",
    ))
    .await
    .unwrap();
    assert_eq!(relations.iter().count(), 3);
    assert_eq!(
        relations.get("part_of"),
        Some(&Relation {
            stands_for: Some("BFO:0000050".to_owned()),
            ..Relation::default()
        })
    );
    // It can be said in the second of two frames.
    let note = relations.get("note").unwrap();
    assert_eq!(note.role, RelationRole::AnnotationProperty);
    // An ID with a prefix is not short for anything.
    let class_level = relations.get("RO:1").unwrap();
    assert_eq!(class_level.level, RelationLevel::Class);
    assert_eq!(class_level.role, RelationRole::ObjectProperty);
    assert_eq!(class_level.stands_for, None);
}

#[tokio::test]
async fn an_undeclared_relation_is_an_object_property_unless_there_are_imports() {
    let frames = "[Term]\nid: A:1\nrelationship: r A:2\n";
    let some = |axiom: &Axiom| {
        matches!(
            axiom,
            Axiom::SubClassOf {
                super_class: ClassExpression::ObjectSomeValuesFrom { .. },
                ..
            }
        )
    };
    assert!(axioms(&document(frames)).await.iter().any(some));

    let imports = format!("import: http://example.org/other.owl\n{}", document(frames));
    let error = events(&imports).await.unwrap_err();
    assert!(
        matches!(&error, ReadError::Meaning { error: MeaningError::ImportedRelation { id }, .. } if id == "r"),
        "{error}"
    );
    assert_eq!(error.position().unwrap().line().get(), 7);

    let mut relations = Relations::new();
    relations.declare(
        "r",
        Relation {
            role: RelationRole::AnnotationProperty,
            ..Relation::default()
        },
    );
    let events = events_with(&imports, limits(), relations).await.unwrap();
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, OboEvent::Axiom(axiom) if some(axiom)))
    );
}

/// Merged they would be one definition, and apart they are two.
#[tokio::test]
async fn a_definition_divided_over_two_frames_is_an_error() {
    for tag in ["intersection_of", "union_of"] {
        let frame = |one, two| format!("[Term]\nid: A:1\n{tag}: {one}\n{tag}: {two}\n\n");
        let frames = [frame("A:2", "A:3"), frame("A:4", "A:5")].concat();
        let divided = MeaningError::DividedOperands {
            id: "A:1".to_owned(),
            tag,
        };
        assert_eq!(meaning(&frames).await, (divided, 11));
    }
    // One of each, and other clauses in two frames, are right.
    let both = document(
        "[Term]\nid: A:1\nname: a\nintersection_of: A:2\nintersection_of: A:3\n\n\
         [Term]\nid: A:1\nname: b\nunion_of: A:2\nunion_of: A:3\n",
    );
    let equivalent = |axiom: &&Axiom| matches!(axiom, Axiom::EquivalentClasses { .. });
    assert_eq!(axioms(&both).await.iter().filter(equivalent).count(), 2);
}

#[tokio::test]
async fn a_definition_needs_two_operands() {
    let frames = "[Term]\nid: A:1\nintersection_of: A:2\n";
    let single = MeaningError::SingleOperand("intersection_of");
    assert_eq!(meaning(frames).await, (single, 6));
}

#[tokio::test]
async fn wrong_meanings_have_a_place() {
    let no_id = "[Term]\nname: a\n";
    assert_eq!(meaning(no_id).await, (MeaningError::NoId, 5));
    assert_eq!(meaning("[Term]\n").await, (MeaningError::NoId, 4));
    let number = "[Term]\nid: A:1\nrelationship: r A:2 {cardinality=\"two\"}\n";
    let expected = MeaningError::Cardinality("two".to_owned());
    assert_eq!(meaning(number).await, (expected, 6));
    let iri = MeaningError::Iri {
        id: "http://a b".to_owned(),
        iri: "http://a b".to_owned(),
    };
    assert_eq!(meaning("[Term]\nid: http://a\\Wb\n").await, (iri, 5));

    let nameless = "[Term]\nid: x\n";
    let error = events(nameless).await.unwrap_err();
    assert!(matches!(
        error,
        ReadError::Meaning {
            error: MeaningError::NoOntology { .. },
            ..
        }
    ));
}

/// Section 5.5. ROBOT does not read these frames.
#[tokio::test]
async fn instances_have_assertions() {
    let axioms = axioms(&document(
        "[Instance]\nid: A:1\ninstance_of: A:2\nrelationship: r A:3\nname: one\n",
    ))
    .await;
    let is_one = |individual: &Individual| {
        *individual
            == Individual::named(
                iri_rfc3987::Iri::parse_owned("http://purl.obolibrary.org/obo/A_1".to_owned())
                    .unwrap(),
            )
    };
    assert!(axioms.iter().any(
        |axiom| matches!(axiom, Axiom::ClassAssertion { individual, .. } if is_one(individual))
    ));
    assert!(axioms.iter().any(
        |axiom| matches!(axiom, Axiom::ObjectPropertyAssertion { source, .. } if is_one(source))
    ));
}

#[tokio::test]
async fn what_has_no_axiom_is_reported() {
    let text = "ontology: http://example.org/o\ndata-version: 1\nimport: other\n\
         treat-xrefs-as-is_a: X\n\n\
         [Annotation]\nsubject: A:1\n\n\
         [Typedef]\nid: r\nunion_of: s\nrelationship: s t\n\n\
         [Typedef]\nid: note\nis_metadata_tag: true\nis_a: comment\n";
    let relation = |id: &str, tag: &str| Untranslated::Relation {
        id: id.to_owned(),
        tag: tag.to_owned(),
    };
    // `r` and `note` belong to the ontology, whose name is an address.
    let mut missing = untranslated(&text.replace("import: other\n", "")).await;
    let imports = untranslated("ontology: a\nimport: other\n").await;
    missing.extend(imports);
    assert_eq!(
        missing,
        [
            Untranslated::DataVersion {
                version: "1".to_owned()
            },
            Untranslated::HeaderMacro {
                tag: "treat-xrefs-as-is_a".to_owned()
            },
            Untranslated::Frame {
                name: "Annotation".to_owned()
            },
            relation("r", "union_of"),
            relation("r", "relationship"),
            relation("note", "is_a"),
            Untranslated::Import {
                address: "other".to_owned()
            },
        ]
    );
}

/// Section 5.0.4, and the whole documents that the OWL API writes.
#[tokio::test]
async fn owl_axioms_are_read() {
    let divided = "ontology: t\nowl-axioms: DisjointClasses(:A_1\nowl-axioms: :A_2)\n\
         \n[Term]\nid: A:1\n";
    let whole = "ontology: t\n\
         owl-axioms: Prefix(o:=<http://purl.obolibrary.org/obo/>)\\n\\nOntology(\\n\
         DisjointClasses(o:A_1 o:A_2)\\n)\n\n[Term]\nid: A:1\n";
    let mut found = Vec::new();
    for text in [divided, whole] {
        let axioms = axioms(text).await;
        // The term comes after it.
        assert!(
            matches!(axioms[0], Axiom::DisjointClasses { .. }),
            "{axioms:?}"
        );
        assert!(axioms.len() > 1);
        found.push(axioms[0].clone());
    }
    assert_eq!(found[0], found[1]);

    let wrong = "ontology: t\nowl-axioms: DisjointClasses(\n";
    let error = events(wrong).await.unwrap_err();
    assert!(matches!(error, ReadError::OwlAxioms { .. }));
    assert_eq!(error.position().unwrap().line().get(), 2);
}

#[tokio::test]
async fn every_limit_is_an_error_of_its_own() {
    let small = size(400);
    let long = "x".repeat(300);
    let header = format!("remark: {long}\nremark: {long}\n");
    let operands = format!(
        "ontology: t\n[Term]\nid: A:1\n{}",
        "intersection_of: A:2\n".repeat(4)
    );
    let remembered = (0..4).map(|n| format!("p{n}: v\n")).collect::<String>();
    let remembered = format!("ontology: t\n[Term]\nid: A:1\n{remembered}");
    let cases = [
        (
            header.as_str(),
            Held::Header,
            Limits {
                header_bytes: small,
                ..limits()
            },
        ),
        (
            &operands,
            Held::Operands,
            Limits {
                operand_bytes: small,
                ..limits()
            },
        ),
        (
            &remembered,
            Held::Remembered,
            Limits {
                remembered_bytes: small,
                ..limits()
            },
        ),
    ];
    for (text, expected, limits) in cases {
        let error = events_with(text, limits, Relations::new())
            .await
            .unwrap_err();
        let ReadError::Limit { held, limit, .. } = error else {
            panic!("{expected:?}: {error}");
        };
        assert_eq!((held, limit), (expected, 400));
    }
    let relations = (0..4)
        .map(|n| format!("[Typedef]\nid: r{n}\n"))
        .collect::<String>();
    let source = Pieces::new(relations.as_bytes(), 5);
    let error = OboReader::declared_relations(source, limits(), small)
        .await
        .unwrap_err();
    assert!(matches!(
        error,
        ReadError::Limit {
            held: Held::Relations,
            ..
        }
    ));
}

#[tokio::test]
async fn an_error_stops_the_reader_and_the_end_stays() {
    let mut reader = OboReader::new("x".as_bytes(), limits(), Relations::new());
    assert!(reader.next_event().await.is_err());
    assert!(matches!(reader.next_event().await, Err(ReadError::Stopped)));

    let mut reader = OboReader::new("ontology: a\n".as_bytes(), limits(), Relations::new());
    assert!(matches!(
        reader.next_event().await,
        Ok(OboEvent::Ontology(_))
    ));
    for _ in 0..2 {
        assert_eq!(reader.next_event().await.unwrap(), OboEvent::End);
        assert_eq!(reader.event_position(), None);
    }
}

/// A future that is dropped at each wait gives the same events.
#[tokio::test]
async fn a_dropped_future_loses_nothing() {
    use std::{
        future::Future,
        pin::pin,
        task::{Context, Poll, Waker},
    };

    let text = include_str!("robot/restrictions.obo");
    let relations = relations(text).await.unwrap();
    let mut reader = OboReader::new(Pieces::new(text.as_bytes(), 7), limits(), relations);
    let mut found = Vec::new();
    loop {
        let polled = {
            let next = pin!(reader.next_event());
            next.poll(&mut Context::from_waker(Waker::noop()))
        };
        match polled {
            Poll::Pending => {}
            Poll::Ready(event) => match event.unwrap() {
                OboEvent::End => break,
                event => found.push(event),
            },
        }
    }
    assert_eq!(found, events(text).await.unwrap());
}
