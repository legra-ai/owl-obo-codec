//! The state of the pass: the header, then one frame after the other.

use {
    super::{
        OboSummary,
        clauses::Scanned,
        entities::{Entities, Imports, Name, Naming},
    },
    crate::{
        error::{MeaningError, ReadError},
        event::OboEvent,
        item::{Clause, FrameKind, Item},
        limits::{Budget, Limits},
        owl_axioms::OwlAxioms,
        relations::{RelationRole, RelationScan, Relations},
        translate::{Header, Translator},
        value::Value,
        vocabulary::Term,
    },
    iri_rfc3987::Iri,
    owl_structural_model::{
        Axiom, DocumentSummary, EntityKind, ImportIri, OntologyHeader, OntologyId,
    },
    rdf_structural_model::DocumentPosition,
    std::num::NonZeroUsize,
};

/// Where the scan is.
#[derive(Debug)]
enum Place {
    /// The clauses are kept, because their order has no meaning.
    Header(Header),
    /// A frame that did not give its ID yet.
    Opened(Described, DocumentPosition),
    Frame(Frame),
    /// A frame that OBO 1.4 does not have.
    Skipped,
}

/// What a frame describes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Described {
    Class,
    Individual,
    Relation,
}

#[derive(Debug, Clone, Copy)]
struct Frame {
    subject: Subject,
    has_namespace: bool,
}

#[derive(Debug, Clone, Copy)]
enum Subject {
    Class,
    Individual,
    Relation(Name),
}

pub(super) struct Scan {
    place: Place,
    limits: Limits,
    pub(super) entities: Entities,
    relations: Relations,
    relation_scan: RelationScan,
    imports: Imports,
    id: OntologyId,
    // bounded: `Limits::header_bytes`.
    imported: Vec<ImportIri>,
    /// `logical-definition-view-relation`.
    pub(super) view: Option<String>,
    has_default_namespace: bool,
    /// The clause that is looked at now.
    pub(super) at: DocumentPosition,
}

impl Scan {
    /// The blank nodes of the `owl-axioms` are not part of a summary, so any
    /// name does for them.
    const BLANK_SCOPE: &str = "urn:owl-obo-codec:summary";

    pub(super) fn new(limits: Limits, held_bytes: NonZeroUsize) -> Self {
        Self {
            place: Place::Header(Header::new(&limits)),
            limits,
            entities: Entities::new(held_bytes),
            relations: Relations::new(),
            relation_scan: RelationScan::default(),
            imports: Imports::None,
            id: OntologyId::anonymous(),
            imported: Vec::new(),
            view: None,
            has_default_namespace: false,
            at: DocumentPosition::START,
        }
    }

    pub(super) async fn item(&mut self, item: Item<'_>) -> Scanned {
        match item {
            Item::Frame(frame) => {
                self.leave().await?;
                self.relation_scan.frame(frame.kind);
                self.place = match frame.kind {
                    FrameKind::Term => Place::Opened(Described::Class, frame.position),
                    FrameKind::Instance => Place::Opened(Described::Individual, frame.position),
                    FrameKind::Typedef => Place::Opened(Described::Relation, frame.position),
                    FrameKind::Other(_) => Place::Skipped,
                };
                Ok(())
            }
            Item::Clause(clause) => self.clause(clause),
        }
    }

    fn clause(&mut self, clause: Clause<'_>) -> Scanned {
        self.at = clause.position();
        if self.relation_scan.needs(&clause) {
            self.relation_scan.clause(
                clause.clone(),
                &mut self.relations,
                &mut self.entities.budget,
            )?;
        }
        if let Place::Header(header) = &mut self.place {
            return header
                .add(clause)
                .map_err(|exceeded| ReadError::limit(self.at, exceeded));
        }
        let tag = clause.tag().as_str();
        let value = clause.into_value();
        match &mut self.place {
            Place::Header(_) | Place::Skipped => Ok(()),
            Place::Opened(..) if tag != "id" => {
                Err(ReadError::meaning(self.at, MeaningError::NoId))
            }
            Place::Opened(described, _) => {
                let described = *described;
                self.identify(described, value)
            }
            Place::Frame(frame) => {
                frame.has_namespace |= tag == Term::NAMESPACE;
                match frame.subject {
                    Subject::Class => self.term_clause(tag, value),
                    Subject::Individual => self.instance_clause(tag, value),
                    Subject::Relation(name) => self.relation_clause(name, tag, value),
                }
            }
        }
    }

