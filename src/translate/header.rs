//! The header: sections 5.0 and 4.4 of the specification.

use {
    super::translator::{Imports, Translator},
    crate::{
        Limits,
        error::ReadError,
        event::{OboEvent, Untranslated},
        ids::Ids,
        item::Clause,
        limits::{Budget, Exceeded, Held},
        value::Value,
        vocabulary::{OBO, Term},
    },
    iri_rfc3987::Iri,
    owl_structural_model::{Annotation, AnnotationValue, Axiom, AxiomAnnotations, OntologyId},
    rdf_structural_model::DocumentPosition,
    std::{
        borrow::Cow,
        collections::{HashMap, hash_map::Entry},
    },
};

/// The clauses before the first frame. Their order has no meaning, so all of
/// them are read before the first is translated.
#[derive(Debug)]
pub(crate) struct Header {
    // bounded: `Limits::header_bytes`.
    clauses: Vec<HeldClause>,
    budget: Budget,
}

/// A clause that outlives its line.
#[derive(Debug)]
struct HeldClause {
    tag: String,
    at: DocumentPosition,
    text: String,
    value_at: DocumentPosition,
}

impl Header {
    pub(crate) fn new(limits: &Limits) -> Self {
        Self {
            clauses: Vec::new(),
            budget: Budget::new(Held::Header, limits.header_bytes),
        }
    }

    pub(crate) fn add(&mut self, clause: Clause<'_>) -> Result<(), Exceeded> {
        let tag = clause.tag().as_str().to_owned();
        let at = clause.position();
        let value = clause.into_value();
        let text = value.remaining().to_owned();
        self.budget.charge(tag.len() + text.len() + Budget::ENTRY)?;
        self.clauses.push(HeldClause {
            tag,
            at,
            text,
            value_at: value.position(),
        });
        Ok(())
    }

    /// The `owl-axioms` clauses, without their escapes.
    pub(crate) fn owl_axioms(&self) -> Vec<(DocumentPosition, String)> {
        self.clauses
            .iter()
            .filter(|clause| clause.tag == "owl-axioms")
            .map(|clause| (clause.at, clause.value().whole().into_owned()))
            .collect()
    }

    pub(crate) fn has_import(&self) -> bool {
        self.first("import").is_some()
    }

    pub(super) fn property_values(&self) -> impl Iterator<Item = (DocumentPosition, Value<'_>)> {
        self.clauses
            .iter()
            .filter(|clause| clause.tag == "property_value")
            .map(|clause| (clause.at, clause.value()))
    }

    /// The tag, the place and the value of each clause.
    pub(crate) fn clauses(&self) -> impl Iterator<Item = (&str, DocumentPosition, Value<'_>)> {
        self.clauses
            .iter()
            .map(|clause| (clause.tag.as_str(), clause.at, clause.value()))
    }

    /// The clause that counts, for each thing that only one clause can say.
    fn counting(&self) -> Result<Counting<'_>, ReadError> {
        let mut counting = HashMap::new();
        for clause in &self.clauses {
            let Some((turn, subject)) = clause.subject()? else {
                continue;
            };
            match (turn, counting.entry(subject)) {
                (_, Entry::Vacant(place)) => {
                    place.insert(clause.text.as_str());
                }
                (Turn::Last, Entry::Occupied(mut place)) => {
                    place.insert(&clause.text);
                }
                (Turn::First, Entry::Occupied(_)) => {}
            }
        }
        Ok(Counting(counting))
    }

    fn first(&self, tag: &str) -> Option<&HeldClause> {
        self.clauses.iter().find(|clause| clause.tag == tag)
    }
}

/// Which of several clauses about the same thing counts.
#[derive(Debug, Clone, Copy)]
enum Turn {
    First,
    Last,
}

/// What a clause is about: its tag, and for an `idspace` also the prefix.
type Subject<'a> = (&'a str, Cow<'a, str>);

/// The value of the clause that counts for each subject.
// bounded: one entry for each clause of the header.
struct Counting<'a>(HashMap<Subject<'a>, &'a str>);

impl Counting<'_> {
    /// Whether another clause about the same thing counts, and says something
    /// else.
    fn overrules(&self, clause: &HeldClause) -> Result<bool, ReadError> {
        Ok(clause
            .subject()?
            .and_then(|(_, subject)| self.0.get(&subject))
            .is_some_and(|counts| *counts != clause.text))
    }
}

impl HeldClause {
    fn value(&self) -> Value<'_> {
        Value::at(&self.text, self.value_at)
    }

    /// What it is about if only one clause can say that.
    fn subject(&self) -> Result<Option<(Turn, Subject<'_>)>, ReadError> {
        let (turn, prefix) = match self.tag.as_str() {
            "ontology" | "data-version" | "default-namespace" => (Turn::First, Cow::Borrowed("")),
            "logical-definition-view-relation" => (Turn::Last, Cow::Borrowed("")),
            "idspace" => (Turn::Last, self.value().identifier()?),
            _ => return Ok(None),
        };
        Ok(Some((turn, (&self.tag, prefix))))
    }
}

impl Ids {
    /// Take what the header says of IDs. Gives the ontology.
    pub(crate) fn read(&mut self, header: &Header) -> Result<Option<Iri<String>>, ReadError> {
        for clause in &header.clauses {
            if clause.tag == "idspace" {
                let mut value = clause.value();
                let prefix = value.identifier()?.into_owned();
                let namespace = value.identifier()?.into_owned();
                self.add_space(prefix, namespace);
            }
        }
        header
            .first("ontology")
            .map(|clause| {
                self.set_ontology(&clause.value().unquoted())
                    .map_err(|error| ReadError::meaning(clause.at, error))
            })
            .transpose()
    }
}

