use {
    super::{frame, restriction, restriction::Logic},
    crate::{
        Limits,
        context::ImportedRelation,
        error::{MeaningError, ReadError},
        event::{OboEvent, Untranslated},
        ids::Ids,
        limits::{Budget, Held},
        relations::{RelationLevel, RelationRole, Relations},
        value::{Qualifier, Value},
        vocabulary::{OBO_IN_OWL, Term, XSD},
    },
    iri_rfc3987::Iri,
    owl_structural_model::{
        Annotation, AnnotationSubject, AnnotationValue, Axiom, AxiomAnnotations, ClassExpression,
        Entity, EntityKind, ObjectPropertyExpression, OwlLiteral,
    },
    rdf_structural_model::DocumentPosition,
    std::collections::{HashMap, HashSet, VecDeque},
};

/// Whether a relation that is not declared can be one of another document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Imports {
    None,
    Some,
}

/// The state of a translation. It does no input: it takes clauses and gives
/// events.
#[derive(Debug)]
pub(crate) struct Translator {
    pub(super) ids: Ids,
    pub(super) relations: Relations,
    /// What a context said of relations that are not in `relations`.
    // bounded: `remembered`.
    pub(super) imported: HashMap<String, Option<ImportedRelation>>,
    pub(super) imports: Imports,
    /// A context was asked for the properties without a frame.
    pub(super) asked_for_properties: bool,
    /// `logical-definition-view-relation`.
    pub(super) view: Option<String>,
    /// The events of the last clause.
    // bounded: some for each part of one clause, or of the header.
    events: VecDeque<(DocumentPosition, OboEvent)>,
    /// The clause that is translated now.
    pub(super) at: DocumentPosition,
    // bounded: `remembered`.
    properties: HashSet<(EntityKind, String)>,
    // bounded: one for each term that OBO itself has.
    labelled: HashSet<&'static str>,
    /// The `namespace` of a frame without one.
    pub(super) namespace: Option<String>,
    // bounded: `remembered`.
    pub(super) defined: HashSet<frame::Defined>,
    pub(super) hashes: frame::Hashes,
    remembered: Budget,
}

pub(super) type Meaning<T> = Result<T, MeaningError>;

impl Translator {
    pub(crate) fn new(relations: Relations, limits: &Limits) -> Self {
        Self {
            ids: Ids::default(),
            relations,
            imported: HashMap::new(),
            imports: Imports::None,
            asked_for_properties: false,
            view: None,
            events: VecDeque::new(),
            at: DocumentPosition::START,
            properties: HashSet::new(),
            labelled: HashSet::new(),
            namespace: None,
            defined: HashSet::new(),
            hashes: frame::Hashes::default(),
            remembered: Budget::new(Held::Remembered, limits.remembered_bytes),
        }
    }

    pub(crate) fn next_event(&mut self) -> Option<(DocumentPosition, OboEvent)> {
        self.events.pop_front()
    }

    #[cfg(feature = "format")]
    pub(crate) fn has_events(&self) -> bool {
        !self.events.is_empty()
    }

    pub(super) fn emit(&mut self, event: OboEvent) {
        self.events.push_back((self.at, event));
    }

    pub(super) fn axiom(&mut self, axiom: Axiom) {
        self.emit(OboEvent::Axiom(Box::new(axiom)));
    }

    pub(super) fn untranslated(&mut self, what: Untranslated) {
        self.emit(OboEvent::Untranslated(what));
    }

    /// Say which clause a wrong meaning is in.
    pub(super) fn located<T>(&self, result: Meaning<T>) -> Result<T, ReadError> {
        result.map_err(|error| ReadError::meaning(self.at, error))
    }

    /// The IRI of an ID. The ID can be short for another.
    pub(super) fn iri(&self, id: &str) -> Result<Iri<String>, ReadError> {
        let id = if id.contains(':') {
            id
        } else {
            self.relations.long_id(id)
        };
        self.located(self.ids.resolve(id))
    }

    pub(super) fn class(&self, id: &str) -> Result<ClassExpression, ReadError> {
        Ok(ClassExpression::named(self.iri(id)?))
    }

    /// What a relation is that has no frame here.
    fn imported(&self, id: &str) -> Result<&ImportedRelation, ReadError> {
        self.imported
            .get(id)
            .and_then(Option::as_ref)
            .ok_or_else(|| {
                ReadError::meaning(
                    self.at,
                    MeaningError::ImportedRelation { id: id.to_owned() },
                )
            })
    }

    /// Whether the relation makes annotations.
    pub(super) fn role(&self, id: &str) -> Result<RelationRole, ReadError> {
        match self.relations.get(id) {
            Some(relation) => Ok(relation.role),
            None if self.imports == Imports::None => Ok(RelationRole::default()),
            None => Ok(self.imported(id)?.role()),
        }
    }

    /// What a relationship with the relation is about.
    pub(super) fn level(&self, id: &str) -> Result<RelationLevel, ReadError> {
        match self.relations.get(id) {
            Some(relation) => Ok(relation.level),
            None if self.imports == Imports::None => Ok(RelationLevel::default()),
            None => Ok(self.imported(id)?.level()),
        }
    }

    /// The IRI of a relation. That of an ID without a prefix can depend on its
    /// frame, and so on an imported document.
    pub(super) fn relation_iri(&self, id: &str) -> Result<Iri<String>, ReadError> {
        if self.imports == Imports::None || id.contains(':') || self.relations.get(id).is_some() {
            return self.iri(id);
        }
        Ok(self.imported(id)?.iri().clone())
    }

