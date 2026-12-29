//! Clauses that every frame can have: section 5.6 of the specification.

use {
    super::{restriction::Logic, translator::Translator},
    crate::{
        error::ReadError,
        event::Untranslated,
        ids::Ids,
        relations::RelationRole,
        value::{Value, Xref},
        vocabulary::{Term, XSD},
    },
    iri_rfc3987::Iri,
    owl_structural_model::{
        Annotation, AnnotationSubject, AnnotationValue, Axiom, AxiomAnnotations, Entity, EntityKind,
    },
};

/// Tags whose value is `true` or `false`.
pub(crate) const FLAGS: [&str; 14] = [
    "is_anonymous",
    "is_obsolete",
    "builtin",
    "is_metadata_tag",
    "is_class_level",
    "is_cyclic",
    "is_anti_symmetric",
    "is_transitive",
    "is_reflexive",
    "is_symmetric",
    "is_asymmetric",
    "is_functional",
    "is_inverse_functional",
    "is_inferred",
];

/// The parts of a clause that make an annotation.
pub(super) struct Stated {
    pub(super) property: Iri<String>,
    pub(super) value: AnnotationValue,
    pub(super) annotations: Vec<Annotation>,
}

impl Translator {
    pub(super) fn annotate(
        &mut self,
        subject: Iri<String>,
        tag: &str,
        value: AnnotationValue,
        annotations: Vec<Annotation>,
    ) -> Result<(), ReadError> {
        let property = self.tag_property(tag)?;
        self.state(
            subject,
            Stated {
                property,
                value,
                annotations,
            },
        );
        Ok(())
    }

    pub(super) fn state(&mut self, subject: Iri<String>, stated: Stated) {
        let axiom = Axiom::annotation_assertion(
            stated.property,
            AnnotationSubject::Iri(subject),
            stated.value,
        );
        self.axiom(axiom.with_annotations(AxiomAnnotations::new(stated.annotations)));
    }

    /// A clause that is an annotation, of any frame.
    pub(super) fn common_clause(
        &mut self,
        subject: Iri<String>,
        tag: &str,
        value: Value<'_>,
    ) -> Result<(), ReadError> {
        let stated = self.stated(tag, value)?;
        self.state(subject, stated);
        Ok(())
    }

    pub(super) fn stated(&mut self, tag: &str, mut value: Value<'_>) -> Result<Stated, ReadError> {
        if tag == "property_value" {
            return self.property_value(value);
        }
        if tag == "synonym" {
            return self.synonym(tag, value);
        }
        let mut annotations = Vec::new();
        let content = match tag {
            "def" | "expand_expression_to" | "expand_assertion_to" => {
                let text = value.quoted()?;
                if value.is_list() {
                    annotations = self.sources(tag, &value.xrefs()?)?;
                }
                Self::text(&text)
            }
            Term::XREF => {
                let xref = value.xref()?;
                if let Some(description) = &xref.description {
                    annotations.push(self.annotation(Term::LABEL, description)?);
                }
                Self::text(&xref.id)
            }
            "subset" | "replaced_by" | "consider" => {
                AnnotationValue::Iri(self.iri(&value.identifier()?)?)
            }
            "alt_id" | "disjoint_over" => Self::text(&value.identifier()?),
            tag if FLAGS.contains(&tag) => {
                let truth = value.boolean()?;
                self.located(Self::truth(truth))?
            }
            _ => Self::text(&value.unquoted()),
        };
        let property = self.tag_property(tag)?;
        let qualifiers = self.rest(value)?;
        annotations.extend(self.annotations(tag, &qualifiers, Logic::None)?);
        Ok(Stated {
            property,
            value: content,
            annotations,
        })
    }

