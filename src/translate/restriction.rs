//! Pairs of a relation and a class: section 5.3 of the specification.

use {
    super::translator::{Meaning, Translator},
    crate::{
        error::{MeaningError, ReadError},
        relations::RelationLevel,
        value::Qualifier,
    },
    owl_structural_model::{Cardinality, ClassExpression, Individual},
};

const EXACT: &str = "cardinality";
const LEAST: &str = "minCardinality";
const MOST: &str = "maxCardinality";
const SOME: &str = "all_some";
const ONLY: &str = "all_only";
const GCI_RELATION: &str = "gci_relation";
const GCI_FILLER: &str = "gci_filler";

/// Whether a qualifier changes the axiom instead of annotating it.
pub(super) fn is_logical(name: &str) -> bool {
    [EXACT, LEAST, MOST, SOME, ONLY, GCI_RELATION, GCI_FILLER].contains(&name)
}

fn value_of<'a>(qualifiers: &'a [Qualifier<'_>], name: &str) -> Option<&'a str> {
    qualifiers
        .iter()
        .find(|qualifier| qualifier.name == name)
        .map(|qualifier| &*qualifier.value)
}

/// Which logical qualifiers a clause can use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Logic {
    /// None: the axiom has no place for them.
    None,
    /// The `gci_` pair, which narrows the subject.
    Subject,
    /// Those that say how many things have the relation, and to what.
    Restriction(RelationLevel),
    /// Both.
    SubjectAndRestriction(RelationLevel),
}

impl Logic {
    fn restriction(self) -> Option<RelationLevel> {
        match self {
            Self::None | Self::Subject => None,
            Self::Restriction(level) | Self::SubjectAndRestriction(level) => Some(level),
        }
    }

    /// Whether the axiom says what the qualifier says. Only the first of a
    /// name counts.
    pub(super) fn uses(self, qualifiers: &[Qualifier<'_>], at: usize) -> bool {
        let name = &*qualifiers[at].name;
        if qualifiers[..at].iter().any(|other| other.name == name) {
            return false;
        }
        let has = |name| value_of(qualifiers, name).is_some();
        if matches!(name, GCI_RELATION | GCI_FILLER) {
            let narrows = matches!(self, Self::Subject | Self::SubjectAndRestriction(_));
            return narrows && has(GCI_RELATION) && has(GCI_FILLER);
        }
        let Some(level) = self.restriction() else {
            return false;
        };
        // In the order in which `Translator::restriction` looks at them.
        let counted = has(EXACT) || has(LEAST) || has(MOST);
        let only = holds(qualifiers, ONLY);
        match (name, &*qualifiers[at].value) {
            (EXACT, _) => true,
            (MOST, _) => !has(EXACT),
            (LEAST, _) => !has(EXACT) && !matches!(number(qualifiers, MOST), Ok(Some(0))),
            (ONLY, "true") | (SOME, "true") if counted => false,
            (ONLY, "true") => true,
            (SOME, "true") => only || level == RelationLevel::Members,
            // It is as the axiom has it.
            (ONLY, "false") => !only,
            (SOME, "false") => only && !counted,
            _ => false,
        }
    }
}

fn holds(qualifiers: &[Qualifier<'_>], name: &str) -> bool {
    value_of(qualifiers, name) == Some("true")
}

fn number(qualifiers: &[Qualifier<'_>], name: &str) -> Meaning<Option<u64>> {
    value_of(qualifiers, name)
        .map(|text| {
            text.parse()
                .map_err(|_| MeaningError::Cardinality(text.to_owned()))
        })
        .transpose()
}

fn both(first: ClassExpression, second: ClassExpression) -> ClassExpression {
    ClassExpression::object_intersection_of(vec![first, second]).expect("two operands are enough")
}

impl Translator {
    /// The class of all things with the relation to the class.
    pub(super) fn restriction(
        &mut self,
        relation: &str,
        class: &str,
        qualifiers: &[Qualifier<'_>],
    ) -> Result<ClassExpression, ReadError> {
        let exact = self.located(number(qualifiers, EXACT))?;
        let least = self.located(number(qualifiers, LEAST))?;
        let most = self.located(number(qualifiers, MOST))?;
        let property = self.object_property(relation)?;
        let filler = self.class(class)?;
        let at_least = |number, property, filler| {
            ClassExpression::object_min_cardinality(Cardinality::from(number), property, filler)
        };
        let at_most = |number, property, filler| {
            ClassExpression::object_max_cardinality(Cardinality::from(number), property, filler)
        };
        Ok(match (exact, least, most) {
            (Some(0), ..) | (None, _, Some(0)) => {
                let none = ClassExpression::object_complement_of(filler);
                ClassExpression::object_all_values_from(property, none)
            }
            (Some(exact), ..) => ClassExpression::object_exact_cardinality(
                Cardinality::from(exact),
                property,
                Some(filler),
            ),
            (None, Some(least), Some(most)) => both(
                at_least(least, property.clone(), Some(filler.clone())),
                at_most(most, property, Some(filler)),
            ),
            (None, Some(least), None) => at_least(least, property, Some(filler)),
            (None, None, Some(most)) => at_most(most, property, Some(filler)),
            (None, None, None) if holds(qualifiers, ONLY) => {
                let only =
                    ClassExpression::object_all_values_from(property.clone(), filler.clone());
                if holds(qualifiers, SOME) {
                    let some = ClassExpression::object_some_values_from(property, filler);
                    both(some, only)
                } else {
                    only
                }
            }
            (None, None, None) if self.level(relation) == RelationLevel::Class => {
                ClassExpression::object_has_value(property, Individual::named(self.iri(class)?))
            }
            (None, None, None) => ClassExpression::object_some_values_from(property, filler),
        })
    }

    /// The class of a frame, or the part of it that the `gci_` qualifiers
    /// leave: section 5.2.2.
    pub(super) fn subject(
        &mut self,
        class: ClassExpression,
        qualifiers: &[Qualifier<'_>],
    ) -> Result<ClassExpression, ReadError> {
        let relation = value_of(qualifiers, GCI_RELATION);
        let filler = value_of(qualifiers, GCI_FILLER);
        let (Some(relation), Some(filler)) = (relation, filler) else {
            return Ok(class);
        };
        Ok(both(class, self.restriction(relation, filler, &[])?))
    }

    /// What a relationship with the relation is about.
    pub(super) fn level(&self, relation: &str) -> RelationLevel {
        self.relations
            .get(relation)
            .map_or_else(RelationLevel::default, |relation| relation.level)
    }
}
