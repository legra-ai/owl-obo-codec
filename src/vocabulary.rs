//! The annotation properties that OBO tags stand for, as the OWL API has them.

pub(crate) const OBO: &str = "http://purl.obolibrary.org/obo/";
pub(crate) const OBO_IN_OWL: &str = "http://www.geneontology.org/formats/oboInOwl#";
pub(crate) const XSD: &str = "http://www.w3.org/2001/XMLSchema#";
const RDFS: &str = "http://www.w3.org/2000/01/rdf-schema#";
const OWL: &str = "http://www.w3.org/2002/07/owl#";
const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";

/// A term that the mapping itself uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Term {
    /// The tag or qualifier in OBO.
    pub(crate) tag: &'static str,
    namespace: &'static str,
    name: &'static str,
    /// The label that the OWL API gives it. OWL's own properties have none.
    pub(crate) label: Option<&'static str>,
}

impl Term {
    pub(crate) const LABEL: &'static str = "name";
    pub(crate) const COMMENT: &'static str = "comment";
    pub(crate) const DEPRECATED: &'static str = "is_obsolete";
    pub(crate) const REPLACED_BY: &'static str = "replaced_by";
    pub(crate) const NAMESPACE: &'static str = "namespace";
    pub(crate) const SCOPE: &'static str = "scope";
    pub(crate) const SHORTHAND: &'static str = "shorthand";
    pub(crate) const SYNONYM_TYPE: &'static str = "has_synonym_type";
    pub(crate) const XREF: &'static str = "xref";

    /// "Has obsolescence reason", and its value "terms merged".
    pub(crate) const OBSOLESCENCE_REASON: &'static str = "IAO_0000231";
    pub(crate) const TERMS_MERGED: &'static str = "IAO_0000227";
    /// An axiom that is only half of an `equivalent_to_chain`.
    pub(crate) const REVERSIBLE_CHAIN: &'static str = "IAO_isReversiblePropertyChain";

    const ALL: [Self; 38] = [
        Self::built_in("name", RDFS, "label"),
        Self::built_in("comment", RDFS, "comment"),
        Self::built_in("remark", RDFS, "comment"),
        Self::built_in("is_obsolete", OWL, "deprecated"),
        Self::obo("def", "IAO_0000115", "definition"),
        Self::obo(
            "expand_expression_to",
            "IAO_0000424",
            "expand expression to",
        ),
        Self::obo("expand_assertion_to", "IAO_0000425", "expand assertion to"),
        Self::obo("is_anti_symmetric", "IAO_0000427", "antisymmetric property"),
        Self::obo("replaced_by", "IAO_0100001", "term replaced by"),
        Self::own("shorthand", "shorthand", "shorthand"),
        Self::own("consider", "consider", "consider"),
        Self::own("id", "id", "id"),
        Self::own("created_by", "created_by", "created by"),
        Self::own("creation_date", "creation_date", "creation date"),
        Self::own(
            "format-version",
            "hasOBOFormatVersion",
            "has_obo_format_version",
        ),
        Self::same("treat-xrefs-as-is_a"),
        Self::same("treat-xrefs-as-has-subclass"),
        Self::same("treat-xrefs-as-relationship"),
        Self::same("treat-xrefs-as-genus-differentia"),
        Self::same("treat-xrefs-as-reverse-genus-differentia"),
        Self::same("treat-xrefs-as-equivalent"),
        Self::own("namespace", "hasOBONamespace", "has_obo_namespace"),
        Self::own("xref", "hasDbXref", "database_cross_reference"),
        Self::own("alt_id", "hasAlternativeId", "has_alternative_id"),
        Self::own("subset", "inSubset", "in_subset"),
        Self::own("scope", "hasScope", "has_scope"),
        Self::own("BROAD", "hasBroadSynonym", "has_broad_synonym"),
        Self::own("NARROW", "hasNarrowSynonym", "has_narrow_synonym"),
        Self::own("EXACT", "hasExactSynonym", "has_exact_synonym"),
        Self::own("RELATED", "hasRelatedSynonym", "has_related_synonym"),
        Self::own("has_synonym_type", "hasSynonymType", "has_synonym_type"),
        Self::own("subsetdef", "SubsetProperty", "subset_property"),
        Self::own(
            "synonymtypedef",
            "SynonymTypeProperty",
            "synonym_type_property",
        ),
        Self::own("namespace-id-rule", "NamespaceIdRule", "namespace-id-rule"),
        Self::same("logical-definition-view-relation"),
        // Without a tag of their own in OBO.
        Self::unlabelled(Self::OBSOLESCENCE_REASON),
        Self::unlabelled(Self::TERMS_MERGED),
        Self::unlabelled(Self::REVERSIBLE_CHAIN),
    ];

    /// The term of a tag or qualifier.
    pub(crate) fn of(tag: &str) -> Option<&'static Self> {
        Self::ALL.iter().find(|term| term.tag == tag)
    }

    pub(crate) fn iri(&self) -> String {
        [self.namespace, self.name].concat()
    }

    /// Whether every ontology has the property without a declaration.
    pub(crate) fn is_built_in(iri: &str) -> bool {
        [RDFS, OWL].iter().any(|space| iri.starts_with(space))
    }

    /// The namespace of an ID such as `rdfs:label`.
    pub(crate) fn standard_namespace(prefix: &str) -> Option<&'static str> {
        match prefix {
            "owl" => Some(OWL),
            "rdf" => Some(RDF),
            "rdfs" => Some(RDFS),
            "xsd" => Some(XSD),
            _ => None,
        }
    }

    const fn built_in(tag: &'static str, namespace: &'static str, name: &'static str) -> Self {
        Self {
            tag,
            namespace,
            name,
            label: None,
        }
    }

    const fn unlabelled(name: &'static str) -> Self {
        Self::built_in(name, OBO, name)
    }

    const fn obo(tag: &'static str, name: &'static str, label: &'static str) -> Self {
        Self {
            tag,
            namespace: OBO,
            name,
            label: Some(label),
        }
    }

    const fn own(tag: &'static str, name: &'static str, label: &'static str) -> Self {
        Self {
            tag,
            namespace: OBO_IN_OWL,
            name,
            label: Some(label),
        }
    }

    const fn same(tag: &'static str) -> Self {
        Self::own(tag, tag, tag)
    }
}
