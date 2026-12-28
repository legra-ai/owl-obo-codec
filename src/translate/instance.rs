//! Clauses of an `[Instance]`: section 5.5 of the specification.

use {
    super::translator::Translator,
    crate::{error::ReadError, value::Value},
    iri_rfc3987::Iri,
    owl_structural_model::{Axiom, Individual},
};

impl Translator {
    pub(super) fn instance_clause(
        &mut self,
        subject: Iri<String>,
        tag: &str,
        mut value: Value<'_>,
    ) -> Result<(), ReadError> {
        match tag {
            "instance_of" => {
                let class = self.class(&value.identifier()?)?;
                let axiom = Axiom::class_assertion(class, Individual::named(subject));
                self.finish(tag, value, axiom)
            }
            "relationship" => {
                let relation = value.identifier()?;
                let target = value.identifier()?;
                if self.is_annotation(&relation)? {
                    return self.related_annotation(subject, &relation, &target, value);
                }
                let property = self.object_property(&relation)?;
                let target = Individual::named(self.iri(&target)?);
                let source = Individual::named(subject);
                let axiom = Axiom::object_property_assertion(property, source, target);
                self.finish(tag, value, axiom)
            }
            _ => self.common_clause(subject, tag, value),
        }
    }
}