impl Translator {
    /// Translate the header. Gives the name of the ontology.
    pub(crate) fn header(&mut self, header: &Header) -> Result<OntologyId, ReadError> {
        let ontology = self.ids.read(header)?;
        self.at = DocumentPosition::START;
        let id = Self::ontology_id(header, ontology)?;
        self.emit(OboEvent::Ontology(id.clone()));
        if header.has_import() {
            self.has_import();
        }
        self.namespace = header
            .first("default-namespace")
            .map(|clause| clause.value().unquoted().into_owned());
        let counting = header.counting()?;
        for clause in &header.clauses {
            self.at = clause.at;
            if counting.overrules(clause)? {
                self.untranslated(Untranslated::HeaderClause {
                    tag: clause.tag.clone(),
                    value: clause.text.clone(),
                });
            } else if clause.tag == "data-version" && id.version_iri().is_none() {
                let version = clause.value().unquoted().into_owned();
                self.untranslated(Untranslated::DataVersion { version });
            }
            self.header_clause(&clause.tag, clause.value())?;
        }
        Ok(id)
    }

    pub(crate) fn ontology_id(
        header: &Header,
        ontology: Option<Iri<String>>,
    ) -> Result<OntologyId, ReadError> {
        let id = ontology
            .clone()
            .map_or_else(OntologyId::anonymous, OntologyId::named);
        let Some(clause) = header.first("data-version") else {
            return Ok(id);
        };
        let version = clause.value().unquoted().into_owned();
        // An abbreviated name was made an address in this way.
        let name = ontology.as_ref().and_then(|ontology| {
            let name = ontology.as_str().strip_prefix(OBO)?;
            name.strip_suffix(".owl").map(str::to_owned)
        });
        let (Some(ontology), Some(name)) = (ontology, name) else {
            return Ok(id);
        };
        let iri = Ids::parse(&version, format!("{OBO}{name}/{version}/{name}.owl"))
            .map_err(|error| ReadError::meaning(clause.at, error))?;
        Ok(OntologyId::versioned(ontology, iri))
    }

    /// From now on, a relation that is not declared can be anything.
    pub(crate) fn has_import(&mut self) {
        self.imports = Imports::Some;
    }

    fn header_clause(&mut self, tag: &str, mut value: Value<'_>) -> Result<(), ReadError> {
        match tag {
            // `owl-axioms` is read later, and has no qualifiers.
            "owl-axioms" => Ok(()),
            "ontology" | "data-version" => {
                let _name = value.unquoted();
                self.end(tag, value)
            }
            "idspace" => {
                let _prefix = value.identifier()?;
                let _namespace = value.identifier()?;
                let written = value.remaining().trim_start().to_owned();
                if value.is_quoted() {
                    let _description = value.quoted()?;
                    self.untranslated(Untranslated::HeaderClause {
                        tag: tag.to_owned(),
                        value: written,
                    });
                }
                self.end(tag, value)
            }
            "import" => {
                let address = value.unquoted().into_owned();
                match Ids::parse(&address, address.clone()) {
                    Ok(iri) => self.emit(OboEvent::Import(iri)),
                    Err(_) => self.untranslated(Untranslated::Import { address }),
                }
                self.end(tag, value)
            }
            "subsetdef" => {
                let id = value.identifier()?.into_owned();
                let text = value.quoted()?.into_owned();
                self.property_definition(&id, tag, Term::COMMENT, &text, value)
                    .map(drop)
            }
            "synonymtypedef" => {
                let id = value.identifier()?.into_owned();
                let text = value.quoted()?.into_owned();
                let scope = if value.is_finished() {
                    None
                } else {
                    Some(value.identifier()?)
                };
                let property = self.property_definition(&id, tag, Term::LABEL, &text, value)?;
                if let Some(scope) = scope {
                    let scope = AnnotationValue::Iri(self.scope_property(&scope)?);
                    self.annotate(property, Term::SCOPE, scope, Vec::new())?;
                }
                Ok(())
            }
            "logical-definition-view-relation" => {
                let relation = value.clone().identifier()?.into_owned();
                self.view = Some(relation);
                self.ontology_annotation(tag, value)
            }
            tag => {
                if tag.starts_with("treat-xrefs-as-") {
                    self.untranslated(Untranslated::HeaderMacro {
                        tag: tag.to_owned(),
                    });
                }
                self.ontology_annotation(tag, value)
            }
        }
    }

    fn ontology_annotation(&mut self, tag: &str, value: Value<'_>) -> Result<(), ReadError> {
        let stated = self.stated(tag, value)?;
        let annotation = Annotation::new(stated.property, stated.value)
            .with_annotations(AxiomAnnotations::new(stated.annotations));
        self.emit(OboEvent::OntologyAnnotation(Box::new(annotation)));
        Ok(())
    }

    /// A subset or a type of synonym is an annotation property of its own.
    fn property_definition(
        &mut self,
        id: &str,
        tag: &str,
        text_tag: &str,
        text: &str,
        value: Value<'_>,
    ) -> Result<Iri<String>, ReadError> {
        let property = self.annotation_property(id)?;
        let kind = self.tag_property(tag)?;
        self.finish(
            tag,
            value,
            Axiom::sub_annotation_property_of(property.clone(), kind),
        )?;
        self.annotate(property.clone(), text_tag, Self::text(text), Vec::new())?;
        Ok(property)
    }
}
