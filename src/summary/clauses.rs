//! Which names of a clause stand for an entity. This follows what the
//! translation of the clause declares; `tests/summary` holds the two together.

use {
    super::{
        entities::{Condition, Name, Naming},
        scan::Scan,
    },
    crate::{
        error::ReadError,
        relations::RelationRole,
        translate::{FLAGS, GCI_FILLER, GCI_RELATION, is_logical, value_of},
        value::{Qualifier, Value, Xref},
        vocabulary::{OBO, Term},
    },
    owl_structural_model::EntityKind,
};

pub(super) type Scanned = Result<(), ReadError>;

/// Whether the relation of a frame is of the one or the other kind stands
/// further on. A clause that only one of them can read is no error here: the
/// second pass knows. A limit is one.
fn if_readable(result: Scanned) -> Scanned {
    match result {
        Err(error @ ReadError::Limit { .. }) => Err(error),
        Ok(()) | Err(_) => Ok(()),
    }
}

impl Scan {
    pub(super) fn note(
        &mut self,
        naming: Naming,
        kind: EntityKind,
        id: &str,
        only_if: Option<Condition>,
    ) -> Scanned {
        self.entities.note(naming, kind, id, self.at, only_if)
    }

    pub(super) fn tag(&mut self, tag: &str, only_if: Option<Condition>) -> Scanned {
        self.note(Naming::Tag, EntityKind::AnnotationProperty, tag, only_if)
    }

    fn object_property(&mut self, id: &str, only_if: Option<Condition>) -> Scanned {
        self.note(Naming::Relation, EntityKind::ObjectProperty, id, only_if)
    }

    fn annotation_property(&mut self, id: &str) -> Scanned {
        self.note(Naming::Id, EntityKind::AnnotationProperty, id, None)
    }

