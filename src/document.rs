use {
    crate::{
        Limits,
        error::{MeaningError, ReadError},
        event::OboEvent,
        item::{FrameKind, Item},
        limits::{Budget, Held},
        owl_axioms::OwlAxioms,
        reader::ClauseReader,
        relations::{Relation, RelationLevel, RelationRole, Relations},
        translate::{Frame, Header, Translator},
    },
    iri_rfc3987::Iri,
    rdf_structural_model::DocumentPosition,
    std::num::NonZeroUsize,
    tokio::io::AsyncRead,
};

/// Reads a document as the parts of an OWL 2 ontology.
///
/// Dropping the future of [`Self::next_event`] loses nothing.
#[derive(Debug)]
pub struct OboReader<R> {
    clauses: ClauseReader<R>,
    limits: Limits,
    translator: Translator,
    stage: Stage,
    event_at: Option<DocumentPosition>,
    untranslated: u64,
    blank_scope: Option<Iri<String>>,
}

#[derive(Debug)]
enum Stage {
    Header(Header),
    /// The axioms of the header, and what comes after them.
    OwlAxioms(Box<OwlAxioms>, Box<Stage>),
    Frame(Frame),
    End,
    Stopped,
}

impl<R: AsyncRead + Unpin + Send> OboReader<R> {
    /// Read `source`, which declares `relations`.
    ///
    /// What a relationship means depends on the frame of its relation, and
    /// that frame often stands at the end of the document. So a document is
    /// read twice: first with [`Self::declared_relations`], and then with the
    /// result.
    pub fn new(source: R, limits: Limits, relations: Relations) -> Self {
        Self {
            clauses: ClauseReader::new(source, limits.clause_bytes),
            limits,
            translator: Translator::new(relations, &limits),
            stage: Stage::Header(Header::new(&limits)),
            event_at: None,
            untranslated: 0,
            blank_scope: None,
        }
    }

    /// Allow blank nodes in the `owl-axioms` clauses, the only place that can
    /// have them. `scope` keeps them apart from those of other documents.
    #[must_use]
    pub fn with_blank_node_scope(mut self, scope: Iri<String>) -> Self {
        self.blank_scope = Some(scope);
        self
    }

    /// The first pass: only the relations that the document declares, in at
    /// most `held_bytes`.
    ///
    /// It checks the lines, the frames of relations and the names of the
    /// properties in `property_value` clauses, and nothing else. The second
    /// pass finds the other errors. If the document has imports, add the
    /// relations of those with [`Relations::declare`].
    ///
    /// ```
    /// use std::num::NonZeroUsize;
    ///
    /// use owl_obo_codec::{Limits, OboEvent, OboReader};
    ///
    /// # #[tokio::main(flavor = "current_thread")]
    /// # async fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let document = "format-version: 1.4\nontology: example\n\n\
    ///     [Term]\nid: X:1\nrelationship: part_of X:2\n\n\
    ///     [Typedef]\nid: part_of\nxref: BFO:0000050\n";
    /// let size = NonZeroUsize::new(1 << 20).ok_or("zero")?;
    /// let limits = Limits::uniform(size);
    ///
    /// let relations = OboReader::declared_relations(document.as_bytes(), limits, size).await?;
    /// let mut reader = OboReader::new(document.as_bytes(), limits, relations);
    /// loop {
    ///     match reader.next_event().await? {
    ///         OboEvent::Axiom(axiom) => println!("{axiom:?}"),
    ///         OboEvent::Untranslated(what) => eprintln!("no axiom for {what:?}"),
    ///         OboEvent::End => break,
    ///         _ => {}
    ///     }
    /// }
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// The source fails, a line is not OBO, or a limit is passed.
    pub async fn declared_relations(
        source: R,
        limits: Limits,
        held_bytes: NonZeroUsize,
    ) -> Result<Relations, ReadError> {
        let mut clauses = ClauseReader::new(source, limits.clause_bytes);
        let mut relations = Relations::new();
        let mut budget = Budget::new(Held::Relations, held_bytes);
        // The relation of the current frame. A term has none.
        let mut current = None;
        let mut is_relation = false;
        while let Some(item) = clauses.next().await? {
            let clause = match item {
                Item::Frame(frame) => {
                    is_relation = frame.kind == FrameKind::Typedef;
                    current = None;
                    continue;
                }
                Item::Clause(clause) if clause.tag().as_str() == "property_value" => {
                    relations.use_property(clause, &mut budget)?;
                    continue;
                }
                Item::Clause(clause) if is_relation => clause,
                Item::Clause(_) => continue,
            };
            let at = clause.position();
            let tag = clause.tag();
            let mut value = clause.into_value();
            let Some(id) = &current else {
                if tag.as_str() != "id" {
                    return Err(ReadError::meaning(at, MeaningError::NoId));
                }
                let id = value.identifier()?.into_owned();
                relations
                    .open(&id, &mut budget)
                    .map_err(|exceeded| ReadError::limit(at, exceeded))?;
                current = Some(id);
                continue;
            };
            match tag.as_str() {
                "xref" => relations.refer(id, &value.xref()?, &mut budget),
                "is_metadata_tag" if value.boolean()? => {
                    relations.change(id, &mut budget, |relation: &mut Relation| {
                        relation.role = RelationRole::AnnotationProperty;
                    })
                }
                "is_class_level" if value.boolean()? => {
                    relations.change(id, &mut budget, |relation: &mut Relation| {
                        relation.level = RelationLevel::Class;
                    })
                }
                _ => Ok(()),
            }
            .map_err(|exceeded| ReadError::limit(at, exceeded))?;
        }
        Ok(relations)
    }

