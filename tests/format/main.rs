//! The codec as a format for a program that takes any.
#![cfg(feature = "format")]

mod unreliable;

use {
    futures_core::Stream,
    iri_rfc3987::Iri,
    owl_obo_codec::{MeaningError, OboFormat, OboFormatError, ReadError},
    owl_structural_model::{
        AxiomKind, DocumentItem, DocumentLocation, DocumentSyntax, EntityKind, FormatError,
        FormatErrorKind, FormatInput, NoDeclarations, OntologyFormat, OntologyId, OpenedDocument,
        PassedOver, Passes,
    },
    std::{
        future::poll_fn,
        num::{NonZeroU64, NonZeroUsize},
        pin::Pin,
        sync::Arc,
    },
    unreliable::Unreliable,
};

const SYNTAX: DocumentSyntax = DocumentSyntax::Obo;

/// Its first import stands after a clause that gives axioms, and its second in
/// the `owl-axioms`.
const HEART: &str = "\
format-version: 1.4
subsetdef: slim \"Slim\"
ontology: heart
import: http://example.org/relations.owl
owl-axioms: Declaration(Class(<http://example.org/Extra>))

[Term]
id: X:1
relationship: part_of X:2

[Typedef]
id: part_of
xref: BFO:0000050
";

fn iri(value: &str) -> Iri<String> {
    Iri::parse(value).expect("an IRI").into()
}

fn heart() -> DocumentLocation {
    DocumentLocation::new(iri("file:///heart.obo"))
}

fn input<'a>(text: &str, location: &'a DocumentLocation) -> FormatInput<'a, Arc<[u8]>> {
    FormatInput::new(text.as_bytes().into(), location, SYNTAX)
}

/// The items, with what is known after the last that was left out.
async fn read(text: &str) -> (Vec<Result<DocumentItem, FormatError>>, PassedOver) {
    let location = heart();
    let opened = OboFormat.open(input(text, &location), NoDeclarations).await;
    let (_, mut stream, before) = opened.unwrap().split();
    assert!(before.is_nothing());
    let mut items = Vec::new();
    while let Some(item) = poll_fn(|context| Pin::new(&mut stream).poll_next(context)).await {
        items.push(item);
    }
    let left_out = OboFormat.passed_over::<Arc<[u8]>, NoDeclarations>(&stream);
    (items, left_out)
}

/// The error of a document, wherever it comes.
async fn error(text: &str, held_bytes: usize) -> FormatError {
    let location = heart();
    let input = input(text, &location).with_held_bytes(NonZeroUsize::new(held_bytes).unwrap());
    OboFormat.summarize(input).await.unwrap_err()
}

fn line(error: &FormatError) -> u64 {
    error.position().map_or(0, |at| at.line().get())
}

fn cause(error: &FormatError) -> &ReadError {
    let cause = error
        .cause()
        .and_then(|it| it.downcast_ref::<OboFormatError>());
    cause.expect("the error of the codec").error()
}

#[tokio::test]
async fn the_header_has_every_import_wherever_it_stands() {
    let whole = HEART.replace(
        "owl-axioms: Declaration(Class(<http://example.org/Extra>))",
        "owl-axioms: Ontology(Import(<http://example.org/more.owl>) \
         Declaration(Class(<http://example.org/Extra>)))",
    );
    let location = heart();
    assert!(OboFormat.reads(SYNTAX) && !OboFormat.reads(DocumentSyntax::Manchester));
    assert_eq!(OboFormat.passes(SYNTAX), Passes::Two);
    let opened = OboFormat
        .open(input(&whole, &location), NoDeclarations)
        .await;
    let opened: OpenedDocument<_> = opened.unwrap();
    let name = iri("http://purl.obolibrary.org/obo/heart.owl");
    assert_eq!(opened.header().id(), &OntologyId::named(name));
    let imports: Vec<_> = opened
        .header()
        .imports()
        .map(|it| it.iri().as_str())
        .collect();
    assert_eq!(
        imports,
        [
            "http://example.org/relations.owl",
            "http://example.org/more.owl"
        ]
    );
    let (items, left_out) = read(&whole).await;
    assert!(left_out.is_nothing());
    assert!(items.iter().all(Result::is_ok), "{items:?}");
    let count = |kind| {
        let axiom =
            |item: &&_| matches!(item, Ok(DocumentItem::Axiom(axiom)) if axiom.kind() == kind);
        items.iter().filter(axiom).count()
    };
    // The subset, which stands before the first import, is not lost.
    assert_eq!(count(AxiomKind::SubAnnotationPropertyOf), 1);
    assert_eq!(count(AxiomKind::SubClassOf), 1);
}

