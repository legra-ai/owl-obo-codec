use {
    crate::{
        error::MeaningError,
        vocabulary::{OBO, Term},
    },
    iri_rfc3987::Iri,
    std::collections::HashMap,
};

/// How the IDs of a document become IRIs: section 5.9 of the specification,
/// in the form that the OWL API gives it.
#[derive(Debug, Default)]
pub(crate) struct Ids {
    /// The prefixes of the `idspace` clauses.
    // bounded: `Limits::header_bytes`.
    spaces: HashMap<String, String>,
    /// What stands before an ID without a prefix.
    own: Option<String>,
}

impl Ids {
    pub(crate) fn add_space(&mut self, prefix: String, namespace: String) {
        self.spaces.insert(prefix, namespace);
    }

    /// Set the ontology. Gives its IRI.
    pub(crate) fn set_ontology(&mut self, name: &str) -> Result<Iri<String>, MeaningError> {
        let whole = name.contains(':');
        self.own = Some(if whole {
            format!("{name}#")
        } else {
            format!("{OBO}{name}#")
        });
        Self::parse(
            name,
            if whole {
                name.to_owned()
            } else {
                format!("{OBO}{name}.owl")
            },
        )
    }

    /// The IRI of an ID that is no shorthand.
    pub(crate) fn resolve(&self, id: &str) -> Result<Iri<String>, MeaningError> {
        let Some((prefix, local)) = id.split_once(':') else {
            let own = self
                .own
                .as_ref()
                .ok_or_else(|| MeaningError::NoOntology { id: id.to_owned() })?;
            return Self::parse(id, format!("{own}{}", Self::encoded(id)));
        };
        if matches!(prefix, "http" | "https" | "ftp" | "urn") {
            return Self::parse(id, id.to_owned());
        }
        if let Some(namespace) = Term::standard_namespace(prefix) {
            return Self::parse(id, format!("{namespace}{local}"));
        }
        let local_part = Self::encoded(local);
        let iri = match self.spaces.get(prefix) {
            Some(namespace) => format!("{namespace}{local_part}"),
            // Otherwise the last underscore would not be the one in between.
            None if local.contains('_') => format!("{OBO}{prefix}_#{local_part}"),
            None => format!("{OBO}{prefix}_{local_part}"),
        };
        Self::parse(id, iri)
    }

    pub(crate) fn parse(id: &str, iri: String) -> Result<Iri<String>, MeaningError> {
        Iri::parse_owned(iri).map_err(|(_, iri)| MeaningError::Iri {
            id: id.to_owned(),
            iri,
        })
    }

    /// As in a form: letters, digits and `.-*_` stay.
    fn encoded(local: &str) -> String {
        let mut encoded = String::with_capacity(local.len());
        for byte in local.bytes() {
            match byte {
                b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'.' | b'-' | b'*' | b'_' => {
                    encoded.push(char::from(byte));
                }
                b' ' => encoded.push('+'),
                other => {
                    encoded.push('%');
                    for half in [other >> 4, other & 15] {
                        encoded.push(char::from(b"0123456789ABCDEF"[usize::from(half)]));
                    }
                }
            }
        }
        encoded
    }
}
