//! Clauses of a `[Term]`: section 5.2 of the specification.

use {
    super::{restriction::Logic, translator::Translator},
    crate::{error::ReadError, value::Value},
    iri_rfc3987::Iri,
    owl_structural_model::{Axiom, AxiomAnnotations, ClassExpression, Entity},
};

impl Translator {
    pub(super) fn term_clause(
        &mut self,
        subject: Iri<String>,
        tag: &str,
        mut value: Value<'_>,
    ) -> Result<(), ReadError> {
        let pair: fn(ClassExpression, ClassExpression) -> Axiom = match tag {
            "is_a" | "relationship" => Axiom::sub_class_of,
            "disjoint_from" => |first, second| {
                Axiom::disjoint_classes(vec![first, second]).expect("two operands are enough")
            },
            "equivalent_to" => |first, second| {
                Axiom::equivalent_classes(vec![first, second]).expect("two operands are enough")
            },
            "alt_id" => {
                self.replaced(&subject, Entity::class, &mut value.clone())?;
                return self.common_clause(subject, tag, value);
            }
            _ => return self.common_clause(subject, tag, value),
        };
        let other = value.identifier()?;
        let target = if tag == "relationship" {
            let target = value.identifier()?;
            if self.is_annotation(&other)? {
                return self.related_annotation(subject, &other, &target, value);
            }
            Some(target)
        } else {
            None
        };
        let qualifiers = self.rest(value)?;
        let logic = match target {
            Some(_) => Logic::SubjectAndRestriction(self.level(&other)?),
            None => Logic::Subject,
        };
        let class = match target {
            Some(target) => self.restriction(&other, &target, &qualifiers)?,
            None => self.class(&other)?,
        };
        let subject = self.subject(ClassExpression::named(subject), &qualifiers)?;
        let annotations = self.annotations(tag, &qualifiers, logic)?;
        self.axiom(pair(subject, class).with_annotations(AxiomAnnotations::new(annotations)));
        Ok(())
    }
}
