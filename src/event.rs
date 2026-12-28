use {
    iri_rfc3987::Iri,
    owl_structural_model::{Annotation, Axiom, OntologyId},
};

/// One part of the ontology that a document stands for.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum OboEvent {
    /// Which ontology it is. This comes first, and once.
    Ontology(OntologyId),
    /// An ontology that it imports.
    Import(Iri<String>),
    /// An annotation of the ontology itself.
    OntologyAnnotation(Box<Annotation>),
    /// An axiom.
    Axiom(Box<Axiom>),
    /// Something was read that has no axiom. The ontology is not complete
    /// without it.
    Untranslated(Untranslated),
    /// The document is complete. This comes last, and once.
    End,
}

/// What has no axiom.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Untranslated {
    /// A `treat-xrefs-as-...` clause of the header, which would make axioms of
    /// references. The clause and the references are annotations.
    HeaderMacro {
        /// The tag.
        tag: String,
    },
    /// The address of an `import` that is not an IRI.
    Import {
        /// What the clause has.
        address: String,
    },
    /// The `data-version` of an ontology without a name, or whose name is an
    /// IRI, so that no version IRI can be made.
    DataVersion {
        /// What the clause has.
        version: String,
    },
    /// A frame that OBO 1.4 does not have, with all its clauses.
    Frame {
        /// The name between the brackets.
        name: String,
    },
    /// A clause of a relation for which OWL 2 has no axiom: `intersection_of`,
    /// `union_of`, a `relationship` that is no annotation, or an `is_a` of an
    /// annotation property. Also an `alt_id` of an object property: its axioms
    /// are about the other ID, and none says what the clause itself does.
    Relation {
        /// The relation.
        id: String,
        /// The tag.
        tag: String,
    },
    /// A qualifier that changes axioms, such as `cardinality`, in a clause
    /// where it changes nothing; or a qualifier of a clause that makes no
    /// annotation. The axiom is as without it.
    Qualifier {
        /// The tag of the clause.
        tag: String,
        /// The name of the qualifier.
        name: String,
        /// Its value.
        value: String,
    },
    /// The description or the qualifiers of one reference in a list. The
    /// reference itself is an annotation.
    ReferenceDetail {
        /// The tag of the clause.
        tag: String,
        /// The reference.
        reference: String,
    },
    /// A clause of the header that has no effect, because the document says
    /// it twice: `ontology`, `data-version` and `default-namespace` count the
    /// first time, an `idspace` and `logical-definition-view-relation` the
    /// last. Or the description of an `idspace`.
    HeaderClause {
        /// The tag.
        tag: String,
        /// The value, as it is written.
        value: String,
    },
    /// The text in `owl-axioms` names an ontology or a version that is not the
    /// one of the header.
    OtherOntology(OntologyId),
}
