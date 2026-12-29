//! What is kept of a frame while its clauses come one by one.

use {
    super::{restriction::Logic, translator::Translator},
    crate::{
        Limits,
        error::{MeaningError, ReadError},
        event::Untranslated,
        item::{Clause, FrameKind},
        limits::{Budget, Held},
        relations::RelationRole,
        value::Value,
        vocabulary::Term,
    },
    iri_rfc3987::Iri,
    owl_structural_model::{
        Annotation, Axiom, AxiomAnnotations, ClassExpression, Entity, EntityKind,
        ObjectPropertyExpression,
    },
    rdf_structural_model::DocumentPosition,
    std::hash::{BuildHasher, RandomState},
};

/// A term that has the operands of a definition, without its ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct Defined(u64, u64);

/// Two hash functions that no document can know.
#[derive(Debug, Default)]
pub(super) struct Hashes(RandomState, RandomState);

impl Hashes {
    fn of(&self, id: &str, operator: Operator) -> Defined {
        let term = (id, operator.tag());
        Defined(self.0.hash_one(term), self.1.hash_one(term))
    }
}

/// Which definition the clauses of a frame make together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Operator {
    Intersection,
    Union,
}

impl Operator {
    pub(super) fn of(tag: &str) -> Option<Self> {
        [Self::Intersection, Self::Union]
            .into_iter()
            .find(|operator| operator.tag() == tag)
    }

    const fn tag(self) -> &'static str {
        match self {
            Self::Intersection => "intersection_of",
            Self::Union => "union_of",
        }
    }
}

/// The clauses of one operator in one frame.
#[derive(Debug)]
struct Operands {
    operator: Operator,
    first: DocumentPosition,
    // bounded: `Limits::operand_bytes`.
    classes: Vec<ClassExpression>,
    // bounded: `Limits::operand_bytes`.
    annotations: Vec<Annotation>,
}

/// What a frame is about.
#[derive(Debug, Clone)]
pub(super) enum Subject {
    /// The frame has not given its ID yet.
    Unknown,
    /// A class, a property or an individual.
    Known {
        id: String,
        iri: Iri<String>,
        kind: EntityKind,
    },
    /// The frame has no meaning in OBO 1.4.
    Skipped,
}

/// The current frame.
#[derive(Debug)]
pub(crate) struct Frame {
    kind: Kind,
    pub(super) subject: Subject,
    // bounded: one for each operator.
    operands: Vec<Operands>,
    held: Budget,
    start: DocumentPosition,
    namespace: Namespace,
}

/// Where the namespace of a frame comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Namespace {
    /// The `default-namespace` of the header.
    Default,
    /// A clause of its own.
    Own,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Term,
    Typedef,
    Instance,
    Other,
}

impl Frame {
    pub(crate) fn is_finished(&self) -> bool {
        !matches!(self.subject, Subject::Unknown)
    }
}

impl Translator {
    pub(crate) fn open(
        &mut self,
        kind: FrameKind<'_>,
        start: DocumentPosition,
        limits: &Limits,
    ) -> Frame {
        self.at = start;
        let kind = match kind {
            FrameKind::Term => Kind::Term,
            FrameKind::Typedef => Kind::Typedef,
            FrameKind::Instance => Kind::Instance,
            FrameKind::Other(name) => {
                self.untranslated(Untranslated::Frame {
                    name: name.to_owned(),
                });
                Kind::Other
            }
        };
        Frame {
            kind,
            subject: match kind {
                Kind::Other => Subject::Skipped,
                Kind::Term | Kind::Typedef | Kind::Instance => Subject::Unknown,
            },
            operands: Vec::new(),
            held: Budget::new(Held::Operands, limits.operand_bytes),
            start,
            namespace: Namespace::Default,
        }
    }

    pub(crate) fn clause(
        &mut self,
        frame: &mut Frame,
        clause: Clause<'_>,
    ) -> Result<(), ReadError> {
        self.at = clause.position();
        let tag = clause.tag().as_str();
        let value = clause.into_value();
        if tag == Term::NAMESPACE {
            frame.namespace = Namespace::Own;
        }
        match frame.subject.clone() {
            Subject::Skipped => Ok(()),
            Subject::Unknown => {
                if tag != "id" {
                    return Err(ReadError::meaning(self.at, MeaningError::NoId));
                }
                self.identify(frame, value)
            }
            Subject::Known { id, iri, kind } => match kind {
                EntityKind::Class => match Operator::of(tag) {
                    Some(operator) => self.operand(frame, operator, value),
                    None => self.term_clause(iri, tag, value),
                },
                EntityKind::NamedIndividual => self.instance_clause(iri, tag, value),
                EntityKind::ObjectProperty => {
                    let property = ObjectPropertyExpression::named(iri.clone());
                    self.typedef_clause(&id, iri, property, tag, value)
                }
                _ => self.metadata_clause(&id, iri, tag, value),
            },
        }
    }

