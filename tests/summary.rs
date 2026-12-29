//! One pass for a whole summary. It has to tell the same entities as the
//! `Declaration` axioms of the full read, without making any axiom.

#[path = "support/ontology.rs"]
mod ontology;
mod support;

use {
    ontology::{events, events_with, limits, size},
    owl_obo_codec::{
        Held, Limits, MeaningError, OboEvent, OboReader, OboSummary, ReadError, RelationContext,
        RelationLevel, RelationRole, Relations,
    },
    owl_structural_model::{Axiom, EntityKind, OntologyId},
    std::{collections::BTreeSet, sync::Arc},
    support::Pieces,
};

const HEADER: &str = "format-version: 1.4\nontology: test\n";

async fn summary(document: &str) -> Result<OboSummary, ReadError> {
    let source = Pieces::new(document.as_bytes(), 7);
    OboReader::summary(source, limits(), size(1 << 20)).await
}

/// What a summary tells, in an order that can be compared.
#[derive(Debug, Default, PartialEq, Eq)]
struct Told {
    id: Option<OntologyId>,
    imports: Vec<String>,
    entities: BTreeSet<(String, String)>,
}

impl Told {
    fn entity(&mut self, kind: EntityKind, iri: &str) {
        self.entities.insert((iri.to_owned(), format!("{kind:?}")));
    }

    fn by_summary(summary: &OboSummary) -> Self {
        let document = summary.document();
        let mut told = Self {
            id: Some(document.header().id().clone()),
            imports: document
                .header()
                .imports()
                .map(|import| import.iri().as_str().to_owned())
                .collect(),
            entities: BTreeSet::new(),
        };
        let kinds = [
            EntityKind::Class,
            EntityKind::ObjectProperty,
            EntityKind::AnnotationProperty,
            EntityKind::NamedIndividual,
            EntityKind::DataProperty,
            EntityKind::Datatype,
        ];
        for (iri, declared) in document.declarations().iter() {
            for kind in kinds {
                if declared.contains(kind) {
                    told.entity(kind, iri.as_str());
                }
            }
        }
        told
    }

    fn by_reading(events: Vec<OboEvent>) -> Self {
        let mut told = Self::default();
        for event in events {
            match event {
                OboEvent::Ontology(id) => told.id = Some(id),
                OboEvent::Import(iri) => told.imports.push(iri.as_str().to_owned()),
                OboEvent::Axiom(axiom) => {
                    if let Axiom::Declaration { entity, .. } = *axiom {
                        told.entity(entity.kind(), entity.iri().as_str());
                    }
                }
                _ => {}
            }
        }
        told
    }
}

async fn assert_same(document: &str) {
    let read = Told::by_reading(events(document).await.expect(document));
    let summary = summary(document).await.expect(document);
    assert_eq!(Told::by_summary(&summary), read, "{document}");
    assert_eq!(summary.unexplained_relations().len(), 0, "{document}");
}

#[tokio::test]
async fn the_documents_of_robot() {
    for document in [
        include_str!("robot/clauses.obo"),
        include_str!("robot/definitions.obo"),
        include_str!("robot/identifiers.obo"),
        include_str!("robot/macros.obo"),
        include_str!("robot/names.obo"),
        include_str!("robot/replaced.obo"),
        include_str!("robot/restrictions.obo"),
    ] {
        assert_same(document).await;
    }
}