    /// The next part of the ontology. After [`OboEvent::End`] it gives that
    /// again.
    ///
    /// # Errors
    ///
    /// The source fails, the document is wrong, or a limit is passed. Every
    /// later call then fails too.
    pub async fn next_event(&mut self) -> Result<OboEvent, ReadError> {
        // What a clause gave before it failed is not told after its error.
        if matches!(self.stage, Stage::Stopped) {
            return Err(ReadError::Stopped);
        }
        loop {
            if let Some((at, event)) = self.translator.next_event() {
                return Ok(self.give(at, event));
            }
            match &mut self.stage {
                Stage::OwlAxioms(axioms, _) => {
                    match axioms.next().await {
                        Ok(Some((at, event))) => {
                            if matches!(event, OboEvent::Import(_)) {
                                self.translator.has_import();
                            }
                            return Ok(self.give(at, event));
                        }
                        Ok(None) => self.stage.leave_axioms(),
                        Err(error) => {
                            self.stage = Stage::Stopped;
                            return Err(error);
                        }
                    }
                    continue;
                }
                Stage::End => {
                    self.event_at = None;
                    return Ok(OboEvent::End);
                }
                Stage::Header(_) | Stage::Frame(_) | Stage::Stopped => {}
            }
            let item = match self.clauses.next().await {
                Ok(item) => item,
                Err(error) => {
                    self.stage = Stage::Stopped;
                    return Err(error);
                }
            };
            if let Err(error) =
                self.stage
                    .step(&mut self.translator, &self.limits, &self.blank_scope, item)
            {
                self.stage = Stage::Stopped;
                return Err(error);
            }
        }
    }

    fn give(&mut self, at: DocumentPosition, event: OboEvent) -> OboEvent {
        self.event_at = Some(at);
        if matches!(event, OboEvent::Untranslated(_)) {
            self.untranslated += 1;
        }
        event
    }

    /// Where the clause of the last event starts. The end has no place.
    #[must_use]
    pub fn event_position(&self) -> Option<DocumentPosition> {
        self.event_at
    }

    /// How many [`OboEvent::Untranslated`] there were until now.
    #[must_use]
    pub fn untranslated_count(&self) -> u64 {
        self.untranslated
    }
}

impl Stage {
    fn leave_axioms(&mut self) {
        *self = match std::mem::replace(self, Self::Stopped) {
            Self::OwlAxioms(_, next) => *next,
            other => other,
        };
    }

    /// Take the next line. This does not wait, so a dropped future cannot
    /// stop it halfway.
    fn step(
        &mut self,
        translator: &mut Translator,
        limits: &Limits,
        blank_scope: &Option<Iri<String>>,
        item: Option<Item<'_>>,
    ) -> Result<(), ReadError> {
        let start = match item {
            Some(Item::Clause(clause)) => {
                return match self {
                    Self::Header(header) => {
                        let at = clause.position();
                        header
                            .add(clause)
                            .map_err(|exceeded| ReadError::limit(at, exceeded))
                    }
                    Self::Frame(frame) => translator.clause(frame, clause),
                    Self::OwlAxioms(..) | Self::End | Self::Stopped => Ok(()),
                };
            }
            Some(Item::Frame(frame)) => Some(frame),
            None => None,
        };
        let mut axioms = None;
        match std::mem::replace(self, Self::Stopped) {
            Self::Header(header) => {
                let ontology = translator.header(&header)?;
                let clauses = header.owl_axioms();
                if !clauses.is_empty() {
                    let scope = blank_scope.clone();
                    axioms = Some(OwlAxioms::new(clauses, limits, scope, ontology));
                }
            }
            Self::Frame(frame) => translator.close(frame)?,
            Self::OwlAxioms(..) | Self::End | Self::Stopped => {}
        }
        let next = match start {
            Some(frame) => Self::Frame(translator.open(frame.kind, frame.position, limits)),
            None => Self::End,
        };
        *self = match axioms {
            Some(axioms) => Self::OwlAxioms(Box::new(axioms), Box::new(next)),
            None => next,
        };
        Ok(())
    }
}
