//! Relations of imported documents, asked for while a document is read.

use {
    crate::{
        error::{FailedLookup, ReadError},
        relations::{RelationLevel, RelationRole},
    },
    iri_rfc3987::Iri,
    rdf_structural_model::DocumentPosition,
    std::{collections::VecDeque, error::Error, fmt, future::Future, pin::Pin, sync::Arc},
};

/// What an imported document says of a relation.
///
/// Who has read the imported document fills this in, because only that
/// document says what an ID in it stands for.
///
/// From an OBO document, for the relation with a `[Typedef]` frame of the same
/// `id`:
///
/// - the IRI is that of the `xref` which the ID is short for. Without one, it
///   is that of the ID itself: for an ID without a prefix the address of
///   *that* ontology, `#` and the ID, and otherwise by the `idspace` clauses
///   of *that* header;
/// - the role is that of an annotation property if the frame has
///   `is_metadata_tag: true`;
/// - the level is that of the class if it has `is_class_level: true`.
///
/// From an OWL document, for an ID without a prefix, the relation is the
/// property with that ID as the text of its annotation
/// `http://www.geneontology.org/formats/oboInOwl#shorthand`, or else of its
/// `http://www.geneontology.org/formats/oboInOwl#id`. For an ID with a prefix,
/// it is the property with that `oboInOwl#id`, or with the IRI that the ID
/// stands for. Then
///
/// - the IRI is that of the property;
/// - the role is the kind that the document declares it with;
/// - the level is that of the class if the property has the annotation
///   `http://www.geneontology.org/formats/oboInOwl#is_class_level` with the
///   value `true`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ImportedRelation {
    iri: Iri<String>,
    role: RelationRole,
    level: RelationLevel,
}

impl ImportedRelation {
    /// An object property whose relationships are about all members of a
    /// class.
    #[must_use]
    pub fn new(iri: Iri<String>) -> Self {
        Self {
            iri,
            role: RelationRole::default(),
            level: RelationLevel::default(),
        }
    }

    /// Set what it is in OWL.
    #[must_use]
    pub fn with_role(mut self, role: RelationRole) -> Self {
        self.role = role;
        self
    }

    /// Set what a relationship with it is about.
    #[must_use]
    pub fn with_level(mut self, level: RelationLevel) -> Self {
        self.level = level;
        self
    }

    /// The property.
    #[must_use]
    pub fn iri(&self) -> &Iri<String> {
        &self.iri
    }

    /// What it is in OWL.
    #[must_use]
    pub fn role(&self) -> RelationRole {
        self.role
    }

    /// What a relationship with it is about.
    #[must_use]
    pub fn level(&self) -> RelationLevel {
        self.level
    }
}

/// Knows the relations of the ontologies that a document imports, directly or
/// through another import.
///
/// See [`ImportedRelation`] for what an answer has to say, and
/// [`OboReader::with_relation_context`](crate::OboReader::with_relation_context)
/// for when it is asked.
pub trait RelationContext: Send + Sync {
    /// The relation that `id` names in an imported ontology, such as
    /// `part_of` or `RO:0002202`. `None` if no import has it.
    fn relation(
        &self,
        id: &str,
    ) -> impl Future<Output = Result<Option<ImportedRelation>, RelationLookupError>> + Send;
}

impl<T: RelationContext + ?Sized> RelationContext for Arc<T> {
    fn relation(
        &self,
        id: &str,
    ) -> impl Future<Output = Result<Option<ImportedRelation>, RelationLookupError>> + Send {
        (**self).relation(id)
    }
}

/// Why a [`RelationContext`] has no answer, in its own type of error.
#[derive(Debug)]
pub struct RelationLookupError(Box<dyn Error + Send + Sync + 'static>);

impl RelationLookupError {
    /// Wrap the error of the context.
    #[must_use]
    pub fn new(error: impl Error + Send + Sync + 'static) -> Self {
        Self(Box::new(error))
    }

    /// The error of the context.
    #[must_use]
    pub fn inner(&self) -> &(dyn Error + Send + Sync + 'static) {
        &*self.0
    }
}

impl fmt::Display for RelationLookupError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "the lookup failed: {}", self.0)
    }
}

impl Error for RelationLookupError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(&*self.0)
    }
}

type Answer = Result<Option<ImportedRelation>, RelationLookupError>;

/// [`RelationContext`] without its type, so that the reader needs no
/// parameter for it.
trait Outside: Send + Sync {
    fn relation<'a>(&'a self, id: &'a str) -> Pin<Box<dyn Future<Output = Answer> + Send + 'a>>;
}

impl<C: RelationContext> Outside for C {
    fn relation<'a>(&'a self, id: &'a str) -> Pin<Box<dyn Future<Output = Answer> + Send + 'a>> {
        Box::pin(RelationContext::relation(self, id))
    }
}

/// A relation that the current item needs.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Question {
    pub(crate) at: DocumentPosition,
    pub(crate) id: String,
}

/// The context of a reader, and what it still has to say before the reader
/// goes on.
pub(crate) struct Asking {
    context: Box<dyn Outside>,
    // bounded: the relations of one clause, or those of the header and the
    // first pass.
    questions: VecDeque<Question>,
}

impl Asking {
    pub(crate) fn new(context: impl RelationContext + 'static) -> Self {
        Self {
            context: Box::new(context),
            questions: VecDeque::new(),
        }
    }

    /// Ask these next.
    pub(crate) fn plan(&mut self, questions: Vec<Question>) {
        self.questions.extend(questions);
    }

    pub(crate) fn is_waiting(&self) -> bool {
        !self.questions.is_empty()
    }

    /// The answer to the next question. If the future is dropped, the question
    /// stays.
    pub(crate) async fn next(
        &mut self,
    ) -> Result<Option<(Question, Option<ImportedRelation>)>, ReadError> {
        let Some(question) = self.questions.front() else {
            return Ok(None);
        };
        let answer = self.context.relation(&question.id).await;
        let Some(question) = self.questions.pop_front() else {
            return Ok(None);
        };
        match answer {
            Ok(answer) => Ok(Some((question, answer))),
            Err(error) => Err(ReadError::RelationLookup {
                position: question.at,
                error: Box::new(FailedLookup {
                    id: question.id,
                    error,
                }),
            }),
        }
    }
}

impl fmt::Debug for Asking {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("Asking")
            .field("questions", &self.questions)
            .finish_non_exhaustive()
    }
}