/// Clauses of all kinds, with each qualifier that can matter.
const CLAUSES: [&str; 46] = [
    "name: a name",
    "def: \"text\" [X:9 \"why\", X:8]",
    "def: \"text\" []",
    "comment: words",
    "subset: slim",
    "synonym: \"other\" EXACT [X:9]",
    "synonym: \"other\" BROAD own_type []",
    "synonym: \"other\" own_scope []",
    "synonym: \"other\" []",
    "xref: X:9 \"text\"",
    "xref: X:9",
    "alt_id: X:7",
    "alt_id: seven",
    "is_a: q",
    "is_a: X:3",
    "disjoint_from: q",
    "equivalent_to: q",
    "relationship: r X:3",
    "relationship: q X:3",
    "relationship: RO:1 X:3",
    "relationship: RO:2 X:3",
    "intersection_of: X:3\nintersection_of: q X:4",
    "union_of: r X:3\nunion_of: X:4",
    "property_value: q X:3",
    "property_value: undeclared \"1\" xsd:integer",
    "property_value: RO:3 \"text\"",
    "property_value: rdfs:label \"text\"",
    "instance_of: X:3",
    "domain: X:3",
    "range: X:3",
    "inverse_of: q",
    "transitive_over: q",
    "holds_over_chain: q RO:4",
    "equivalent_to_chain: q q",
    "disjoint_over: q",
    "is_transitive: true",
    "is_transitive: false",
    "is_symmetric: true",
    "is_anti_symmetric: true",
    "is_obsolete: true",
    "replaced_by: X:3",
    "consider: X:3",
    "expand_assertion_to: \"text\" []",
    "created_by: me",
    "namespace: own",
    "undeclared: a tag that is also a property",
];

const QUALIFIERS: [&str; 4] = [
    "",
    " {source=\"X:1\", q=\"a\", RO:5=\"b\", undeclared=\"c\"}",
    " {gci_relation=\"q\", gci_filler=\"X:6\", xref=\"X:9\"}",
    " {gci_relation=\"RO:6\", gci_filler=\"X:6\", all_only=\"true\"}",
];

/// Relations at the end, as documents often have them: of both kinds, short
/// for another ID and not, with and without a prefix.
const RELATIONS: [&str; 3] = [
    "",
    "\n[Typedef]\nid: q\nxref: RO:0000009\n\n[Typedef]\nid: RO:1\nis_metadata_tag: true\n",
    "\n[Typedef]\nid: q\nis_metadata_tag: true\n\n[Typedef]\nid: r\nxref: BFO:0000050\n\
     \n[Typedef]\nid: RO:2\nis_metadata_tag: true\n",
];

const HEADERS: [&str; 3] = [
    "",
    "default-namespace: all\nlogical-definition-view-relation: q\nremark: words\n",
    "subsetdef: slim \"Slim\"\nsynonymtypedef: own_type \"Own\" own_scope\n\
     synonymtypedef: other \"Other\" EXACT {q=\"a\"}\nproperty_value: undeclared \"a\"\n\
     treat-xrefs-as-is_a: X\nidspace: RO http://example.org/ro#\ndata-version: 1\n\
     import: not an address\n",
];

/// Each clause in each kind of frame, with each of the others.
#[tokio::test]
async fn every_clause_in_every_frame() {
    let frames = [
        "[Term]\nid: X:1",
        "[Term]\nid: plain",
        "[Instance]\nid: X:1",
        "[Typedef]\nid: own",
        "[Typedef]\nid: own\nis_metadata_tag: true",
        "[Typedef]\nid: own\nxref: RO:8",
    ];
    let mut read = 0;
    for header in HEADERS {
        for relations in RELATIONS {
            for frame in frames {
                for clause in CLAUSES {
                    for qualifiers in QUALIFIERS {
                        let clauses = clause.replace('\n', &format!("{qualifiers}\n"));
                        let document = format!(
                            "{HEADER}{header}\n{frame}\n{clauses}{qualifiers}\n{relations}"
                        );
                        // Some clauses are wrong in some documents.
                        if events(&document).await.is_ok() {
                            assert_same(&document).await;
                            read += 1;
                        }
                    }
                }
            }
        }
    }
    assert!(read > 6_000, "only {read} documents can be read");
}