    fn qualifiers(&mut self, qualifiers: &[Qualifier<'_>], only_if: Option<Condition>) -> Scanned {
        for qualifier in qualifiers {
            if !is_logical(&qualifier.name) {
                self.tag(&qualifier.name, only_if)?;
            }
        }
        Ok(())
    }

    /// The qualifiers at the end of a clause.
    pub(super) fn rest(&mut self, mut value: Value<'_>, only_if: Option<Condition>) -> Scanned {
        let qualifiers = value.qualifiers()?;
        value.end()?;
        self.qualifiers(&qualifiers, only_if)
    }

    pub(super) fn header_clause(&mut self, tag: &str, mut value: Value<'_>) -> Scanned {
        match tag {
            "owl-axioms" | "ontology" | "data-version" | "idspace" => Ok(()),
            "subsetdef" => {
                self.annotation_property(&value.identifier()?)?;
                value.quoted()?;
                self.tag(tag, None)?;
                self.tag(Term::COMMENT, None)?;
                self.rest(value, None)
            }
            "synonymtypedef" => {
                self.annotation_property(&value.identifier()?)?;
                value.quoted()?;
                self.tag(tag, None)?;
                self.tag(Term::LABEL, None)?;
                if !value.is_finished() {
                    self.scope(&value.identifier()?)?;
                    self.tag(Term::SCOPE, None)?;
                }
                self.rest(value, None)
            }
            _ => {
                if tag == "logical-definition-view-relation" {
                    self.view = Some(value.clone().identifier()?.into_owned());
                }
                self.common_clause(tag, value, None)
            }
        }
    }

    fn scope(&mut self, scope: &str) -> Scanned {
        match scope {
            "EXACT" | "BROAD" | "NARROW" | "RELATED" => self.tag(scope, None),
            other => self.annotation_property(other),
        }
    }

    /// A clause that is an annotation.
    pub(super) fn common_clause(
        &mut self,
        tag: &str,
        mut value: Value<'_>,
        only_if: Option<Condition>,
    ) -> Scanned {
        match tag {
            "property_value" => {
                let property = value.identifier()?;
                if value.is_quoted() {
                    value.quoted()?;
                } else {
                    value.identifier()?;
                }
                if !value.is_finished() {
                    value.identifier()?;
                }
                self.note(
                    Naming::Property,
                    EntityKind::AnnotationProperty,
                    &property,
                    only_if,
                )?;
                return self.rest(value, only_if);
            }
            "synonym" => return self.synonym(value),
            "def" | "expand_expression_to" | "expand_assertion_to" => {
                value.quoted()?;
                if value.is_list() {
                    self.sources(&value.xrefs()?)?;
                }
            }
            Term::XREF => {
                if value.xref()?.description.is_some() {
                    self.tag(Term::LABEL, None)?;
                }
            }
            "subset" | "replaced_by" | "consider" | "alt_id" | "disjoint_over" => {
                value.identifier()?;
            }
            tag if FLAGS.contains(&tag) => {
                value.boolean()?;
            }
            _ => {
                let _ = value.unquoted();
            }
        }
        self.tag(tag, only_if)?;
        self.rest(value, only_if)
    }

    fn sources(&mut self, xrefs: &[Xref<'_>]) -> Scanned {
        if xrefs.is_empty() {
            return Ok(());
        }
        self.tag(Term::XREF, None)
    }

    fn synonym(&mut self, mut value: Value<'_>) -> Scanned {
        value.quoted()?;
        let mut scope = None;
        while !value.is_finished() && !value.is_list() {
            let word = value.identifier()?;
            if scope.is_some() {
                self.tag(Term::SYNONYM_TYPE, None)?;
            } else {
                scope = Some(word);
            }
        }
        self.scope(scope.as_deref().unwrap_or("RELATED"))?;
        if value.is_list() {
            self.sources(&value.xrefs()?)?;
        }
        self.rest(value, None)
    }

    /// The relation of the `gci_` qualifiers.
    fn narrowed(&mut self, qualifiers: &[Qualifier<'_>], only_if: Option<Condition>) -> Scanned {
        match (
            value_of(qualifiers, GCI_RELATION),
            value_of(qualifiers, GCI_FILLER),
        ) {
            (Some(relation), Some(_)) => self.object_property(relation, only_if),
            _ => Ok(()),
        }
    }

    pub(super) fn term_clause(&mut self, tag: &str, mut value: Value<'_>) -> Scanned {
        match tag {
            "is_a" | "disjoint_from" | "equivalent_to" => {
                value.identifier()?;
                let qualifiers = value.qualifiers()?;
                value.end()?;
                self.narrowed(&qualifiers, None)?;
                self.qualifiers(&qualifiers, None)
            }
            "relationship" => {
                let relation = value.identifier()?;
                value.identifier()?;
                let qualifiers = value.qualifiers()?;
                value.end()?;
                let logical = self.related(&relation)?;
                self.narrowed(&qualifiers, logical)?;
                self.qualifiers(&qualifiers, None)
            }
            "intersection_of" | "union_of" => {
                let first = value.identifier()?;
                if !value.is_finished() {
                    value.identifier()?;
                    self.object_property(&first, None)?;
                }
                if let Some(view) = self.view.take() {
                    let noted = self.object_property(&view, None);
                    self.view = Some(view);
                    noted?;
                }
                self.rest(value, None)
            }
            "alt_id" => {
                self.replaced(EntityKind::Class, value.clone(), None)?;
                self.common_clause(tag, value, None)
            }
            _ => self.common_clause(tag, value, None),
        }
    }

    /// The relation of a `relationship`, as what it turns out to be. Gives the
    /// condition for that of an object property.
    fn related(&mut self, relation: &str) -> Result<Option<Condition>, ReadError> {
        let name = self.entities.name(relation, self.at)?;
        for role in [
            RelationRole::ObjectProperty,
            RelationRole::AnnotationProperty,
        ] {
            self.note(
                Naming::Relation,
                role.entity_kind(),
                relation,
                name.when(role),
            )?;
        }
        Ok(name.when(RelationRole::ObjectProperty))
    }

    /// An `alt_id`, whose value is an entity of its own.
    fn replaced(
        &mut self,
        kind: EntityKind,
        mut value: Value<'_>,
        only_if: Option<Condition>,
    ) -> Scanned {
        let id = value.identifier()?;
        match only_if {
            None => self.entities.declare(kind, &id, self.at)?,
            Some(_) => self.note(Naming::Id, kind, &id, only_if)?,
        }
        self.tag(Term::REPLACED_BY, only_if)?;
        // Tags that no document can have, for they are no shorthand.
        self.note(
            Naming::Id,
            EntityKind::AnnotationProperty,
            &format!("{OBO}{}", Term::OBSOLESCENCE_REASON),
            only_if,
        )
    }

    pub(super) fn instance_clause(&mut self, tag: &str, mut value: Value<'_>) -> Scanned {
        match tag {
            "instance_of" => {
                value.identifier()?;
                self.rest(value, None)
            }
            "relationship" => {
                let relation = value.identifier()?;
                value.identifier()?;
                self.related(&relation)?;
                self.rest(value, None)
            }
            _ => self.common_clause(tag, value, None),
        }
    }

    /// A clause of a relation, which is an object property or an annotation
    /// property: `own` tells which of the two readings counts.
    pub(super) fn relation_clause(&mut self, own: Name, tag: &str, value: Value<'_>) -> Scanned {
        let object = own.when(RelationRole::ObjectProperty);
        let annotation = own.when(RelationRole::AnnotationProperty);
        let as_object = match tag {
            "intersection_of" | "union_of" => return Ok(()),
            "is_a" => {
                return if_readable(self.with_relations(1, tag, value, object));
            }
            "relationship" => return if_readable(self.annotation_relationship(value)),
            "disjoint_from" | "equivalent_to" | "inverse_of" | "transitive_over" => {
                self.with_relations(1, tag, value.clone(), object)
            }
            "holds_over_chain" | "equivalent_to_chain" => {
                self.with_relations(2, tag, value.clone(), object)
            }
            "domain" | "range" => {
                let mut value = value.clone();
                value.identifier().and_then(|_| self.rest(value, object))
            }
            "is_transitive"
            | "is_reflexive"
            | "is_symmetric"
            | "is_asymmetric"
            | "is_functional"
            | "is_inverse_functional" => {
                if !value.clone().boolean()? {
                    return self.common_clause(tag, value, None);
                }
                let mut value = value.clone();
                value.boolean()?;
                self.rest(value, object)
            }
            "alt_id" => self.replaced(EntityKind::ObjectProperty, value.clone(), object),
            _ => return self.common_clause(tag, value, None),
        };
        if_readable(as_object)?;
        if_readable(self.common_clause(tag, value, annotation))
    }

    /// The clause of an object property that names `count` others.
    fn with_relations(
        &mut self,
        count: usize,
        tag: &str,
        mut value: Value<'_>,
        only_if: Option<Condition>,
    ) -> Scanned {
        for _ in 0..count {
            self.object_property(&value.identifier()?, only_if)?;
        }
        if tag == "equivalent_to_chain" {
            self.note(
                Naming::Id,
                EntityKind::AnnotationProperty,
                &format!("{OBO}{}", Term::REVERSIBLE_CHAIN),
                only_if,
            )?;
        }
        self.rest(value, only_if)
    }

    /// A `relationship` of a relation says something only if it is an
    /// annotation.
    fn annotation_relationship(&mut self, mut value: Value<'_>) -> Scanned {
        let relation = value.identifier()?;
        value.identifier()?;
        let name = self.entities.name(&relation, self.at)?;
        let only_if = name.when(RelationRole::AnnotationProperty);
        self.note(
            Naming::Relation,
            EntityKind::AnnotationProperty,
            &relation,
            only_if,
        )?;
        self.rest(value, only_if)
    }
}
