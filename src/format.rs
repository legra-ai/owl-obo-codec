//! OBO for a program that takes any ontology format.

use {
    crate::{
        document::OboReader,
        error::{MeaningError, ReadError},
        event::{OboEvent, Untranslated},
        limits::Limits,
    },
    owl_structural_model::{
        DeclarationContext, DocumentBytes, DocumentEvent, DocumentItem, DocumentSyntax, EventItems,
        EventReader, FormatError, FormatInput, ImportIri, LeftOut, OntologyFormat, OpenedDocument,
        PassedOver, Passes, Pulled,
    },
    std::{collections::VecDeque, fmt},
    tokio::io::AsyncRead,
};

/// Reads OBO 1.4 for a loader or a tool that takes any [`OntologyFormat`].
///
/// It reads a document twice: first the relations that it declares, then the
/// ontology. Each part that the reader holds takes at most
/// [`FormatInput::held_bytes`].
///
/// A clause that needs a relation which only an imported document declares is
/// an error of the kind [`Refused`](owl_structural_model::FormatErrorKind)
/// that names the relation. The reader does not guess what it is.
///
/// What OWL 2 has no axiom for, an [`Untranslated`], is counted in
/// [`PassedOver::without_axiom`]. That is known after the last item, from
/// [`OntologyFormat::passed_over`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OboFormat;

// `summarize` is the full read of the trait, not `OboReader::summary`: that does
// not count what has no axiom, and `DocumentSummary::passed_over` promises it.
impl OntologyFormat for OboFormat {
    type Items<S, D>
        = EventItems<Pulled<'static, DocumentEvent>>
    where
        S: DocumentBytes + 'static,
        D: DeclarationContext + 'static;

    fn reads(&self, syntax: DocumentSyntax) -> bool {
        syntax == DocumentSyntax::Obo
    }

    fn passes(&self, _: DocumentSyntax) -> Passes {
        Passes::Two
    }

    async fn open<S, D>(
        &self,
        mut input: FormatInput<'_, S>,
        _: D,
    ) -> Result<OpenedDocument<Self::Items<S, D>>, FormatError>
    where
        S: DocumentBytes + 'static,
        D: DeclarationContext + 'static,
    {
        let held = input.held_bytes();
        let limits = Limits::uniform(held);
        let scope = input.location().iri().clone();
        let first = input.read().await?;
        let relations = OboReader::declared_relations(first, limits, held)
            .await
            .map_err(ReadError::into_format_error)?;
        let reader =
            OboReader::new(input.read().await?, limits, relations).with_blank_node_scope(scope);
        OpenedDocument::from_reader(Events::new(reader)).await
    }

    fn passed_over<S, D>(&self, items: &Self::Items<S, D>) -> PassedOver
    where
        S: DocumentBytes + 'static,
        D: DeclarationContext + 'static,
    {
        items.passed_over()
    }
}

/// The events of one document, with its imports before anything else that it
/// says: in OBO, the clauses of the header can stand in any order.
struct Events<R> {
    reader: OboReader<R>,
    /// What the header said before its last import.
    // bounded: made of the header, so by `Limits::header_bytes`.
    header: VecDeque<DocumentEvent>,
    in_header: bool,
    without_axiom: LeftOut,
}

impl<R: AsyncRead + Send + Unpin> Events<R> {
    fn new(reader: OboReader<R>) -> Self {
        Self {
            reader,
            header: VecDeque::new(),
            in_header: true,
            without_axiom: LeftOut::NONE,
        }
    }

    async fn read(&mut self) -> Result<Option<DocumentEvent>, FormatError> {
        loop {
            let event = self.reader.next_event().await;
            return Ok(Some(match event.map_err(ReadError::into_format_error)? {
                OboEvent::Ontology(id) => DocumentEvent::Ontology(id),
                OboEvent::Import(iri) => DocumentEvent::Import(ImportIri::new(iri)),
                OboEvent::OntologyAnnotation(annotation) => {
                    DocumentEvent::Item(DocumentItem::OntologyAnnotation(annotation))
                }
                OboEvent::Axiom(axiom) => DocumentEvent::Item(DocumentItem::Axiom(*axiom)),
                OboEvent::Untranslated(what) => {
                    let at = self.reader.event_position();
                    self.without_axiom.add(what.reason(), at);
                    continue;
                }
                OboEvent::End => return Ok(None),
            }));
        }
    }
}

