//! The entities of a document. What an ID means can depend on a frame at the
//! end, so such an ID is kept until then.

use {
    crate::{
        error::{MeaningError, ReadError},
        ids::Ids,
        limits::{Budget, Held},
        relations::{RelationRole, Relations},
        vocabulary::{OBO_IN_OWL, Term},
    },
    iri_rfc3987::Iri,
    owl_structural_model::{DeclarationFacts, Entity, EntityKind},
    rdf_structural_model::DocumentPosition,
    std::{
        collections::{BTreeSet, HashMap, HashSet},
        num::NonZeroUsize,
    },
};

/// An ID or a tag that is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct Name(usize);

impl Name {
    /// Something that counts only if this relation is of this kind.
    pub(super) fn when(self, role: RelationRole) -> Option<Condition> {
        Some(Condition {
            relation: self,
            role,
        })
    }
}

/// How a name becomes an IRI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Naming {
    /// The ID of a frame, or of something that is not a relation.
    Id,
    /// The ID of a relation, which can be one of an import.
    Relation,
    /// The same in a `property_value`: not declared if every ontology has it.
    Property,
    /// A tag or the name of a qualifier, which can also be a relation.
    Tag,
}

/// Something that counts only if a relation is of one of the two kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct Condition {
    relation: Name,
    role: RelationRole,
}

/// A name that stands for an entity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Use {
    name: Name,
    naming: Naming,
    kind: EntityKind,
    only_if: Option<Condition>,
}

/// Whether a relation that is not declared can be one of another document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Imports {
    None,
    Some,
}

#[derive(Debug)]
pub(super) struct Entities {
    pub(super) ids: Ids,
    // bounded: `budget`.
    facts: DeclarationFacts,
    /// Each name with the place where it was first.
    // bounded: `budget`.
    names: HashMap<String, (Name, DocumentPosition)>,
    // bounded: `budget`.
    uses: HashSet<Use>,
    /// The uses in the order of the document, so that of two errors always
    /// the same is told.
    // bounded: `budget`.
    in_order: Vec<Use>,
    pub(super) budget: Budget,
}

impl Entities {
    pub(super) fn new(held_bytes: NonZeroUsize) -> Self {
        Self {
            ids: Ids::default(),
            facts: DeclarationFacts::new(),
            names: HashMap::new(),
            uses: HashSet::new(),
            in_order: Vec::new(),
            budget: Budget::new(Held::Summary, held_bytes),
        }
    }

    /// An ID that is an entity whatever the rest of the document says.
    pub(super) fn declare(
        &mut self,
        kind: EntityKind,
        id: &str,
        at: DocumentPosition,
    ) -> Result<(), ReadError> {
        if !id.contains(':') {
            return self.note(Naming::Id, kind, id, at, None);
        }
        let iri = self.ids.resolve(id);
        self.add(
            kind,
            iri.map_err(|error| ReadError::meaning(at, error))?,
            at,
        )
    }

    pub(super) fn declare_entity(
        &mut self,
        entity: Entity,
        at: DocumentPosition,
    ) -> Result<(), ReadError> {
        self.add(entity.kind(), entity.iri().clone(), at)
    }

    fn add(
        &mut self,
        kind: EntityKind,
        iri: Iri<String>,
        at: DocumentPosition,
    ) -> Result<(), ReadError> {
        if self.facts.kinds_of(&iri).is_empty() {
            self.charge(iri.as_str().len() + Budget::ENTRY, at)?;
        }
        self.facts.declare(&Entity::new(kind, iri));
        Ok(())
    }

    pub(super) fn charge(&mut self, bytes: usize, at: DocumentPosition) -> Result<(), ReadError> {
        self.budget
            .charge(bytes)
            .map_err(|exceeded| ReadError::limit(at, exceeded))
    }

    pub(super) fn name(&mut self, text: &str, at: DocumentPosition) -> Result<Name, ReadError> {
        if let Some((name, _)) = self.names.get(text) {
            return Ok(*name);
        }
        self.charge(text.len() + Budget::ENTRY, at)?;
        let name = Name(self.names.len());
        self.names.insert(text.to_owned(), (name, at));
        Ok(name)
    }

    /// A name whose meaning the end of the document tells.
    pub(super) fn note(
        &mut self,
        naming: Naming,
        kind: EntityKind,
        text: &str,
        at: DocumentPosition,
        only_if: Option<Condition>,
    ) -> Result<(), ReadError> {
        let noted = Use {
            name: self.name(text, at)?,
            naming,
            kind,
            only_if,
        };
        if !self.uses.contains(&noted) {
            // In the set and in the list, both with room to grow.
            self.charge(size_of::<Use>() * 4, at)?;
            self.uses.insert(noted);
            self.in_order.push(noted);
        }
        Ok(())
    }

    /// Give each name its meaning. The second part has the relations that only
    /// an import explains.
    pub(super) fn finish(
        mut self,
        relations: &Relations,
        imports: Imports,
    ) -> Result<(DeclarationFacts, BTreeSet<String>, Ids), ReadError> {
        self.uses = HashSet::new();
        let mut names = vec![(String::new(), DocumentPosition::START); self.names.len()];
        for (text, (name, at)) in std::mem::take(&mut self.names) {
            names[name.0] = (text, at);
        }
        let is_unknown = |id: &str| imports == Imports::Some && relations.get(id).is_none();
        let mut unexplained = BTreeSet::new();
        for noted in std::mem::take(&mut self.in_order) {
            if let Some(Condition { relation, role }) = noted.only_if {
                let id = names[relation.0].0.as_str();
                if is_unknown(id) {
                    unexplained.insert(id.to_owned());
                    continue;
                }
                if relations
                    .get(id)
                    .map(|known| known.role)
                    .unwrap_or_default()
                    != role
                {
                    continue;
                }
            }
            let (text, at) = &names[noted.name.0];
            let failed = |error: MeaningError| ReadError::meaning(*at, error);
            let iri = match (noted.naming, Term::of(text)) {
                (Naming::Tag, Some(term)) => Ids::parse(text, term.iri()),
                (Naming::Tag, None) if !text.contains(':') && !relations.is_property(text) => {
                    Ids::parse(text, format!("{OBO_IN_OWL}{text}"))
                }
                (Naming::Tag | Naming::Relation | Naming::Property, _)
                    if !text.contains(':') && is_unknown(text) =>
                {
                    unexplained.insert(text.clone());
                    continue;
                }
                _ if text.contains(':') => self.ids.resolve(text),
                _ => self.ids.resolve(relations.long_id(text)),
            }
            .map_err(failed)?;
            if noted.naming == Naming::Property && Term::is_built_in(iri.as_str()) {
                continue;
            }
            self.add(noted.kind, iri, *at)?;
        }
        Ok((self.facts, unexplained, self.ids))
    }
}