/// What the frame says of its own kind can come after what depends on it.
#[tokio::test]
async fn the_kind_of_a_relation_comes_last() {
    for role in ["", "is_metadata_tag: true\n"] {
        for clause in ["alt_id: X:7", "is_transitive: true {q=\"a\"}", "is_a: q"] {
            assert_same(&format!(
                "{HEADER}\n[Typedef]\nid: own\n{clause}\n{role}\n[Typedef]\nid: own\nxref: RO:8\n"
            ))
            .await;
        }
    }
}

#[tokio::test]
async fn the_owl_axioms_and_other_frames() {
    let document = format!(
        "{HEADER}owl-axioms: Declaration(Class(<urn:c>)) Declaration(DataProperty(<urn:d>)) \
         ClassAssertion(<urn:c> _:b)\n\
         \n[Annotation]\nsubject: X:1\n\n[Term]\nid: X:1\n"
    );
    let summary = summary(&document).await.unwrap();
    let told = Told::by_summary(&summary);
    for (iri, kind) in [
        ("urn:c", "Class"),
        ("urn:d", "DataProperty"),
        ("http://purl.obolibrary.org/obo/X_1", "Class"),
    ] {
        assert!(told.entities.contains(&(iri.to_owned(), kind.to_owned())));
    }
    // With the properties for the ID and for the version of the format.
    assert_eq!(told.entities.len(), 5, "{told:?}");
    // The full read needs a scope for the node, which changes no declaration.
    assert_same(&document.replace(" ClassAssertion(<urn:c> _:b)", "")).await;
}

const IMPORT: &str = "import: http://example.org/other.owl\n";

const OTHER: &str = "format-version: 1.4\nontology: other\n\
     \n[Typedef]\nid: q\nxref: RO:0000009\nis_class_level: true\n\
     \n[Typedef]\nid: note\nis_metadata_tag: true\n\
     \n[Typedef]\nid: RO:7\nis_metadata_tag: true\n";

/// What an import has to explain is not told as an entity, but by name. With
/// the import, the full read finds the rest, and nothing else.
#[tokio::test]
async fn what_only_an_import_explains_is_told() {
    let document = format!(
        "{HEADER}{IMPORT}\n[Term]\nid: X:1\nrelationship: q X:2\nrelationship: RO:7 X:2\n\
         property_value: note \"a\"\nintersection_of: X:3\nintersection_of: RO:8 X:4\n\
         \n[Typedef]\nid: own\nis_a: q\n\n[Term]\nid: X:2\nrelationship: own X:1\n"
    );
    let other = Arc::new(summary(OTHER).await.unwrap());
    let summary = summary(&document).await.unwrap();
    let unexplained: Vec<_> = summary.unexplained_relations().collect();
    assert_eq!(unexplained, ["RO:7", "note", "q"]);
    let told = Told::by_summary(&summary);

    let source = Pieces::new(document.as_bytes(), 7);
    let relations = summary.relations().clone();
    let mut reader =
        OboReader::new(source, limits(), relations).with_relation_context(Complete(other));
    let mut events = Vec::new();
    loop {
        match reader.next_event().await.unwrap() {
            OboEvent::End => break,
            event => events.push(event),
        }
    }
    let read = Told::by_reading(events);
    assert_eq!((&told.id, &told.imports), (&read.id, &read.imports));
    assert!(told.entities.is_subset(&read.entities));
    let missing: Vec<_> = read
        .entities
        .difference(&told.entities)
        .map(|(iri, kind)| (iri.as_str(), kind.as_str()))
        .collect();
    assert_eq!(
        missing,
        [
            (
                "http://purl.obolibrary.org/obo/RO_0000009",
                "ObjectProperty"
            ),
            ("http://purl.obolibrary.org/obo/RO_7", "AnnotationProperty"),
            (
                "http://purl.obolibrary.org/obo/other#note",
                "AnnotationProperty"
            ),
        ]
    );
}

/// The summary of an import, and an object property for all it does not have.
struct Complete(Arc<OboSummary>);

