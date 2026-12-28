//! The same documents read by ROBOT 1.9.11, which uses the OWL API.
//!
//! `tests/robot/*.ofn` is its output of `convert --check false`. It also
//! declares classes and individuals that a document only mentions; this
//! reader does not, because it does not hold all IDs. All else is equal.

#[path = "support/ontology.rs"]
mod ontology;
mod support;

use {
    owl_functional_codec::{Event, FunctionalReader},
    owl_obo_codec::OboEvent,
    owl_structural_model::{Annotation, Axiom, EntityKind, OntologyId},
    std::{collections::HashSet, fmt::Debug, hash::Hash},
};

#[derive(Debug, Default)]
struct Ontology {
    id: Option<OntologyId>,
    annotations: HashSet<Annotation>,
    axioms: HashSet<Axiom>,
}

impl Ontology {
    async fn ours(document: &str) -> Self {
        let mut ontology = Self::default();
        for event in ontology::events(document).await.unwrap() {
            match event {
                OboEvent::Ontology(id) => ontology.id = Some(id),
                OboEvent::OntologyAnnotation(annotation) => {
                    ontology.annotations.insert(*annotation);
                }
                OboEvent::Axiom(axiom) => {
                    ontology.axioms.insert(*axiom);
                }
                _ => {}
            }
        }
        ontology
    }

    async fn robot(document: &str) -> Self {
        let limits = owl_functional_codec::Limits {
            token_bytes: ontology::size(1 << 20),
            prefixes: 100,
        };
        let mut reader = FunctionalReader::new(document.as_bytes(), limits);
        let mut ontology = Self::default();
        while let Some(event) = reader.next_event().await.unwrap() {
            match event {
                Event::Ontology(id) => ontology.id = Some(id),
                Event::OntologyAnnotation(annotation) => {
                    ontology.annotations.insert(*annotation);
                }
                Event::Axiom(axiom) => {
                    ontology.axioms.insert(*axiom);
                }
                Event::Prefix { .. } | Event::Import(_) | Event::End => {}
            }
        }
        ontology
    }
}

/// Whether the axiom only says that a class or individual exists.
fn is_mention(axiom: &Axiom) -> bool {
    matches!(
        axiom,
        Axiom::Declaration { entity, .. }
            if matches!(entity.kind(), EntityKind::Class | EntityKind::NamedIndividual)
    )
}

fn missing<'a, T: Eq + Hash + Debug>(from: &'a HashSet<T>, all: &'a HashSet<T>) -> Vec<&'a T> {
    all.difference(from).collect()
}

async fn compare(document: &str, robot: &str) {
    let (ours, robot) = (Ontology::ours(document).await, Ontology::robot(robot).await);
    assert_eq!(ours.id, robot.id);
    assert_eq!(ours.annotations, robot.annotations);
    let extra = missing(&robot.axioms, &ours.axioms);
    assert!(extra.is_empty(), "not in ROBOT's: {extra:#?}");
    let mut lost = missing(&ours.axioms, &robot.axioms);
    lost.retain(|axiom| !is_mention(axiom));
    assert!(lost.is_empty(), "only in ROBOT's: {lost:#?}");
}

macro_rules! same_as_robot {
    ($($name:ident),+) => {$(
        #[tokio::test]
        async fn $name() {
            compare(
                include_str!(concat!("robot/", stringify!($name), ".obo")),
                include_str!(concat!("robot/", stringify!($name), ".ofn")),
            )
            .await;
        }
    )+};
}

same_as_robot!(
    identifiers,
    macros,
    restrictions,
    clauses,
    definitions,
    names,
    replaced
);
