//! What was read and is in no axiom is reported, and the axioms stay those of
//! ROBOT.

#[path = "support/ontology.rs"]
mod ontology;
mod support;

use {
    ontology::{events, events_with, limits, relations, size},
    owl_obo_codec::{
        Limits, MeaningError, OboEvent, OboReader, ReadError, Relations, Untranslated,
    },
    owl_structural_model::{Axiom, ClassExpression, OntologyId},
};

const HEADER: &str = "ontology: test\n";

async fn reports(document: &str) -> Vec<Untranslated> {
    let events = events(document).await.unwrap();
    assert!(matches!(events[0], OboEvent::Ontology(_)), "{document:?}");
    let reports = events.into_iter().filter_map(|event| match event {
        OboEvent::Untranslated(what) => Some(what),
        _ => None,
    });
    reports.collect()
}

async fn axioms(document: &str) -> Vec<Axiom> {
    let events = events(document).await.unwrap();
    let axioms = events.into_iter().filter_map(|event| match event {
        OboEvent::Axiom(axiom) => Some(*axiom),
        _ => None,
    });
    axioms.collect()
}

/// The qualifiers without effect, as `name=value`.
async fn idle(frame: &str, clause: &str) -> Vec<String> {
    let relation = "[Typedef]\nid: c\nis_class_level: true\n\n";
    let document = format!("{HEADER}\n{relation}[{frame}]\nid: A:1\n{clause}\n");
    let expected = clause.split(':').next().unwrap();
    let mut found = Vec::new();
    for report in reports(&document).await {
        match report {
            Untranslated::Qualifier { tag, name, value } => {
                assert_eq!(tag, expected, "{clause}");
                found.push(format!("{name}={value}"));
            }
            other => panic!("{clause}: {other:?}"),
        }
    }
    found
}