    /// The `id` clause: section 5.1.
    fn identify(&mut self, frame: &mut Frame, mut value: Value<'_>) -> Result<(), ReadError> {
        let id = value.identifier()?.into_owned();
        let qualifiers = self.rest(value)?;
        let kind = match frame.kind {
            Kind::Term | Kind::Other => EntityKind::Class,
            Kind::Instance => EntityKind::NamedIndividual,
            Kind::Typedef => match self.relations.get(&id).map(|known| known.role) {
                Some(RelationRole::AnnotationProperty) => EntityKind::AnnotationProperty,
                Some(RelationRole::ObjectProperty) | None => EntityKind::ObjectProperty,
            },
        };
        let iri = self.iri(&id)?;
        match frame.kind {
            Kind::Typedef => {
                self.declare(kind, &iri)?;
                if !id.contains(':') && self.relations.long_id(&id) != id {
                    self.annotate(iri.clone(), Term::SHORTHAND, Self::text(&id), Vec::new())?;
                }
            }
            Kind::Term | Kind::Instance | Kind::Other => {
                self.axiom(Axiom::declaration(Entity::new(kind, iri.clone())));
            }
        }
        let annotations = self.annotations("id", &qualifiers, Logic::None)?;
        self.annotate(iri.clone(), "id", Self::text(&id), annotations)?;
        frame.subject = Subject::Known { id, iri, kind };
        Ok(())
    }

    /// One `intersection_of` or `union_of` of a term.
    fn operand(
        &mut self,
        frame: &mut Frame,
        operator: Operator,
        mut value: Value<'_>,
    ) -> Result<(), ReadError> {
        frame
            .held
            .charge(value.remaining_bytes() + Budget::ENTRY)
            .map_err(|exceeded| ReadError::limit(self.at, exceeded))?;
        let first = value.identifier()?;
        let second = if value.is_finished() {
            None
        } else {
            Some(value.identifier()?)
        };
        let qualifiers = self.rest(value)?;
        let logic = match &second {
            Some(_) => Logic::Restriction(self.level(&first)?),
            None => Logic::None,
        };
        let class = match second {
            Some(class) => self.restriction(&first, &class, &qualifiers)?,
            None => self.class(&first)?,
        };
        let annotations = self.annotations(operator.tag(), &qualifiers, logic)?;
        let at = match frame
            .operands
            .iter()
            .position(|operands| operands.operator == operator)
        {
            Some(at) => at,
            None => {
                frame.operands.push(Operands {
                    operator,
                    first: self.at,
                    classes: Vec::new(),
                    annotations: Vec::new(),
                });
                frame.operands.len() - 1
            }
        };
        let operands = &mut frame.operands[at];
        operands.classes.push(class);
        operands.annotations.extend(annotations);
        Ok(())
    }

    /// The end of a frame: the definitions that needed all its clauses.
    pub(crate) fn close(&mut self, frame: Frame) -> Result<(), ReadError> {
        if !frame.is_finished() {
            return Err(ReadError::meaning(frame.start, MeaningError::NoId));
        }
        let Subject::Known { id, iri, .. } = frame.subject else {
            return Ok(());
        };
        if frame.namespace == Namespace::Default
            && let Some(namespace) = self.namespace.clone()
        {
            self.at = frame.start;
            self.annotate(
                iri.clone(),
                Term::NAMESPACE,
                Self::text(&namespace),
                Vec::new(),
            )?;
        }
        for operands in frame.operands {
            self.at = operands.first;
            self.define(&id, &iri, operands)?;
        }
        Ok(())
    }

    fn define(&mut self, id: &str, iri: &Iri<String>, operands: Operands) -> Result<(), ReadError> {
        let operator = operands.operator;
        let tag = operator.tag();
        // Merged, two frames are one definition; apart, they would be two.
        self.remember(size_of::<Defined>() * 2)?;
        if !self.defined.insert(self.hashes.of(id, operator)) {
            let id = id.to_owned();
            return Err(ReadError::meaning(
                self.at,
                MeaningError::DividedOperands { id, tag },
            ));
        }
        let class = match operator {
            Operator::Intersection => ClassExpression::object_intersection_of(operands.classes),
            Operator::Union => ClassExpression::object_union_of(operands.classes),
        };
        let class = self.located(class.map_err(|_| MeaningError::SingleOperand(tag)))?;
        let class = match self.view.clone() {
            Some(view) => {
                ClassExpression::object_some_values_from(self.object_property(&view)?, class)
            }
            None => class,
        };
        let term = ClassExpression::named(iri.clone());
        let axiom = Axiom::equivalent_classes(vec![term, class]);
        let axiom = self.located(axiom.map_err(|_| MeaningError::SingleOperand(tag)))?;
        self.axiom(axiom.with_annotations(AxiomAnnotations::new(operands.annotations)));
        Ok(())
    }
}
