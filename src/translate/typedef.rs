//! Clauses of a `[Typedef]`: section 5.4 of the specification.

use {
    super::{restriction::Logic, translator::Translator},
    crate::{
        error::ReadError,
        event::Untranslated,
        value::Value,
        vocabulary::{OBO, Term},
    },
    iri_rfc3987::Iri,
    owl_structural_model::{
        Annotation, Axiom, AxiomAnnotations, Entity, ObjectPropertyChain, ObjectPropertyExpression,
        OperandSet, SubObjectPropertyExpression, UnorderedPair,
    },
};

type Property = ObjectPropertyExpression;

fn two(first: Property, second: Property) -> OperandSet<Property, 2> {
    OperandSet::try_new(vec![first, second]).expect("two operands are enough")
}

fn chain(first: Property, second: Property, whole: Property) -> Axiom {
    let chain = ObjectPropertyChain::try_new(vec![first, second]).expect("two links are enough");
    Axiom::sub_object_property_of(SubObjectPropertyExpression::Chain(chain), whole)
}

/// The axiom of a tag with one other relation.
fn between(tag: &str) -> Option<fn(Property, Property) -> Axiom> {
    Some(match tag {
        "is_a" => |narrow, wide| {
            Axiom::sub_object_property_of(SubObjectPropertyExpression::Property(narrow), wide)
        },
        "disjoint_from" => |first, second| Axiom::DisjointObjectProperties {
            properties: two(first, second),
            annotations: AxiomAnnotations::empty(),
        },
        "equivalent_to" => |first, second| Axiom::EquivalentObjectProperties {
            properties: two(first, second),
            annotations: AxiomAnnotations::empty(),
        },
        "inverse_of" => |first, second| Axiom::InverseObjectProperties {
            properties: UnorderedPair::new(first, second),
            annotations: AxiomAnnotations::empty(),
        },
        "transitive_over" => |whole, part| chain(whole.clone(), part, whole),
        _ => return None,
    })
}

/// The axiom of a tag that is `true`.
fn characteristic(tag: &str) -> Option<fn(Property) -> Axiom> {
    Some(match tag {
        "is_transitive" => Axiom::transitive_object_property,
        "is_reflexive" => Axiom::reflexive_object_property,
        "is_symmetric" => Axiom::symmetric_object_property,
        "is_asymmetric" => Axiom::asymmetric_object_property,
        "is_functional" => Axiom::functional_object_property,
        "is_inverse_functional" => Axiom::inverse_functional_object_property,
        _ => return None,
    })
}

impl Translator {
    /// A clause of an object property.
    pub(super) fn typedef_clause(
        &mut self,
        id: &str,
        subject: Iri<String>,
        property: Property,
        tag: &str,
        mut value: Value<'_>,
    ) -> Result<(), ReadError> {
        if let Some(axiom) = between(tag) {
            let other = self.object_property(&value.identifier()?)?;
            return self.finish(tag, value, axiom(property, other));
        }
        if let Some(axiom) = characteristic(tag) {
            // What is false is no axiom, but still said.
            return if value.clone().boolean()? {
                value.boolean()?;
                self.finish(tag, value, axiom(property))
            } else {
                self.common_clause(subject, tag, value)
            };
        }
        match tag {
            "domain" | "range" => {
                let class = self.class(&value.identifier()?)?;
                let axiom = if tag == "domain" {
                    Axiom::ObjectPropertyDomain {
                        property,
                        domain: class,
                        annotations: AxiomAnnotations::empty(),
                    }
                } else {
                    Axiom::ObjectPropertyRange {
                        property,
                        range: class,
                        annotations: AxiomAnnotations::empty(),
                    }
                };
                self.finish(tag, value, axiom)
            }
            "holds_over_chain" | "equivalent_to_chain" => self.chain(property, tag, value),
            "alt_id" => {
                // Unlike a class, the relation itself does not name the other.
                self.replaced(&subject, Entity::object_property, &mut value)?;
                self.without_axiom(id, tag);
                self.end(tag, value)
            }
            "intersection_of" | "union_of" => {
                self.without_axiom(id, tag);
                Ok(())
            }
            "relationship" => self.relation_of_relation(id, subject, value),
            _ => self.common_clause(subject, tag, value),
        }
    }

    /// A clause of an annotation property. All are annotations.
    pub(super) fn metadata_clause(
        &mut self,
        id: &str,
        subject: Iri<String>,
        tag: &str,
        value: Value<'_>,
    ) -> Result<(), ReadError> {
        match tag {
            "is_a" | "intersection_of" | "union_of" => {
                self.without_axiom(id, tag);
                Ok(())
            }
            "relationship" => self.relation_of_relation(id, subject, value),
            _ => self.common_clause(subject, tag, value),
        }
    }

    /// Two relations one after the other. The other direction of an
    /// `equivalent_to_chain` is not in OWL 2, so an annotation says it.
    fn chain(&mut self, whole: Property, tag: &str, mut value: Value<'_>) -> Result<(), ReadError> {
        let first = self.object_property(&value.identifier()?)?;
        let second = self.object_property(&value.identifier()?)?;
        let qualifiers = self.rest(value)?;
        let mut annotations = self.annotations(tag, &qualifiers, Logic::None)?;
        if tag == "equivalent_to_chain" {
            let iri = format!("{OBO}{}", Term::REVERSIBLE_CHAIN);
            let property = self.annotation_property(&iri)?;
            annotations.push(Annotation::new(property, Self::text("true")));
        }
        let axiom = chain(first, second, whole);
        self.axiom(axiom.with_annotations(AxiomAnnotations::new(annotations)));
        Ok(())
    }

    fn relation_of_relation(
        &mut self,
        id: &str,
        subject: Iri<String>,
        mut value: Value<'_>,
    ) -> Result<(), ReadError> {
        let relation = value.identifier()?;
        let target = value.identifier()?;
        if self.is_annotation(&relation)? {
            self.related_annotation(subject, &relation, &target, value)
        } else {
            self.without_axiom(id, "relationship");
            Ok(())
        }
    }

    fn without_axiom(&mut self, id: &str, tag: &str) {
        self.untranslated(Untranslated::Relation {
            id: id.to_owned(),
            tag: tag.to_owned(),
        });
    }
}
