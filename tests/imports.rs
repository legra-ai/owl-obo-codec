//! Relations that only an imported document declares.

#[path = "support/ontology.rs"]
mod ontology;
mod support;

use {
    iri_rfc3987::Iri,
    ontology::{events, limits, relations, size},
    owl_functional_codec::{Event, FunctionalWriter, WriteLimits},
    owl_obo_codec::{
        Held, ImportedRelation, Limits, MeaningError, OboEvent, OboReader, ReadError, Relation,
        RelationContext, RelationLevel, RelationLookupError, RelationRole, Relations,
    },
    owl_structural_model::{AnnotationSubject, Axiom, ClassExpression, OntologyId},
    std::{
        collections::HashMap,
        future::{Future, poll_fn},
        pin::pin,
        sync::{Arc, Mutex},
        task::{Context, Poll, Waker},
    },
    support::Pieces,
};

const HEADER: &str = "format-version: 1.4\nontology: test\n";
const IMPORT: &str = "import: http://example.org/other.owl\n";

/// Clauses that say something of the relation `r`, whose IRI, role or level
/// is not known: each is a frame, and the last line names the relation.
const UNKNOWN: [&str; 13] = [
    "[Typedef]\nid: q\nholds_over_chain: r q\n",
    "[Typedef]\nid: q\nholds_over_chain: q r\n",
    "[Typedef]\nid: q\nequivalent_to_chain: q r\n",
    "[Typedef]\nid: q\ntransitive_over: r\n",
    "[Typedef]\nid: q\nis_a: r\n",
    "[Typedef]\nid: q\ninverse_of: r\n",
    "[Typedef]\nid: q\nrelationship: r q\n",
    "[Term]\nid: A:1\nis_a: A:2 {gci_relation=\"r\", gci_filler=\"A:3\"}\n",
    "[Term]\nid: A:1\nintersection_of: r A:2\n",
    "[Term]\nid: A:1\nunion_of: r A:2\n",
    "[Term]\nid: A:1\nrelationship: r A:2\n",
    "[Term]\nid: A:1\nproperty_value: r A:2\n",
    "[Instance]\nid: A:1\nrelationship: r A:2\n",
];

/// The frame with a second operand, because one alone is no definition.
fn whole(frame: &str) -> String {
    match frame.strip_suffix("_of: r A:2\n") {
        Some(start) => format!("{frame}{}_of: A:3\n", start.rsplit('\n').next().unwrap()),
        None => frame.to_owned(),
    }
}

/// The specification, section 5.9.3: the IRI of a relation without a prefix
/// depends on its frame, which is in the other document. A guess would be
/// silently wrong.
#[tokio::test]
async fn an_unknown_relation_is_never_guessed() {
    let mut guessed = Vec::new();
    for frame in UNKNOWN {
        let document = format!("{HEADER}{IMPORT}\n{}", whole(frame));
        match events(&document).await {
            Err(ReadError::Meaning {
                position,
                error: MeaningError::ImportedRelation { id },
            }) => {
                assert_eq!(id, "r", "{frame}");
                assert_eq!(position.line().get(), 7, "{frame}");
            }
            Err(error) => panic!("{frame}: {error}"),
            Ok(_) => guessed.push(frame),
        }
    }
    assert!(guessed.is_empty(), "read without an error: {guessed:#?}");
}

/// Without imports nothing else can declare it.
#[tokio::test]
async fn without_imports_an_unknown_relation_is_of_this_document() {
    for frame in UNKNOWN {
        let frame = whole(frame);
        let document = format!("{HEADER}\n{frame}");
        if let Err(error) = events(&document).await {
            panic!("{frame}: {error}");
        }
    }
}

fn iri(text: &str) -> Iri<String> {
    Iri::parse_owned(text.to_owned()).unwrap()
}

#[derive(Debug, thiserror::Error)]
#[error("the store is closed")]
struct Closed;

/// Answers after a turn, and keeps the questions.
#[derive(Default)]
struct Imports {
    relations: HashMap<&'static str, ImportedRelation>,
    fails: bool,
    asked: Mutex<Vec<String>>,
}