    /// The references behind a text, as annotations.
    fn sources(&mut self, tag: &str, xrefs: &[Xref<'_>]) -> Result<Vec<Annotation>, ReadError> {
        let mut annotations = Vec::with_capacity(xrefs.len());
        for xref in xrefs {
            annotations.push(self.annotation(Term::XREF, &xref.id)?);
            if xref.description.is_some() || !xref.qualifiers.is_empty() {
                self.untranslated(Untranslated::ReferenceDetail {
                    tag: tag.to_owned(),
                    reference: xref.id.clone().into_owned(),
                });
            }
        }
        Ok(annotations)
    }

    /// A text, a scope, perhaps a type, references.
    fn synonym(&mut self, tag: &str, mut value: Value<'_>) -> Result<Stated, ReadError> {
        let text = value.quoted()?;
        let mut scope = None;
        let mut annotations = Vec::new();
        while !value.is_finished() && !value.is_list() {
            let word = value.identifier()?;
            if scope.is_some() {
                let kind = AnnotationValue::Iri(self.iri(&word)?);
                let property = self.tag_property(Term::SYNONYM_TYPE)?;
                annotations.push(Annotation::new(property, kind));
            } else {
                scope = Some(word);
            }
        }
        // Older files leave the scope out.
        let property = self.scope_property(scope.as_deref().unwrap_or("RELATED"))?;
        if value.is_list() {
            annotations.extend(self.sources(tag, &value.xrefs()?)?);
        }
        let qualifiers = self.rest(value)?;
        annotations.extend(self.annotations(tag, &qualifiers, Logic::None)?);
        Ok(Stated {
            property,
            value: Self::text(&text),
            annotations,
        })
    }

    pub(super) fn scope_property(&mut self, scope: &str) -> Result<Iri<String>, ReadError> {
        match scope {
            "EXACT" | "BROAD" | "NARROW" | "RELATED" => self.tag_property(scope),
            other => self.annotation_property(other),
        }
    }

    /// A property with an ID, or with a value and its datatype.
    pub(super) fn property_value(&mut self, mut value: Value<'_>) -> Result<Stated, ReadError> {
        let property = self.relation_iri(&value.identifier()?)?;
        if !Term::is_built_in(property.as_str()) {
            self.declare(EntityKind::AnnotationProperty, &property)?;
        }
        let quoted = value.is_quoted();
        let content = if quoted {
            value.quoted()?
        } else {
            value.identifier()?
        };
        let content = if value.is_finished() {
            if quoted {
                Self::text(&content)
            } else {
                AnnotationValue::Iri(self.iri(&content)?)
            }
        } else {
            let datatype = value.identifier()?;
            let literal = Self::typed(&content, &datatype, || {
                match datatype.strip_prefix("xsd:") {
                    Some(name) => format!("{XSD}{name}"),
                    None => datatype.clone().into_owned(),
                }
            });
            self.located(literal)?
        };
        let qualifiers = self.rest(value)?;
        Ok(Stated {
            property,
            value: content,
            annotations: self.annotations("property_value", &qualifiers, Logic::None)?,
        })
    }

    /// A `relationship` with an annotation property.
    pub(super) fn related_annotation(
        &mut self,
        subject: Iri<String>,
        relation: &str,
        target: &str,
        value: Value<'_>,
    ) -> Result<(), ReadError> {
        let property = self.relation_iri(relation)?;
        self.declare(EntityKind::AnnotationProperty, &property)?;
        let target = AnnotationValue::Iri(self.iri(target)?);
        let axiom = Axiom::annotation_assertion(property, AnnotationSubject::Iri(subject), target);
        self.finish("relationship", value, axiom)
    }

    pub(super) fn is_annotation(&self, relation: &str) -> Result<bool, ReadError> {
        Ok(self.role(relation)? == RelationRole::AnnotationProperty)
    }

    /// An `alt_id`: the other ID is an entity of its own, which this one
    /// replaces.
    pub(super) fn replaced(
        &mut self,
        subject: &Iri<String>,
        entity: impl FnOnce(Iri<String>) -> Entity,
        value: &mut Value<'_>,
    ) -> Result<(), ReadError> {
        let old = self.iri(&value.identifier()?)?;
        self.axiom(Axiom::declaration(entity(old.clone())));
        // Like the OWL API, this gives the properties no label.
        let known = |tag| Ids::parse(tag, Self::known(tag));
        let facts = [
            (Term::DEPRECATED, Self::truth(true)),
            (Term::REPLACED_BY, Ok(AnnotationValue::Iri(subject.clone()))),
            (
                Term::OBSOLESCENCE_REASON,
                known(Term::TERMS_MERGED).map(AnnotationValue::Iri),
            ),
        ];
        for (tag, value) in facts {
            let property = self.located(known(tag))?;
            if tag != Term::DEPRECATED {
                self.declare(EntityKind::AnnotationProperty, &property)?;
            }
            let stated = Stated {
                property,
                value: self.located(value)?,
                annotations: Vec::new(),
            };
            self.state(old.clone(), stated);
        }
        Ok(())
    }
}