impl<R: AsyncRead + Send + Unpin> EventReader for Events<R> {
    async fn next_event(&mut self) -> Result<Option<DocumentEvent>, FormatError> {
        while self.in_header {
            match self.read().await? {
                Some(DocumentEvent::Item(item)) => {
                    self.in_header = self.reader.may_import();
                    self.header.push_back(DocumentEvent::Item(item));
                }
                Some(event) => return Ok(Some(event)),
                None => self.in_header = false,
            }
        }
        match self.header.pop_front() {
            Some(event) => Ok(Some(event)),
            None => self.read().await,
        }
    }

    fn passed_over(&self) -> PassedOver {
        PassedOver::NOTHING.with_parts_without_axiom(self.without_axiom)
    }
}

impl Untranslated {
    /// What it is, for the sentence of a [`PassedOver`].
    fn reason(&self) -> &'static str {
        match self {
            Self::HeaderMacro { .. } => "a treat-xrefs-as clause",
            Self::Import { .. } => "an import whose address is not an IRI",
            Self::DataVersion { .. } => "a data-version that gives no version IRI",
            Self::Frame { .. } => "a frame that OBO 1.4 does not have",
            Self::Relation { .. } => "a clause of a relation",
            Self::Qualifier { .. } => "a qualifier that has no effect here",
            Self::ReferenceDetail { .. } => "the description or a qualifier of a reference",
            Self::HeaderClause { .. } => "a clause of the header that another one overrules",
            Self::OtherOntology(_) => "the name of another ontology in the owl-axioms",
        }
    }
}

/// The error of the reader that a [`FormatError`] has as its
/// [cause](FormatError::cause). Its text is without the place, because the
/// `FormatError` says that already.
#[derive(Debug)]
pub struct OboFormatError(ReadError);

impl OboFormatError {
    /// The error of the reader.
    #[must_use]
    pub fn error(&self) -> &ReadError {
        &self.0
    }
}

impl fmt::Display for OboFormatError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            ReadError::Syntax { error, .. } => error.fmt(out),
            ReadError::Meaning { error, .. } => error.fmt(out),
            ReadError::RelationLookup { error, .. } => error.fmt(out),
            ReadError::OwlAxioms { error, .. } => {
                write!(out, "in the owl-axioms of the header: {error}")
            }
            ReadError::ClauseLimit { limit, .. } => {
                write!(out, "the clause takes more than {limit} bytes")
            }
            ReadError::Limit { held, limit, .. } => write!(out, "{held} more than {limit} bytes"),
            ReadError::Io(_) | ReadError::Stopped => self.0.fmt(out),
        }
    }
}

impl std::error::Error for OboFormatError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        std::error::Error::source(&self.0)
    }
}

impl ReadError {
    /// No arm for the rest: a new variant has to be decided here.
    fn into_format_error(self) -> FormatError {
        let position = self.position();
        match self {
            Self::Io(error) => FormatError::read_failed(error),
            Self::ClauseLimit { .. } | Self::Limit { .. } => {
                FormatError::limit(OboFormatError(self))
            }
            // The document is not broken: its import has the answer.
            Self::RelationLookup { .. }
            | Self::Meaning {
                error: MeaningError::ImportedRelation { .. },
                ..
            } => FormatError::refused(OboFormatError(self)),
            Self::OwlAxioms { .. } | Self::Syntax { .. } | Self::Meaning { .. } | Self::Stopped => {
                FormatError::decode(OboFormatError(self))
            }
        }
        .at(position)
    }
}