impl Imports {
    fn of<const N: usize>(relations: [(&'static str, ImportedRelation); N]) -> Arc<Self> {
        Arc::new(Self {
            relations: HashMap::from(relations),
            ..Self::default()
        })
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

impl RelationContext for Imports {
    async fn relation(&self, id: &str) -> Result<Option<ImportedRelation>, RelationLookupError> {
        let mut waited = false;
        poll_fn(|context| {
            context.waker().wake_by_ref();
            if std::mem::replace(&mut waited, true) {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        })
        .await;
        self.asked.lock().unwrap().push(id.to_owned());
        if self.fails {
            return Err(RelationLookupError::new(Closed));
        }
        Ok(self.relations.get(id).cloned())
    }
}

async fn read(
    document: &str,
    limits: Limits,
    relations: Relations,
    imports: &Arc<Imports>,
) -> Result<Vec<Axiom>, ReadError> {
    let mut reader = OboReader::new(Pieces::new(document.as_bytes(), 7), limits, relations)
        .with_relation_context(Arc::clone(imports));
    let mut axioms = Vec::new();
    loop {
        match reader.next_event().await? {
            OboEvent::End => return Ok(axioms),
            OboEvent::Axiom(axiom) => axioms.push(*axiom),
            _ => {}
        }
    }
}

async fn axioms(document: &str, imports: &Arc<Imports>) -> Vec<Axiom> {
    let relations = relations(document).await.unwrap();
    read(document, limits(), relations, imports).await.unwrap()
}

/// The axioms in functional syntax.
async fn text(axioms: &[Axiom]) -> Vec<String> {
    let limits = WriteLimits {
        event_bytes: size(1 << 16),
        prefixes: 0,
    };
    let mut texts = Vec::with_capacity(axioms.len());
    for axiom in axioms {
        let mut writer = FunctionalWriter::new(Vec::new(), limits);
        let ontology = Event::Ontology(OntologyId::anonymous());
        writer.write_event(&ontology).await.unwrap();
        let axiom = Event::Axiom(Box::new(axiom.clone()));
        writer.write_event(&axiom).await.unwrap();
        writer.write_event(&Event::End).await.unwrap();
        texts.push(String::from_utf8(writer.into_inner()).unwrap());
    }
    texts
}

/// How many axioms have `part` in their text.
async fn mentions(axioms: &[Axiom], part: &str) -> usize {
    let texts = text(axioms).await;
    texts.iter().filter(|text| text.contains(part)).count()
}

const KNOWN: &str = "http://example.org/other#r";

/// The answer is used in each clause that was an error, and nothing else is.
#[tokio::test]
async fn the_context_answers_for_every_clause() {
    for frame in UNKNOWN {
        let frame = whole(frame);
        let document = format!("{HEADER}{IMPORT}\n{frame}");
        let imports = Imports::of([("r", ImportedRelation::new(iri(KNOWN)))]);
        let axioms = axioms(&document, &imports).await;
        // A relationship between relations has an axiom only as an annotation.
        let expected = !frame.contains("relationship: r q");
        assert_eq!(mentions(&axioms, KNOWN).await > 0, expected, "{frame}");
        assert_eq!(mentions(&axioms, "obo/test#r").await, 0, "{frame}");
        assert_eq!(imports.asked(), ["r"], "{frame}");
    }
}

/// The rest of the answer changes what a relationship means.
#[tokio::test]
async fn the_role_and_the_level_are_those_of_the_import() {
    let document = format!(
        "{HEADER}{IMPORT}\n[Term]\nid: A:1\nrelationship: note A:2\nrelationship: whole A:3\n\
         relationship: RO:1 A:4\nis_a: A:5 {{gci_relation=\"RO:2\", gci_filler=\"A:6\"}}\n"
    );
    let class = |text| ImportedRelation::new(iri(text)).with_level(RelationLevel::Class);
    let note = ImportedRelation::new(iri("urn:note")).with_role(RelationRole::AnnotationProperty);
    let imports = Imports::of([
        ("note", note),
        ("whole", class("urn:whole")),
        ("RO:1", class("http://purl.obolibrary.org/obo/RO_1")),
        ("RO:2", class("http://purl.obolibrary.org/obo/RO_2")),
    ]);
    let axioms = axioms(&document, &imports).await;
    assert!(axioms.iter().any(|axiom| matches!(
        axiom,
        Axiom::AnnotationAssertion { property, subject: AnnotationSubject::Iri(_), .. }
            if property.as_str() == "urn:note"
    )));
    let has_value = |axiom: &&Axiom| {
        matches!(
            axiom,
            Axiom::SubClassOf {
                super_class: ClassExpression::ObjectHasValue { .. },
                ..
            }
        )
    };
    assert_eq!(axioms.iter().filter(has_value).count(), 2);
    let narrowed = "ObjectHasValue(<http://purl.obolibrary.org/obo/RO_2>";
    assert_eq!(mentions(&axioms, narrowed).await, 1);
    assert_eq!(imports.asked(), ["note", "whole", "RO:1", "RO:2"]);
}

/// What the document or the caller says is not asked for, nor what an ID with
/// a prefix says itself.
#[tokio::test]
async fn only_what_is_missing_is_asked_for_and_once() {
    let document = format!(
        "{HEADER}{IMPORT}\n[Term]\nid: A:1\nrelationship: here A:2\nrelationship: added A:2\n\
         relationship: r A:2\nrelationship: r A:3\nproperty_value: RO:9 A:2\n\
         name: x {{source=\"y\"}}\nintersection_of: A:7\nintersection_of: r A:2\n\n\
         [Typedef]\nid: here\nis_a: RO:8\nholds_over_chain: RO:7 RO:6\n"
    );
    let imports = Imports::of([("r", ImportedRelation::new(iri(KNOWN)))]);
    let mut relations = relations(&document).await.unwrap();
    relations.declare("added", Relation::default());
    read(&document, limits(), relations, &imports)
        .await
        .unwrap();
    assert_eq!(imports.asked(), ["r"]);

    let alone = document.replace(IMPORT, "");
    let nobody = Imports::of([]);
    axioms(&alone, &nobody).await;
    assert!(nobody.asked().is_empty());
}

/// A property without a frame can also be a qualifier, a tag, or stand in the
/// header, before the clause that shows that it is a property.
#[tokio::test]
async fn a_property_is_the_imported_one_wherever_it_stands() {
    let document = format!(
        "{HEADER}{IMPORT}property_value: r \"h\"\n\n[Term]\nid: A:1\nname: x {{r=\"q\"}}\n\
         r: t\nproperty_value: r \"v\"\n"
    );
    let imports = Imports::of([("r", ImportedRelation::new(iri(KNOWN)))]);
    let axioms = axioms(&document, &imports).await;
    // The declaration, the name, the tag and the value.
    assert_eq!(mentions(&axioms, KNOWN).await, 4);
    assert_eq!(mentions(&axioms, "oboInOwl#r>").await, 0);
    assert_eq!(imports.asked(), ["r"]);
}

/// The relation of the view stands in the header.
#[tokio::test]
async fn the_view_of_definitions_is_asked_for() {
    for header in [IMPORT, "owl-axioms: Import(<http://example.org/other>)\n"] {
        let document = format!(
            "{HEADER}{header}logical-definition-view-relation: r\n\n\
             [Term]\nid: A:1\nintersection_of: A:2\nintersection_of: A:3\n"
        );
        let imports = Imports::of([("r", ImportedRelation::new(iri(KNOWN)))]);
        let axioms = axioms(&document, &imports).await;
        assert!(mentions(&axioms, KNOWN).await > 0);
        assert_eq!(imports.asked(), ["r"]);
    }
}

#[tokio::test]
async fn no_answer_is_the_error_without_a_context() {
    let imports = Imports::of([]);
    for id in ["r", "RO:1"] {
        let document = format!("{HEADER}{IMPORT}\n[Term]\nid: A:1\nrelationship: {id} A:2\n");
        let relations = relations(&document).await.unwrap();
        let error = read(&document, limits(), relations, &imports)
            .await
            .unwrap_err();
        assert_eq!(
            error.to_string(),
            events(&document).await.unwrap_err().to_string()
        );
        let text = error.to_string();
        for part in ["7", id, "add the relation", "context", "read the imports"] {
            assert!(text.contains(part), "{text}: no {part}");
        }
    }
    assert_eq!(imports.asked(), ["r", "RO:1"]);
}

#[tokio::test]
async fn a_failed_lookup_has_its_place_and_stops_the_reader() {
    let document = format!("{HEADER}{IMPORT}\n[Term]\nid: A:1\nrelationship: r A:2\n");
    let relations = relations(&document).await.unwrap();
    let imports = Arc::new(Imports {
        fails: true,
        ..Imports::default()
    });
    let mut reader = OboReader::new(document.as_bytes(), limits(), relations)
        .with_relation_context(Arc::clone(&imports));
    let error = loop {
        match reader.next_event().await {
            Ok(event) => assert!(event != OboEvent::End),
            Err(error) => break error,
        }
    };
    assert_eq!(error.position().unwrap().line().get(), 7);
    assert!(
        matches!(&error, ReadError::RelationLookup { error, .. }
            if error.id == "r" && error.error.inner().is::<Closed>()),
        "{error}"
    );
    assert!(matches!(reader.next_event().await, Err(ReadError::Stopped)));
}

/// Answers count in the limit of what is remembered.
#[tokio::test]
async fn the_answers_have_a_limit() {
    let mut document = format!("{HEADER}{IMPORT}\n[Term]\nid: A:1\n");
    for number in 0..100 {
        document.push_str(&format!("relationship: RO:{number} A:2\n"));
    }
    let limits = Limits {
        remembered_bytes: size(4096),
        ..limits()
    };
    let relations = relations(&document).await.unwrap();
    let mut reader = OboReader::new(document.as_bytes(), limits, relations)
        .with_relation_context(Same(ImportedRelation::new(iri(KNOWN))));
    let error = loop {
        match reader.next_event().await {
            Ok(event) => assert!(event != OboEvent::End),
            Err(error) => break error,
        }
    };
    assert!(
        matches!(
            error,
            ReadError::Limit {
                held: Held::Remembered,
                limit: 4096,
                ..
            }
        ),
        "{error}"
    );
    let text = error.to_string();
    for part in ["answers", "Limits::remembered_bytes", "4096"] {
        assert!(text.contains(part), "{text}: no {part}");
    }
}

/// One answer for all.
struct Same(ImportedRelation);

impl RelationContext for Same {
    async fn relation(&self, _: &str) -> Result<Option<ImportedRelation>, RelationLookupError> {
        Ok(Some(self.0.clone()))
    }
}

/// Dropping the future of `next_event` loses nothing, also while it waits for
/// an answer.
#[tokio::test]
async fn a_dropped_future_loses_nothing() {
    let document = format!(
        "{HEADER}{IMPORT}property_value: s \"h\"\n\n[Term]\nid: A:1\nrelationship: r A:2\n\n\
         [Typedef]\nid: q\nholds_over_chain: r t"
    );
    let known = |id, text| (id, ImportedRelation::new(iri(text)));
    let imports = || Imports::of([known("r", KNOWN), known("s", "urn:s"), known("t", "urn:t")]);
    let first = relations(&document).await.unwrap();
    let whole = axioms(&document, &imports()).await;
    for piece in [3, usize::MAX] {
        // Every other future is dropped after one poll.
        let mut reader = OboReader::new(
            Pieces::new(document.as_bytes(), piece),
            limits(),
            first.clone(),
        )
        .with_relation_context(Ready(imports()));
        let mut axioms = Vec::new();
        let mut dropped = 0;
        loop {
            let event = {
                let mut next = pin!(is_send(reader.next_event()));
                let mut context = Context::from_waker(Waker::noop());
                match next.as_mut().poll(&mut context) {
                    Poll::Ready(event) => event,
                    Poll::Pending => {
                        dropped += 1;
                        continue;
                    }
                }
            };
            match event.unwrap() {
                OboEvent::End => break,
                OboEvent::Axiom(axiom) => axioms.push(*axiom),
                _ => {}
            }
        }
        assert!(dropped > 3);
        assert_eq!(axioms, whole);
    }
}

fn is_send<F: Future + Send>(future: F) -> F {
    future
}

/// Pending the first time that it is asked for each relation.
struct Ready(Arc<Imports>);

impl RelationContext for Ready {
    async fn relation(&self, id: &str) -> Result<Option<ImportedRelation>, RelationLookupError> {
        let before = self.0.asked().iter().any(|asked| asked == id);
        self.0.asked.lock().unwrap().push(id.to_owned());
        if !before {
            std::future::pending::<()>().await;
        }
        Ok(self.0.relations.get(id).cloned())
    }
}
