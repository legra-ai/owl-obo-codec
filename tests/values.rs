//! The values of clauses: sections 2.2 to 2.6 and 3 of the OBO 1.4 syntax.

mod support;

use {
    owl_obo_codec::{Qualifier, SyntaxError, Xref},
    support::{syntax, value},
};

fn qualifier(name: &'static str, value: &'static str) -> Qualifier<'static> {
    Qualifier {
        name: name.into(),
        value: value.into(),
    }
}

fn xref(id: &'static str, description: Option<&'static str>) -> Xref<'static> {
    Xref {
        id: id.into(),
        description: description.map(Into::into),
        qualifiers: Vec::new(),
    }
}

/// Section 5.2.2, the example of a general class inclusion.
#[tokio::test]
async fn a_relationship_has_two_identifiers_and_qualifiers() {
    let line = "relationship: has_part GO:0005634 {gci_relation=\"part_of\", \
                gci_filler=\"NCBITaxon:7955\"} ! nucleus";
    value(line, |mut value| {
        assert_eq!(value.identifier().unwrap(), "has_part");
        assert!(!value.is_finished());
        assert_eq!(value.identifier().unwrap(), "GO:0005634");
        assert!(value.is_finished());
        assert_eq!(
            value.qualifiers().unwrap(),
            [
                qualifier("gci_relation", "part_of"),
                qualifier("gci_filler", "NCBITaxon:7955"),
            ]
        );
        value.end().unwrap();
    })
    .await;
}

/// Section 2.6, and the guide's rule on qualifiers of one reference.
#[tokio::test]
async fn a_definition_has_a_text_and_references() {
    let line = "def: \"A \\\"cell\\\" {part}! of.\" [GOC:go_curators, \
                ISBN:1\\,2 \"a book\" {page=\"3\"}, http://x.org/a,b] {source=\"X:1\"}";
    value(line, |mut value| {
        assert!(value.is_quoted());
        assert_eq!(value.quoted().unwrap(), "A \"cell\" {part}! of.");
        let book = Xref {
            qualifiers: vec![qualifier("page", "3")],
            ..xref("ISBN:1,2", Some("a book"))
        };
        assert_eq!(
            value.xrefs().unwrap(),
            [
                xref("GOC:go_curators", None),
                book,
                xref("http://x.org/a,b", None),
            ]
        );
        assert_eq!(value.qualifiers().unwrap(), [qualifier("source", "X:1")]);
        value.end().unwrap();
    })
    .await;
}

/// Section 3.3: scope and type of a synonym, then a list that can be empty.
#[tokio::test]
async fn a_synonym_has_a_scope_and_a_type() {
    value("synonym: \"x\" EXACT systematic_synonym []", |mut value| {
        assert_eq!(value.quoted().unwrap(), "x");
        assert_eq!(value.identifier().unwrap(), "EXACT");
        assert_eq!(value.identifier().unwrap(), "systematic_synonym");
        assert_eq!(value.xrefs().unwrap(), []);
        assert_eq!(value.qualifiers().unwrap(), []);
        value.end().unwrap();
    })
    .await;
}

/// Section 3.3: a single reference needs no escapes.
#[tokio::test]
async fn a_single_reference_is_the_rest_of_the_line() {
    value(
        "xref: Wikipedia:A,_B_[c] \"text\" {a=b} ! c",
        |mut value| {
            assert_eq!(
                value.xref().unwrap(),
                xref("Wikipedia:A,_B_[c]", Some("text"))
            );
            assert_eq!(value.qualifiers().unwrap(), [qualifier("a", "b")]);
            value.end().unwrap();
        },
    )
    .await;
    value("xref: with spaces in it ", |mut value| {
        assert_eq!(value.xref().unwrap(), xref("with spaces in it", None));
        value.end().unwrap();
    })
    .await;
}

/// The OWL API's rule: a comma separates only before a space. Here the end of
/// the list and an escaped line end separate too; another escape does not.
#[tokio::test]
async fn a_comma_without_a_space_is_part_of_a_reference() {
    value("x: [A:1,\\,2, B:1,\\\nC:1,]", |mut value| {
        assert_eq!(
            value.xrefs().unwrap(),
            [xref("A:1,,2", None), xref("B:1", None), xref("C:1", None)]
        );
    })
    .await;
}

/// Section 2.2.2 and the list of escapes in the guide.
#[tokio::test]
async fn escapes_stand_for_characters() {
    let line = "name: \\ta\\nb\\Wc \\:\\,\\\"\\\\\\(\\)\\[\\]\\{\\}\\!\\a \\W  ";
    value(line, |mut value| {
        assert_eq!(value.unquoted(), "\ta\nb c :,\"\\()[]{}!a  ");
        value.end().unwrap();
    })
    .await;
    value("id: a\\ b\\!c:d", |mut value| {
        assert_eq!(value.identifier().unwrap(), "a b!c:d");
    })
    .await;
    // An escaped space at the end is part of the text, others are not.
    value("name: a\\   ", |mut value| {
        assert_eq!(value.unquoted(), "a ");
        value.end().unwrap();
    })
    .await;
}

/// Section 2.1, the `BT` production.
#[tokio::test]
async fn a_boolean_is_true_or_false() {
    for (line, expected) in [
        ("t:true", Some(true)),
        ("t: false!", Some(false)),
        ("t: truely", None),
    ] {
        let read = value(line, |mut value| value.boolean().ok()).await;
        assert_eq!(read, expected, "{line}");
    }
}

/// An error names the byte where the grammar expects something else.
#[tokio::test]
async fn an_error_has_a_place() {
    use SyntaxError as E;
    let read = value("is_a: ! x", |mut v| syntax(v.identifier())).await;
    assert_eq!(read, (E::Identifier, 6));
    let read = value("def: x", |mut v| syntax(v.quoted())).await;
    assert_eq!(read, (E::Quoted, 5));
    let read = value("def: \"x\\\"", |mut v| syntax(v.quoted())).await;
    assert_eq!(read, (E::UnclosedQuote, 5));
    let read = value("b: yes", |mut v| syntax(v.boolean())).await;
    assert_eq!(read, (E::Boolean, 3));
    let read = value("x: A:1", |mut v| syntax(v.xrefs())).await;
    assert_eq!(read, (E::XrefList, 3));
    let read = value("x: [A:1", |mut v| syntax(v.xrefs())).await;
    assert_eq!(read, (E::UnclosedXrefList, 7));
    let read = value("x: {a}", |mut v| syntax(v.qualifiers())).await;
    assert_eq!(read, (E::Qualifier, 4));
    let read = value("x: {a=\"b\"", |mut v| syntax(v.qualifiers())).await;
    assert_eq!(read, (E::UnclosedQualifiers, 9));
    let read = value("is_a: A:1 B:2", |mut v| {
        v.identifier().unwrap();
        syntax(v.end())
    })
    .await;
    assert_eq!(read, (E::EndOfLine, 10));
}
