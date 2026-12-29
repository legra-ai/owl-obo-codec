use {
    crate::{
        error::{MeaningError, ReadError},
        item::{Clause, FrameKind},
        limits::{Budget, Exceeded},
        value::Xref,
    },
    owl_structural_model::EntityKind,
    std::collections::{HashMap, HashSet},
};

/// What a relation is in OWL.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum RelationRole {
    /// An object property.
    #[default]
    ObjectProperty,
    /// An annotation property: the relation has `is_metadata_tag: true`.
    AnnotationProperty,
}

impl RelationRole {
    pub(crate) fn entity_kind(self) -> EntityKind {
        match self {
            Self::ObjectProperty => EntityKind::ObjectProperty,
            Self::AnnotationProperty => EntityKind::AnnotationProperty,
        }
    }
}

/// Whether a relationship is about all members of a class, or about the class
/// as a thing of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RelationLevel {
    /// About all members.
    #[default]
    Members,
    /// About the class: the relation has `is_class_level: true`.
    Class,
}

/// What other frames need to know of a relation.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Relation {
    /// What it is in OWL.
    pub role: RelationRole,
    /// What a relationship with it is about.
    pub level: RelationLevel,
    /// The ID that its own ID is short for, such as `BFO:0000050` for
    /// `part_of`.
    pub stands_for: Option<String>,
}

impl Relation {
    /// Take the reference, if it is better than what is there: the last one
    /// to RO or BFO, or else the first.
    fn refer(&mut self, own: &str, xref: &Xref<'_>) {
        let formal = ["RO:", "BFO:"]
            .iter()
            .any(|space| xref.id.starts_with(space));
        if !own.contains(':') && xref.id != own && (formal || self.stands_for.is_none()) {
            self.stands_for = Some(xref.id.clone().into_owned());
        }
    }

    fn held_bytes(&self) -> usize {
        self.stands_for.as_ref().map_or(0, String::len)
    }
}

/// The relations that a document declares, as
/// [`OboReader::declared_relations`](crate::OboReader::declared_relations)
/// gives them.
#[derive(Debug, Clone, Default)]
pub struct Relations {
    // bounded: the limit of the first pass.
    declared: HashMap<String, Relation>,
    /// The names without a prefix of undeclared properties in
    /// `property_value` clauses.
    // bounded: the limit of the first pass.
    used: HashSet<String>,
}

impl Relations {
    /// No relations.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a relation, such as one of an imported document. It replaces one
    /// with the same ID.
    pub fn declare(&mut self, id: impl Into<String>, relation: Relation) {
        self.declared.insert(id.into(), relation);
    }

    /// What is known of the relation.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&Relation> {
        self.declared.get(id)
    }

    /// Every relation with its ID, in no order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Relation)> {
        self.declared
            .iter()
            .map(|(id, relation)| (id.as_str(), relation))
    }

    /// The ID that this one is short for, or itself.
    pub(crate) fn long_id<'a>(&'a self, id: &'a str) -> &'a str {
        self.get(id)
            .and_then(|relation| relation.stands_for.as_deref())
            .unwrap_or(id)
    }

    /// Whether an ID is short for another.
    pub(crate) fn has_shorthand(&self) -> bool {
        self.declared
            .values()
            .any(|relation| relation.stands_for.is_some())
    }

    /// Whether the name is one of a property of this document, and not only a
    /// word in a qualifier.
    pub(crate) fn is_property(&self, name: &str) -> bool {
        self.declared.contains_key(name) || self.used.contains(name)
    }

    /// The names of [`Self::is_property`] that have no frame.
    pub(crate) fn undeclared_properties(&self) -> impl Iterator<Item = &str> {
        self.used
            .iter()
            .map(String::as_str)
            .filter(|name| !self.declared.contains_key(*name))
    }

    /// Remember the property of a `property_value` clause.
    pub(crate) fn use_property(
        &mut self,
        clause: Clause<'_>,
        budget: &mut Budget,
    ) -> Result<(), ReadError> {
        let at = clause.position();
        let name = clause.into_value().identifier()?;
        if name.contains(':') || self.used.contains(name.as_ref()) {
            return Ok(());
        }
        budget
            .charge(name.len() + Budget::ENTRY)
            .map_err(|exceeded| ReadError::limit(at, exceeded))?;
        self.used.insert(name.into_owned());
        Ok(())
    }

    /// The start of a frame.
    pub(crate) fn open(&mut self, id: &str, budget: &mut Budget) -> Result<(), Exceeded> {
        if !self.declared.contains_key(id) {
            budget.charge(id.len() + Budget::ENTRY)?;
            self.declared.insert(id.to_owned(), Relation::default());
        }
        Ok(())
    }

    /// Change a relation whose frame was opened.
    pub(crate) fn change(
        &mut self,
        id: &str,
        budget: &mut Budget,
        change: impl FnOnce(&mut Relation),
    ) -> Result<(), Exceeded> {
        if let Some(relation) = self.declared.get_mut(id) {
            change(relation);
            budget.charge(relation.held_bytes())?;
        }
        Ok(())
    }

    pub(crate) fn refer(
        &mut self,
        id: &str,
        xref: &Xref<'_>,
        budget: &mut Budget,
    ) -> Result<(), Exceeded> {
        self.change(id, budget, |relation| relation.refer(id, xref))
    }
}

/// Finds what the frames of a document say of its relations.
#[derive(Debug, Default)]
pub(crate) struct RelationScan {
    /// Whether the current frame is one of a relation.
    is_relation: bool,
    /// Its ID, after the first clause.
    current: Option<String>,
}

impl RelationScan {
    pub(crate) fn frame(&mut self, kind: FrameKind<'_>) {
        self.is_relation = kind == FrameKind::Typedef;
        self.current = None;
    }

    /// Whether [`Self::clause`] has to see the clause.
    pub(crate) fn needs(&self, clause: &Clause<'_>) -> bool {
        self.is_relation || clause.tag().as_str() == "property_value"
    }

    pub(crate) fn clause(
        &mut self,
        clause: Clause<'_>,
        relations: &mut Relations,
        budget: &mut Budget,
    ) -> Result<(), ReadError> {
        let tag = clause.tag();
        if tag.as_str() == "property_value" {
            return relations.use_property(clause, budget);
        }
        let at = clause.position();
        let mut value = clause.into_value();
        let Some(id) = &self.current else {
            if tag.as_str() != "id" {
                return Err(ReadError::meaning(at, MeaningError::NoId));
            }
            let id = value.identifier()?.into_owned();
            relations
                .open(&id, budget)
                .map_err(|exceeded| ReadError::limit(at, exceeded))?;
            self.current = Some(id);
            return Ok(());
        };
        match tag.as_str() {
            "xref" => relations.refer(id, &value.xref()?, budget),
            "is_metadata_tag" if value.boolean()? => relations.change(id, budget, |relation| {
                relation.role = RelationRole::AnnotationProperty;
            }),
            "is_class_level" if value.boolean()? => relations.change(id, budget, |relation| {
                relation.level = RelationLevel::Class;
            }),
            _ => Ok(()),
        }
        .map_err(|exceeded| ReadError::limit(at, exceeded))
    }
}
