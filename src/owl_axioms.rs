//! The `owl-axioms` clauses: section 5.0.4 of the specification.

use {
    crate::{
        error::ReadError,
        event::{OboEvent, Untranslated},
        limits::Limits,
    },
    iri_rfc3987::Iri,
    owl_functional_codec::{Event, FunctionalReader},
    owl_structural_model::OntologyId,
    rdf_structural_model::DocumentPosition,
    std::{collections::VecDeque, io::Cursor},
};

/// The prefixes that the specification has for this text.
const PREFIXES: &str = "\
Prefix(xsd:=<http://www.w3.org/2001/XMLSchema#>)
Prefix(owl:=<http://www.w3.org/2002/07/owl#>)
Prefix(:=<http://purl.obolibrary.org/obo/>)
Prefix(oboInOwl:=<http://www.geneontology.org/formats/oboInOwl#>)
Prefix(xml:=<http://www.w3.org/XML/1998/namespace>)
Prefix(rdf:=<http://www.w3.org/1999/02/22-rdf-syntax-ns#>)
Prefix(dc:=<http://purl.org/dc/elements/1.1/>)
Prefix(rdfs:=<http://www.w3.org/2000/01/rdf-schema#>)
";

/// More than any document needs: the text is limited itself.
const PREFIX_LIMIT: usize = 10_000;

/// Documents in functional syntax, inside the header.
pub(crate) struct OwlAxioms {
    // bounded: `Limits::header_bytes`.
    texts: VecDeque<(DocumentPosition, String)>,
    current: Option<(DocumentPosition, FunctionalReader<Cursor<Vec<u8>>>)>,
    limits: owl_functional_codec::Limits,
    scope: Option<Iri<String>>,
    /// The name in the header.
    ontology: OntologyId,
}

impl OwlAxioms {
    /// The specification takes all clauses together as one text of axioms.
    /// The OWL API writes a whole document in one clause; then each clause is
    /// one.
    pub(crate) fn new(
        clauses: Vec<(DocumentPosition, String)>,
        limits: &Limits,
        scope: Option<Iri<String>>,
        ontology: OntologyId,
    ) -> Self {
        let whole = clauses.first().is_some_and(|(_, text)| {
            let text = text.trim_start();
            ["Prefix(", "Ontology("]
                .iter()
                .any(|start| text.starts_with(start))
        });
        let texts = if whole {
            clauses.into()
        } else {
            let at = clauses.first().map(|(at, _)| *at);
            let axioms: Vec<_> = clauses.into_iter().map(|(_, text)| text).collect();
            at.map(|at| (at, format!("{PREFIXES}Ontology(\n{}\n)", axioms.join("\n"))))
                .into_iter()
                .collect()
        };
        Self {
            texts,
            current: None,
            limits: owl_functional_codec::Limits {
                token_bytes: limits.header_bytes,
                prefixes: PREFIX_LIMIT,
            },
            scope,
            ontology,
        }
    }

    /// Whether the text names another ontology or version. It need not name
    /// any.
    fn contradicts(id: &OntologyId, header: &OntologyId) -> bool {
        let differs = |own: Option<&Iri<String>>, header| own.is_some() && own != header;
        differs(id.ontology_iri(), header.ontology_iri())
            || differs(id.version_iri(), header.version_iri())
    }

    /// The next event of the ontology, or `None` after the last text. The
    /// source is in memory, so this never waits.
    pub(crate) async fn next(&mut self) -> Result<Option<(DocumentPosition, OboEvent)>, ReadError> {
        loop {
            let (at, reader) = match &mut self.current {
                Some(current) => current,
                None => {
                    let Some((at, text)) = self.texts.pop_front() else {
                        return Ok(None);
                    };
                    let source = Cursor::new(text.into_bytes());
                    let mut reader = FunctionalReader::new(source, self.limits);
                    if let Some(scope) = &self.scope {
                        reader = reader.with_blank_node_scope(scope.clone());
                    }
                    self.current.insert((at, reader))
                }
            };
            let at = *at;
            let event = reader
                .next_event()
                .await
                .map_err(|error| ReadError::OwlAxioms {
                    position: at,
                    error: Box::new(error),
                })?;
            let event = match event {
                Some(Event::Prefix { .. }) => continue,
                Some(Event::Ontology(id)) => {
                    if !Self::contradicts(&id, &self.ontology) {
                        continue;
                    }
                    OboEvent::Untranslated(Untranslated::OtherOntology(id))
                }
                Some(Event::Import(iri)) => OboEvent::Import(iri),
                Some(Event::OntologyAnnotation(annotation)) => {
                    OboEvent::OntologyAnnotation(annotation)
                }
                Some(Event::Axiom(axiom)) => OboEvent::Axiom(axiom),
                Some(Event::End) | None => {
                    self.current = None;
                    continue;
                }
            };
            return Ok(Some((at, event)));
        }
    }
}

impl std::fmt::Debug for OwlAxioms {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_struct("OwlAxioms")
            .field("waiting", &self.texts.len())
            .finish_non_exhaustive()
    }
}