    pub(super) fn object_property(
        &mut self,
        id: &str,
    ) -> Result<ObjectPropertyExpression, ReadError> {
        let iri = self.relation_iri(id)?;
        self.declare(EntityKind::ObjectProperty, &iri)?;
        Ok(ObjectPropertyExpression::named(iri))
    }

    pub(super) fn annotation_property(&mut self, id: &str) -> Result<Iri<String>, ReadError> {
        let iri = self.iri(id)?;
        self.declare(EntityKind::AnnotationProperty, &iri)?;
        Ok(iri)
    }

    /// The annotation property of a tag or qualifier.
    pub(super) fn tag_property(&mut self, tag: &str) -> Result<Iri<String>, ReadError> {
        let known = Term::of(tag);
        let iri = match known {
            Some(term) => term.iri(),
            None => {
                if tag.contains(':') || self.relations.is_property(tag) {
                    let iri = self.relation_iri(tag)?;
                    self.declare(EntityKind::AnnotationProperty, &iri)?;
                    return Ok(iri);
                }
                format!("{OBO_IN_OWL}{tag}")
            }
        };
        let iri = self.located(Ids::parse(tag, iri))?;
        self.declare(EntityKind::AnnotationProperty, &iri)?;
        if let Some(term) = known
            && let Some(label) = term.label
            && self.labelled.insert(term.tag)
        {
            let property = self.located(Ids::parse(tag, Self::known(Term::LABEL)))?;
            let label = AnnotationValue::Literal(OwlLiteral::string(label));
            self.axiom(Axiom::annotation_assertion(
                property,
                AnnotationSubject::Iri(iri.clone()),
                label,
            ));
        }
        Ok(iri)
    }

    pub(super) fn known(tag: &str) -> String {
        Term::of(tag).map_or_else(|| format!("{OBO_IN_OWL}{tag}"), Term::iri)
    }

    /// Declare a property at its first use.
    pub(super) fn declare(&mut self, kind: EntityKind, iri: &Iri<String>) -> Result<(), ReadError> {
        let entry = (kind, iri.as_str().to_owned());
        if self.properties.contains(&entry) {
            return Ok(());
        }
        self.remember(iri.as_str().len() + Budget::ENTRY)?;
        self.properties.insert(entry);
        self.axiom(Axiom::declaration(Entity::new(kind, iri.clone())));
        Ok(())
    }

    pub(super) fn remember(&mut self, bytes: usize) -> Result<(), ReadError> {
        let at = self.at;
        self.remembered
            .charge(bytes)
            .map_err(|exceeded| ReadError::limit(at, exceeded))
    }

    pub(super) fn annotation(&mut self, tag: &str, value: &str) -> Result<Annotation, ReadError> {
        Ok(Annotation::new(self.tag_property(tag)?, Self::text(value)))
    }

    pub(super) fn text(value: &str) -> AnnotationValue {
        AnnotationValue::Literal(OwlLiteral::string(value))
    }

    pub(super) fn truth(value: bool) -> Result<AnnotationValue, MeaningError> {
        Self::typed(if value { "true" } else { "false" }, "xsd:boolean", || {
            format!("{XSD}boolean")
        })
    }

    pub(super) fn typed(
        lexical: &str,
        id: &str,
        iri: impl FnOnce() -> String,
    ) -> Result<AnnotationValue, MeaningError> {
        OwlLiteral::typed(lexical, Ids::parse(id, iri())?)
            .map(AnnotationValue::Literal)
            .map_err(|_| MeaningError::Datatype(id.to_owned()))
    }

    /// Read the qualifiers at the end of a clause, and check that it ends.
    pub(super) fn rest<'a>(
        &mut self,
        mut value: Value<'a>,
    ) -> Result<Vec<Qualifier<'a>>, ReadError> {
        let qualifiers = value.qualifiers()?;
        value.end()?;
        Ok(qualifiers)
    }

    /// The qualifiers that are not part of the axiom itself. What `logic`
    /// cannot use is reported.
    pub(super) fn annotations(
        &mut self,
        tag: &str,
        qualifiers: &[Qualifier<'_>],
        logic: Logic,
    ) -> Result<Vec<Annotation>, ReadError> {
        let mut annotations = Vec::new();
        for (at, qualifier) in qualifiers.iter().enumerate() {
            if !restriction::is_logical(&qualifier.name) {
                annotations.push(self.annotation(&qualifier.name, &qualifier.value)?);
            } else if !logic.uses(qualifiers, at) {
                self.without_effect(tag, qualifier);
            }
        }
        Ok(annotations)
    }

    pub(super) fn without_effect(&mut self, tag: &str, qualifier: &Qualifier<'_>) {
        self.untranslated(Untranslated::Qualifier {
            tag: tag.to_owned(),
            name: qualifier.name.clone().into_owned(),
            value: qualifier.value.clone().into_owned(),
        });
    }

    /// The end of a clause that makes no annotation.
    pub(super) fn end(&mut self, tag: &str, value: Value<'_>) -> Result<(), ReadError> {
        for qualifier in self.rest(value)? {
            self.without_effect(tag, &qualifier);
        }
        Ok(())
    }

    /// The last step of most clauses: qualifiers, end, axiom.
    pub(super) fn finish(
        &mut self,
        tag: &str,
        value: Value<'_>,
        axiom: Axiom,
    ) -> Result<(), ReadError> {
        let qualifiers = self.rest(value)?;
        let annotations = self.annotations(tag, &qualifiers, Logic::None)?;
        self.axiom(axiom.with_annotations(AxiomAnnotations::new(annotations)));
        Ok(())
    }
}
