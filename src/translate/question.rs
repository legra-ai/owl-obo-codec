//! Which relations a clause needs that are not known yet.

use {
    super::{
        Frame, Header,
        frame::{Operator, Subject},
        restriction::{GCI_FILLER, GCI_RELATION, value_of},
        translator::{Imports, Translator},
    },
    crate::{
        context::{ImportedRelation, Question},
        error::ReadError,
        item::Clause,
        limits::Budget,
        value::Value,
    },
    owl_structural_model::EntityKind,
    rdf_structural_model::DocumentPosition,
};

/// What a clause needs of a relation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Need {
    /// Its IRI. That of an ID with a prefix is known.
    Iri,
    /// Also what it is, or what a relationship with it is about.
    Meaning,
}

/// The relations to ask for, each once.
struct Questions<'t> {
    translator: &'t Translator,
    at: DocumentPosition,
    // bounded: see `Asking`.
    open: Vec<Question>,
}

impl Questions<'_> {
    fn need(&mut self, id: &str, need: Need) {
        let known = self.translator.relations.get(id).is_some()
            || self.translator.imported.contains_key(id)
            || (need == Need::Iri && id.contains(':'));
        if !known && self.open.iter().all(|question| question.id != id) {
            self.open.push(Question {
                at: self.at,
                id: id.to_owned(),
            });
        }
    }

    /// The next `count` identifiers of the value. A wrong value is the error
    /// of the translation.
    fn identifiers(&mut self, value: &mut Value<'_>, count: usize, need: Need) {
        for _ in 0..count {
            let Ok(id) = value.identifier() else { return };
            self.need(&id, need);
        }
    }

    fn property_value(&mut self, mut value: Value<'_>) {
        self.identifiers(&mut value, 1, Need::Iri);
    }

    fn term(&mut self, tag: &str, mut value: Value<'_>) {
        if Operator::of(tag).is_some() {
            if let Some(view) = &self.translator.view {
                self.need(view, Need::Iri);
            }
            let mut rest = value.clone();
            let two = rest.identifier().is_ok() && !rest.is_finished();
            self.identifiers(&mut value, usize::from(two), Need::Meaning);
            return;
        }
        match tag {
            "relationship" => self.identifiers(&mut value, 1, Need::Meaning),
            "is_a" | "disjoint_from" | "equivalent_to" => {}
            _ => return,
        }
        let Ok(_) = value.identifier() else { return };
        if value.is_finished()
            && let Ok(qualifiers) = value.qualifiers()
            && value_of(&qualifiers, GCI_FILLER).is_some()
            && let Some(relation) = value_of(&qualifiers, GCI_RELATION)
        {
            self.need(relation, Need::Meaning);
        }
    }

    fn relation(&mut self, tag: &str, mut value: Value<'_>) {
        match tag {
            "relationship" => self.identifiers(&mut value, 1, Need::Meaning),
            "is_a" | "disjoint_from" | "equivalent_to" | "inverse_of" | "transitive_over" => {
                self.identifiers(&mut value, 1, Need::Iri);
            }
            "holds_over_chain" | "equivalent_to_chain" => {
                self.identifiers(&mut value, 2, Need::Iri);
            }
            _ => {}
        }
    }
}

impl Translator {
    /// The relations that only an import can say something of, and that the
    /// header needs.
    pub(crate) fn header_questions(&mut self, header: &Header) -> Vec<Question> {
        if !header.has_import() {
            return Vec::new();
        }
        let mut questions = self.first_questions(DocumentPosition::START);
        for (at, value) in header.property_values() {
            questions.at = at;
            questions.property_value(value);
        }
        questions.open
    }

    /// The same for a clause of a frame.
    pub(crate) fn questions(&mut self, frame: &Frame, clause: &Clause<'_>) -> Vec<Question> {
        if self.imports == Imports::None {
            return Vec::new();
        }
        let mut questions = self.first_questions(clause.position());
        let tag = clause.tag().as_str();
        let value = clause.value.clone();
        match &frame.subject {
            Subject::Known { .. } if tag == "property_value" => questions.property_value(value),
            Subject::Known { kind, .. } => match kind {
                EntityKind::Class => questions.term(tag, value),
                EntityKind::ObjectProperty => questions.relation(tag, value),
                _ if tag == "relationship" => questions.relation(tag, value),
                _ => {}
            },
            Subject::Unknown | Subject::Skipped => {}
        }
        questions.open
    }

    /// The first time also the properties that have no frame here: their names
    /// can be tags and qualifiers, wherever they stand.
    fn first_questions(&mut self, at: DocumentPosition) -> Questions<'_> {
        let first = !std::mem::replace(&mut self.asked_for_properties, true);
        let mut questions = Questions {
            translator: self,
            at,
            open: Vec::new(),
        };
        if first {
            for name in questions.translator.relations.undeclared_properties() {
                questions.need(name, Need::Iri);
            }
        }
        questions
    }

    /// Remember what the context said.
    pub(crate) fn learn(
        &mut self,
        question: Question,
        answer: Option<ImportedRelation>,
    ) -> Result<(), ReadError> {
        self.at = question.at;
        let iri = answer
            .as_ref()
            .map_or(0, |relation| relation.iri().as_str().len());
        self.remember(question.id.len() + iri + Budget::ENTRY)?;
        self.imported.insert(question.id, answer);
        Ok(())
    }
}