    fn identify(&mut self, described: Described, mut value: Value<'_>) -> Scanned {
        let id = value.identifier()?;
        let subject = match described {
            Described::Class => {
                self.entities.declare(EntityKind::Class, &id, self.at)?;
                Subject::Class
            }
            Described::Individual => {
                self.entities
                    .declare(EntityKind::NamedIndividual, &id, self.at)?;
                Subject::Individual
            }
            Described::Relation => {
                let name = self.entities.name(&id, self.at)?;
                for role in [
                    RelationRole::ObjectProperty,
                    RelationRole::AnnotationProperty,
                ] {
                    self.note(Naming::Id, role.entity_kind(), &id, name.when(role))?;
                }
                Subject::Relation(name)
            }
        };
        self.tag("id", None)?;
        self.rest(value, None)?;
        self.place = Place::Frame(Frame {
            subject,
            has_namespace: false,
        });
        Ok(())
    }

    /// The end of the header or of a frame.
    async fn leave(&mut self) -> Scanned {
        match std::mem::replace(&mut self.place, Place::Skipped) {
            Place::Header(header) => self.header(&header).await,
            Place::Opened(_, at) => Err(ReadError::meaning(at, MeaningError::NoId)),
            Place::Frame(frame) if self.has_default_namespace && !frame.has_namespace => {
                self.tag(Term::NAMESPACE, None)
            }
            Place::Frame(_) | Place::Skipped => Ok(()),
        }
    }

    async fn header(&mut self, header: &Header) -> Scanned {
        let ontology = self.entities.ids.read(header)?;
        self.id = Translator::ontology_id(header, ontology)?;
        if header.has_import() {
            self.imports = Imports::Some;
        }
        for (tag, at, value) in header.clauses() {
            self.at = at;
            match tag {
                "import" => {
                    let address = value.whole().into_owned();
                    // One that is no IRI is not an import for the reader
                    // either, which tells it.
                    if let Ok(iri) = Iri::parse_owned(address) {
                        self.import(iri)?;
                    }
                }
                "default-namespace" => {
                    self.has_default_namespace = true;
                    self.common_clause(tag, value, None)?;
                }
                _ => self.header_clause(tag, value)?,
            }
        }
        let clauses = header.owl_axioms();
        if clauses.is_empty() {
            return Ok(());
        }
        let scope = Iri::parse_owned(Self::BLANK_SCOPE.to_owned()).ok();
        let mut axioms = OwlAxioms::new(clauses, &self.limits, scope, self.id.clone());
        while let Some((at, event)) = axioms.next().await? {
            self.at = at;
            match event {
                OboEvent::Import(iri) => {
                    self.imports = Imports::Some;
                    self.import(iri)?;
                }
                OboEvent::Axiom(axiom) => {
                    if let Axiom::Declaration { entity, .. } = *axiom {
                        self.entities.declare_entity(entity, at)?;
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn import(&mut self, iri: Iri<String>) -> Scanned {
        self.entities
            .charge(iri.as_str().len() + Budget::ENTRY, self.at)?;
        self.imported.push(ImportIri::new(iri));
        Ok(())
    }

    pub(super) async fn finish(mut self) -> Result<OboSummary, ReadError> {
        self.leave().await?;
        if self.relations.has_shorthand() {
            self.tag(Term::SHORTHAND, None)?;
        }
        let (facts, unexplained, ids) = self.entities.finish(&self.relations, self.imports)?;
        Ok(OboSummary {
            document: DocumentSummary::new(OntologyHeader::new(self.id, self.imported), facts),
            relations: self.relations,
            ids,
            unexplained,
        })
    }
}