impl RelationContext for Complete {
    async fn relation(
        &self,
        id: &str,
    ) -> Result<Option<owl_obo_codec::ImportedRelation>, owl_obo_codec::RelationLookupError> {
        let known = self.0.relation(id).await?;
        Ok(known.or_else(|| {
            let iri = format!("http://purl.obolibrary.org/obo/{}", id.replace(':', "_"));
            Some(owl_obo_codec::ImportedRelation::new(
                iri_rfc3987::Iri::parse_owned(iri).ok()?,
            ))
        }))
    }
}

#[tokio::test]
async fn a_summary_answers_for_its_relations() {
    let other = summary(OTHER).await.unwrap();
    let relation = other.imported_relation("q").unwrap().unwrap();
    assert_eq!(
        relation.iri().as_str(),
        "http://purl.obolibrary.org/obo/RO_0000009"
    );
    assert_eq!(relation.level(), RelationLevel::Class);
    let note = other.relation("note").await.unwrap().unwrap();
    assert_eq!(
        note.iri().as_str(),
        "http://purl.obolibrary.org/obo/other#note"
    );
    assert_eq!(note.role(), RelationRole::AnnotationProperty);
    assert_eq!(other.relation("unknown").await.unwrap(), None);
}

/// The relations are those of the pass that gives only these.
#[tokio::test]
async fn a_summary_is_enough_for_the_second_pass() {
    let document = include_str!("robot/restrictions.obo");
    let (_, relations) = summary(document).await.unwrap().into_parts();
    assert_eq!(
        sorted(&relations),
        sorted(&ontology::relations(document).await.unwrap())
    );
    assert_eq!(
        events_with(document, limits(), relations).await.unwrap(),
        events(document).await.unwrap()
    );
}

fn sorted(relations: &Relations) -> Vec<String> {
    let mut all: Vec<_> = relations.iter().map(|one| format!("{one:?}")).collect();
    all.sort();
    all
}

#[tokio::test]
async fn it_holds_no_more_than_the_limit() {
    let mut document = HEADER.to_owned();
    for number in 0..1000 {
        document.push_str(&format!("\n[Term]\nid: X:{number}\n"));
    }
    let read = async |held| {
        let source = Pieces::new(document.as_bytes(), 1000);
        OboReader::summary(source, Limits::uniform(size(4096)), size(held)).await
    };
    let failed = read(100_000).await.unwrap_err();
    assert!(
        matches!(
            failed,
            ReadError::Limit {
                held: Held::Summary,
                limit: 100_000,
                ..
            }
        ),
        "{failed:?}"
    );
    assert!(
        failed
            .to_string()
            .contains("the summary of the document takes")
    );
    assert_eq!(
        read(200_000).await.unwrap().document().declarations().len(),
        1002
    );

    // The same names again take nothing more.
    let again = format!("{HEADER}\n[Term]\nid: X:1\n{}", "name: a\n".repeat(10_000));
    let source = Pieces::new(again.as_bytes(), 1000);
    assert!(
        OboReader::summary(source, limits(), size(4096))
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn what_is_wrong_is_an_error() {
    let nameless = format!("{HEADER}\n[Term]\nname: first\n");
    let empty = format!("{HEADER}\n[Term]\n");
    let last = format!("{HEADER}\n[Term]\n\n[Term]\nid: X:1\n");
    for document in [&nameless, &empty, &last] {
        let error = summary(document).await.unwrap_err();
        assert!(
            matches!(
                error,
                ReadError::Meaning {
                    error: MeaningError::NoId,
                    ..
                }
            ),
            "{error:?}"
        );
    }
    let error = summary("format-version: 1.4\n\n[Term]\nid: plain\n")
        .await
        .unwrap_err();
    assert!(
        matches!(
            error,
            ReadError::Meaning {
                error: MeaningError::NoOntology { .. },
                ..
            }
        ),
        "{error:?}"
    );
    assert_eq!(error.position().map(|at| at.line().get()), Some(4));
}
