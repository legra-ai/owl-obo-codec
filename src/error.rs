use {
    crate::{
        context::RelationLookupError,
        limits::{Exceeded, Held},
    },
    rdf_structural_model::DocumentPosition,
    std::io,
};

/// Why a document could not be read further.
#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    /// The source failed.
    #[error("OBO input failed: {0}")]
    Io(#[from] io::Error),
    /// The document is not OBO at this place.
    #[error("{position}: {error}")]
    Syntax {
        /// Where in the document.
        position: DocumentPosition,
        /// What is wrong there.
        error: SyntaxError,
    },
    /// A clause takes more bytes than the reader may hold.
    #[error("{position}: the clause takes more than {limit} bytes")]
    ClauseLimit {
        /// Where the clause starts.
        position: DocumentPosition,
        /// The limit of the reader.
        limit: usize,
    },
    /// The document needs more than the reader may hold.
    #[error("{position}: {held} more than {limit} bytes")]
    Limit {
        /// The clause that was too much.
        position: DocumentPosition,
        /// Which limit.
        held: Held,
        /// Its value.
        limit: usize,
    },
    /// The clause is well formed, but has no meaning here.
    #[error("{position}: {error}")]
    Meaning {
        /// Where in the document.
        position: DocumentPosition,
        /// What is wrong there.
        error: MeaningError,
    },
    /// The functional syntax in the `owl-axioms` clauses is wrong.
    #[error("{position}: in the owl-axioms of the header: {error}")]
    OwlAxioms {
        /// The first clause of the text.
        position: DocumentPosition,
        /// What is wrong in the text.
        error: Box<owl_functional_codec::ReadError>,
    },
    /// The context of
    /// [`OboReader::with_relation_context`](crate::OboReader::with_relation_context)
    /// did not answer.
    #[error("{position}: {error}")]
    RelationLookup {
        /// The clause that needs the relation.
        position: DocumentPosition,
        /// The relation, and why there is no answer. In a box, so that the
        /// other results of the reader do not cost more because of it.
        error: Box<FailedLookup>,
    },
    /// An earlier call failed.
    #[error("the reader stopped after an error")]
    Stopped,
}

/// A question that a [`RelationContext`](crate::RelationContext) did not
/// answer.
#[derive(Debug, thiserror::Error)]
#[error("the relation {id:?}: {error}")]
pub struct FailedLookup {
    /// The ID in the document.
    pub id: String,
    /// The error of the context.
    pub error: RelationLookupError,
}

/// What the grammar expects at the place of an error.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SyntaxError {
    /// The bytes are not text.
    #[error("the text is not UTF-8")]
    Utf8,
    /// A line is neither empty, nor a frame, nor a clause.
    #[error("expected a tag and a colon")]
    Tag,
    /// A byte order mark that does not start the document, as two files
    /// joined into one have it. It would become part of the tag.
    #[error("a byte order mark belongs only at the start of the document")]
    ByteOrderMark,
    /// A frame line has no closing bracket.
    #[error("expected ] after the name of the frame")]
    FrameEnd,
    /// There is no identifier.
    #[error("expected an identifier")]
    Identifier,
    /// There is no quoted text.
    #[error("expected a text in double quotes")]
    Quoted,
    /// A quoted text has no end.
    #[error("the text has no closing quote")]
    UnclosedQuote,
    /// The value is neither `true` nor `false`.
    #[error("expected true or false")]
    Boolean,
    /// There is no list of cross-references.
    #[error("expected a list of cross-references in brackets")]
    XrefList,
    /// A list of cross-references has no end.
    #[error("expected , or ] in the list of cross-references")]
    UnclosedXrefList,
    /// A qualifier has no `=`.
    #[error("expected a qualifier, name=\"value\"")]
    Qualifier,
    /// A block of qualifiers has no end.
    #[error("expected , or }} in the qualifiers")]
    UnclosedQualifiers,
    /// Something follows a complete clause.
    #[error("expected the end of the line")]
    EndOfLine,
}

/// Why a well-formed clause cannot be mapped to OWL.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum MeaningError {
    /// The address made of an ID is not an IRI.
    #[error("the ID {id:?} gives {iri:?}, which is not an IRI")]
    Iri {
        /// The ID in the document.
        id: String,
        /// What it stands for.
        iri: String,
    },
    /// An ID without a prefix belongs to the ontology, which has no name.
    #[error("the ID {id:?} has no prefix, and the header has no ontology clause")]
    NoOntology {
        /// The ID in the document.
        id: String,
    },
    /// A frame does not start with its ID.
    #[error("expected the id of the frame")]
    NoId,
    /// The meaning of a relation is in an imported document, and nothing says
    /// what it is.
    ///
    /// Add the relation with [`Relations::declare`](crate::Relations::declare),
    /// give a context with
    /// [`OboReader::with_relation_context`](crate::OboReader::with_relation_context),
    /// or read the imported documents first and add their relations.
    #[error(
        "the relation {id:?} is not declared here, and the document has imports: \
         add the relation, give a context that knows it, or read the imports first"
    )]
    ImportedRelation {
        /// The ID in the document.
        id: String,
    },
    /// A frame has only one `intersection_of` or only one `union_of`.
    #[error("a term needs at least two {0} clauses")]
    SingleOperand(&'static str),
    /// Two frames define the same term by `intersection_of` or `union_of`.
    #[error("{id:?} has {tag} clauses in two frames")]
    DividedOperands {
        /// The term.
        id: String,
        /// `intersection_of` or `union_of`.
        tag: &'static str,
    },
    /// A cardinality is not a number.
    #[error("{0:?} is not a number")]
    Cardinality(String),
    /// A literal cannot have this datatype.
    #[error("the value cannot have the datatype {0:?}")]
    Datatype(String),
}

impl ReadError {
    /// The place in the document, if the error has one.
    #[must_use]
    pub fn position(&self) -> Option<DocumentPosition> {
        match self {
            Self::Io(_) | Self::Stopped => None,
            Self::Syntax { position, .. }
            | Self::ClauseLimit { position, .. }
            | Self::Limit { position, .. }
            | Self::Meaning { position, .. }
            | Self::RelationLookup { position, .. }
            | Self::OwlAxioms { position, .. } => Some(*position),
        }
    }

    pub(crate) fn meaning(position: DocumentPosition, error: MeaningError) -> Self {
        Self::Meaning { position, error }
    }

    pub(crate) fn limit(position: DocumentPosition, exceeded: Exceeded) -> Self {
        Self::Limit {
            position,
            held: exceeded.held,
            limit: exceeded.limit,
        }
    }
}