#[tokio::test]
async fn the_summary_and_the_name_agree() {
    let location = heart();
    let summary = OboFormat.summarize(input(HEART, &location)).await.unwrap();
    let kinds = |value: &str| summary.declarations().kinds_of(&iri(value));
    assert!(kinds("http://purl.obolibrary.org/obo/X_1").contains(EntityKind::Class));
    assert!(
        kinds("http://purl.obolibrary.org/obo/BFO_0000050").contains(EntityKind::ObjectProperty)
    );
    let name = OboFormat.name(input(HEART, &location)).await.unwrap();
    assert_eq!(name.as_ref(), Some(summary.header().id()));
}

/// What a relation is that only an import declares is never guessed, and the
/// document is not called broken for it.
#[tokio::test]
async fn a_relation_of_an_import_is_refused_by_its_name() {
    let text = HEART.replace("id: part_of", "id: has_part");
    let error = error(&text, 1 << 20).await;
    assert_eq!(error.kind(), FormatErrorKind::Refused);
    assert_eq!(line(&error), 9);
    assert!(matches!(
        cause(&error),
        ReadError::Meaning { error: MeaningError::ImportedRelation { id }, .. } if id == "part_of"
    ));
    let text = error.to_string();
    assert!(
        text.starts_with("line 9: the relation \"part_of\" is not declared here"),
        "{text}"
    );
}

#[tokio::test]
async fn what_owl_has_no_axiom_for_is_told_after_the_last_item() {
    let text = HEART.replace("ontology:", "treat-xrefs-as-equivalent: Y\nontology:")
        + "\n[Unheard]\nid: Z:1\n";
    let (items, left_out) = read(&text).await;
    assert!(items.iter().all(Result::is_ok), "{items:?}");
    assert_eq!(
        left_out.to_string(),
        "2 parts of the document have no axiom in OWL 2, \
         the first is a treat-xrefs-as clause in line 3"
    );
    let location = heart();
    let summary = OboFormat.summarize(input(&text, &location)).await.unwrap();
    assert_eq!(summary.passed_over(), left_out);
}

#[tokio::test]
async fn an_error_has_its_line_once_and_the_error_of_the_codec() {
    let error = error(
        &HEART.replace("relationship: part_of X:2", "relationship"),
        1 << 20,
    )
    .await;
    assert_eq!(error.kind(), FormatErrorKind::Decode);
    assert_eq!(line(&error), 9);
    assert!(matches!(cause(&error), ReadError::Syntax { .. }));
    assert_eq!(error.to_string(), "line 9: expected a tag and a colon");
}

/// A valid document that is larger than the reader may hold is not a broken
/// one.
#[tokio::test]
async fn a_document_beyond_the_limit_is_an_error_of_that_kind() {
    let long = HEART.replace("X:2", &"X".repeat(5000));
    for (text, held, at) in [(long.as_str(), 4096, 9), (HEART, 200, 1)] {
        let error = error(text, held).await;
        assert_eq!(error.kind(), FormatErrorKind::Limit, "{error}");
        assert!(line(&error) >= at, "{error}");
        assert!(
            error
                .to_string()
                .contains(&format!("more than {held} bytes")),
            "{error}"
        );
    }
}

/// The connection breaks in the first pass, or in the second.
#[tokio::test]
async fn a_source_that_fails_is_not_a_broken_document() {
    for whole in [0, 1] {
        let source = Unreliable {
            text: HEART.to_owned(),
            whole,
        };
        let location = heart();
        let input = FormatInput::new(source, &location, SYNTAX);
        let error = OboFormat.summarize(input).await.unwrap_err();
        assert_eq!(error.kind(), FormatErrorKind::Source, "{error}");
    }
}

/// A document can be read on another task than the one that opened it.
#[tokio::test]
async fn a_document_can_be_read_on_another_task() {
    let (items, _) = tokio::spawn(async { read(HEART).await }).await.unwrap();
    assert!(NonZeroU64::new(items.len() as u64).is_some());
}