#[tokio::test]
async fn a_qualifier_that_changes_nothing_is_reported() {
    let cases: [(&str, &[&str]); 24] = [
        // Both or neither.
        (r#"is_a: A:2 {gci_relation="r"}"#, &["gci_relation=r"]),
        (r#"is_a: A:2 {gci_filler="A:3"}"#, &["gci_filler=A:3"]),
        (r#"is_a: A:2 {gci_filler="A:3", gci_relation="r"}"#, &[]),
        // Only a relationship has a number of things.
        (r#"is_a: A:2 {cardinality="2"}"#, &["cardinality=2"]),
        (
            r#"disjoint_from: A:2 {all_only="true"}"#,
            &["all_only=true"],
        ),
        (
            r#"equivalent_to: A:2 {all_some="true"}"#,
            &["all_some=true"],
        ),
        (r#"name: a {cardinality="2"}"#, &["cardinality=2"]),
        (r#"def: "a" [] {all_only="true"}"#, &["all_only=true"]),
        // The number says more.
        (
            r#"relationship: r A:2 {all_only="true", cardinality="2"}"#,
            &["all_only=true"],
        ),
        (
            r#"relationship: r A:2 {cardinality="2", minCardinality="1", maxCardinality="3"}"#,
            &["minCardinality=1", "maxCardinality=3"],
        ),
        (
            r#"relationship: r A:2 {minCardinality="1", maxCardinality="0"}"#,
            &["minCardinality=1"],
        ),
        (
            r#"relationship: r A:2 {minCardinality="1", maxCardinality="3"}"#,
            &[],
        ),
        // The first of a name counts.
        (
            r#"relationship: r A:2 {cardinality="2", cardinality="3"}"#,
            &["cardinality=3"],
        ),
        (
            r#"relationship: r A:2 {all_only="true", all_only="true"}"#,
            &["all_only=true"],
        ),
        // Neither true nor false.
        (r#"relationship: r A:2 {all_only="yes"}"#, &["all_only=yes"]),
        (r#"relationship: r A:2 {all_only="true"}"#, &[]),
        // The axiom has it so without the qualifier.
        (r#"relationship: r A:2 {all_some="true"}"#, &[]),
        (r#"relationship: r A:2 {all_only="false"}"#, &[]),
        (
            r#"relationship: r A:2 {all_some="false"}"#,
            &["all_some=false"],
        ),
        (
            r#"relationship: r A:2 {all_some="false", all_only="true"}"#,
            &[],
        ),
        (
            r#"relationship: r A:2 {all_some="true", all_only="true"}"#,
            &[],
        ),
        // It is about the class, not about its members.
        (
            r#"relationship: c A:2 {all_some="true"}"#,
            &["all_some=true"],
        ),
        // An annotation is never without effect.
        (r#"is_a: A:2 {source="x"}"#, &[]),
        (r#"relationship: r A:2 {source="x", all_only="true"}"#, &[]),
    ];
    for (clause, expected) in cases {
        assert_eq!(idle("Term", clause).await, expected, "{clause}");
    }
    let instance = r#"instance_of: A:2 {cardinality="1"}"#;
    assert_eq!(idle("Instance", instance).await, ["cardinality=1"]);
    let relation = r#"is_a: A:2 {all_some="true"}"#;
    assert_eq!(idle("Typedef", relation).await, ["all_some=true"]);
}

#[tokio::test]
async fn an_operand_has_no_narrower_subject() {
    let document = format!(
        "{HEADER}\n[Term]\nid: A:1\nintersection_of: A:2 {{all_only=\"true\"}}\n\
         intersection_of: r A:3 {{gci_relation=\"r\", gci_filler=\"A:4\", cardinality=\"1\"}}\n"
    );
    let names: Vec<_> = reports(&document)
        .await
        .into_iter()
        .map(|report| match report {
            Untranslated::Qualifier { name, .. } => name,
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(names, ["all_only", "gci_relation", "gci_filler"]);
}

/// A reported qualifier leaves the axiom as it is without it.
#[tokio::test]
async fn the_axiom_is_as_without_the_qualifier() {
    let of = |clause: &str| format!("{HEADER}\n[Term]\nid: A:1\n{clause}\n");
    for (with, without) in [
        (r#"is_a: A:2 {gci_relation="r"}"#, "is_a: A:2"),
        (
            r#"relationship: r A:2 {all_only="yes"}"#,
            "relationship: r A:2",
        ),
        (
            r#"relationship: r A:2 {cardinality="2", all_only="true"}"#,
            r#"relationship: r A:2 {cardinality="2"}"#,
        ),
        (r#"def: "a" [B:1 "a book" {x="y"}]"#, r#"def: "a" [B:1]"#),
    ] {
        assert_eq!(
            axioms(&of(with)).await,
            axioms(&of(without)).await,
            "{with}"
        );
    }
}

#[tokio::test]
async fn details_of_a_reference_are_reported() {
    let document = format!(
        "{HEADER}\n[Term]\nid: A:1\ndef: \"a\" [B:1 \"a book\", B:2, B:3 {{page=\"3\"}}]\n\
         synonym: \"b\" EXACT [B:4 \"c\"]\nxref: B:5 \"kept\"\n"
    );
    let detail = |tag: &str, reference: &str| Untranslated::ReferenceDetail {
        tag: tag.to_owned(),
        reference: reference.to_owned(),
    };
    assert_eq!(
        reports(&document).await,
        [
            detail("def", "B:1"),
            detail("def", "B:3"),
            detail("synonym", "B:4")
        ]
    );
}

#[tokio::test]
async fn an_alternative_id_of_a_relation_is_reported() {
    let document = format!(
        "{HEADER}\n[Typedef]\nid: r\nalt_id: old {{source=\"x\"}}\n\n[Term]\nid: A:1\nalt_id: A:2\n"
    );
    assert_eq!(
        reports(&document).await,
        [
            Untranslated::Relation {
                id: "r".to_owned(),
                tag: "alt_id".to_owned()
            },
            Untranslated::Qualifier {
                tag: "alt_id".to_owned(),
                name: "source".to_owned(),
                value: "x".to_owned()
            },
        ]
    );
}

#[tokio::test]
async fn a_header_clause_that_does_not_count_is_reported() {
    let clause = |tag: &str, value: &str| Untranslated::HeaderClause {
        tag: tag.to_owned(),
        value: value.to_owned(),
    };
    let twice = "ontology: one\nontology: two\ndata-version: 1\ndata-version: 2\n\
         default-namespace: a\ndefault-namespace: b\n\
         idspace: p http://a.org/\nidspace: q http://q.org/ \"text\"\nidspace: p http://b.org/\n\
         \n[Term]\nid: p:x\n";
    assert_eq!(
        reports(twice).await,
        [
            clause("ontology", "two"),
            clause("data-version", "2"),
            clause("default-namespace", "b"),
            clause("idspace", "p http://a.org/"),
            clause("idspace", "\"text\""),
        ]
    );
    let declared = format!("{:?}", axioms(twice).await);
    assert!(declared.contains("b.org") && !declared.contains("a.org"));
    // The same again takes nothing away.
    let same = "ontology: one\nontology: one\nidspace: p http://a.org/\nidspace: p http://a.org/\n";
    assert_eq!(reports(same).await, []);

    // Nor does one that says the same as the clause that counts.
    let again = "ontology: one\nontology: two\nontology: one\n\
         idspace: p http://a.org/\nidspace: p http://b.org/\nidspace: p http://a.org/\n";
    assert_eq!(
        reports(again).await,
        [
            clause("ontology", "two"),
            clause("idspace", "p http://b.org/")
        ]
    );

    let version = "1".to_owned();
    assert_eq!(
        reports("data-version: 1\n").await,
        [Untranslated::DataVersion { version }]
    );
    let qualified = reports("ontology: one {a=\"b\"}\n").await;
    assert!(
        matches!(&qualified[..], [Untranslated::Qualifier { tag, .. }] if tag == "ontology"),
        "{qualified:?}"
    );
}

fn with_axioms(ontology: &str, axioms: &str) -> String {
    format!(
        "ontology: test\ndata-version: 1\nowl-axioms: Ontology({ontology}\\n{axioms}\\n)\n\
         \n[Term]\nid: A:1\nrelationship: X:9 A:2\n"
    )
}

#[tokio::test]
async fn another_ontology_in_owl_axioms_is_reported() {
    let own = "<http://purl.obolibrary.org/obo/test.owl>";
    let version = "<http://purl.obolibrary.org/obo/test/1/test.owl>";
    for name in [String::new(), own.to_owned(), format!("{own} {version}")] {
        assert_eq!(reports(&with_axioms(&name, "")).await, [], "{name}");
    }
    let other = "<http://example.org/other>";
    for name in [other.to_owned(), format!("{own} {other}")] {
        let reports = reports(&with_axioms(&name, "")).await;
        let [Untranslated::OtherOntology(id)] = &reports[..] else {
            panic!("{name}: {reports:?}");
        };
        assert_ne!(*id, OntologyId::anonymous());
        // It counts, too.
        let document = with_axioms(&name, "");
        let known = relations(&document).await.unwrap();
        let mut reader = OboReader::new(document.as_bytes(), limits(), known);
        while reader.next_event().await.unwrap() != OboEvent::End {}
        assert_eq!(reader.untranslated_count(), 1);
    }
}

/// An import has the same meaning wherever it stands.
#[tokio::test]
async fn an_import_in_owl_axioms_makes_unknown_relations_an_error() {
    let document = with_axioms("", "Import(<http://example.org/other>)");
    let document = document.replace("\\n", " ");
    let error = events(&document).await.unwrap_err();
    assert!(
        matches!(
            &error,
            ReadError::Meaning { error: MeaningError::ImportedRelation { id }, .. } if id == "X:9"
        ),
        "{error}"
    );
}

/// What a relation is, only a `[Typedef]` says. ROBOT reads it so too.
#[tokio::test]
async fn a_declaration_in_owl_axioms_does_not_change_a_relationship() {
    let declaration = "Declaration(AnnotationProperty(<http://purl.obolibrary.org/obo/X_9>))";
    let axioms = axioms(&with_axioms("", declaration)).await;
    assert!(axioms.iter().any(|axiom| matches!(
        axiom,
        Axiom::SubClassOf {
            super_class: ClassExpression::ObjectSomeValuesFrom { .. },
            ..
        }
    )));
}

/// The time for a header grows with its length, not with the square of it.
#[tokio::test]
async fn a_header_can_have_very_many_clauses() {
    const CLAUSES: usize = 20_000;
    let mut document = String::from(HEADER);
    for number in 0..CLAUSES {
        // Each prefix twice, and the second time with another address.
        let prefix = number % (CLAUSES / 2);
        document += &format!("idspace: p{prefix} http://e.org/{number}/\n");
        document += "ontology: other\n";
    }
    document += "\n[Term]\nid: p7:x\n";
    let limits = Limits::uniform(size(1 << 24));
    let events = events_with(&document, limits, Relations::new())
        .await
        .unwrap();
    let overruled = events.iter().filter(|event| {
        matches!(event, OboEvent::Untranslated(Untranslated::HeaderClause { tag, .. })
            if tag == "idspace")
    });
    assert_eq!(overruled.count(), CLAUSES / 2);
    // The last address of the prefix counts.
    let path = format!("/{}/x", CLAUSES / 2 + 7);
    let is_term = |event: &OboEvent| format!("{event:?}").contains(&path);
    assert!(events.iter().any(is_term), "{path}");
}
