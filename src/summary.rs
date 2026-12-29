//! All that a program wants to know of a document before it reads it.

mod clauses;
mod entities;
mod scan;

use {
    crate::{
        context::{ImportedRelation, RelationContext, RelationLookupError},
        document::OboReader,
        error::{MeaningError, ReadError},
        ids::Ids,
        limits::Limits,
        reader::ClauseReader,
        relations::Relations,
    },
    owl_structural_model::{DeclarationFacts, DocumentSummary},
    scan::Scan,
    std::{collections::BTreeSet, future, num::NonZeroUsize},
    tokio::io::AsyncRead,
};

/// What [`OboReader::summary`] tells of a document.
///
/// For a document that others import, it is also the [`RelationContext`] that
/// knows its relations.
#[derive(Debug)]
pub struct OboSummary {
    document: DocumentSummary<DeclarationFacts>,
    relations: Relations,
    /// How the IDs of this document become IRIs.
    ids: Ids,
    // bounded: the limit of the pass.
    unexplained: BTreeSet<String>,
}

impl OboSummary {
    /// The name, the version and the imports, and the entities that the
    /// document declares.
    #[must_use]
    pub fn document(&self) -> &DocumentSummary<DeclarationFacts> {
        &self.document
    }

    /// The same as [`OboReader::declared_relations`]: a program that has this
    /// can go on with [`OboReader::new`].
    #[must_use]
    pub fn relations(&self) -> &Relations {
        &self.relations
    }

    /// The IDs of relations that the document uses and only an imported
    /// document can explain. What depends on such a relation is not among the
    /// declared entities. Always empty for a document without imports.
    pub fn unexplained_relations(&self) -> impl ExactSizeIterator<Item = &str> {
        self.unexplained.iter().map(String::as_str)
    }

    /// The first two parts.
    #[must_use]
    pub fn into_parts(self) -> (DocumentSummary<DeclarationFacts>, Relations) {
        (self.document, self.relations)
    }

    /// What a document that imports this one has to know of a relation. `None`
    /// if this document has no frame for it.
    ///
    /// # Errors
    ///
    /// The ID gives no IRI.
    pub fn imported_relation(&self, id: &str) -> Result<Option<ImportedRelation>, MeaningError> {
        let Some(relation) = self.relations.get(id) else {
            return Ok(None);
        };
        let iri = self.ids.resolve(self.relations.long_id(id))?;
        Ok(Some(
            ImportedRelation::new(iri)
                .with_role(relation.role)
                .with_level(relation.level),
        ))
    }
}

impl RelationContext for OboSummary {
    fn relation(
        &self,
        id: &str,
    ) -> impl Future<Output = Result<Option<ImportedRelation>, RelationLookupError>> + Send {
        future::ready(self.imported_relation(id).map_err(RelationLookupError::new))
    }
}

impl<R: AsyncRead + Unpin + Send> OboReader<R> {
    /// Read the whole document once for its name, version and imports, for its
    /// relations and for all entities that it declares, holding at most
    /// `held_bytes` of these.
    ///
    /// This is [`Self::declared_relations`] for a program that needs to know
    /// more of a document than its relations, such as an ontology pool. The
    /// entities are those of the `Declaration` axioms that
    /// [`Self::next_event`] gives. They grow with the document, and most are
    /// classes. If the relations are enough, ask only for them.
    ///
    /// ```
    /// use std::num::NonZeroUsize;
    ///
    /// use owl_obo_codec::{Limits, OboReader};
    ///
    /// # #[tokio::main(flavor = "current_thread")]
    /// # async fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let document = "format-version: 1.4\nontology: example\nimport: urn:other\n\n\
    ///     [Term]\nid: X:1\nname: one\n\n[Typedef]\nid: part_of\nxref: BFO:0000050\n";
    /// let size = NonZeroUsize::new(1 << 20).ok_or("zero")?;
    ///
    /// let summary =
    ///     OboReader::summary(document.as_bytes(), Limits::uniform(size), size).await?;
    /// assert_eq!(summary.document().header().imports().len(), 1);
    /// assert!(summary.relations().get("part_of").is_some());
    ///
    /// let class = iri_rfc3987::Iri::parse("http://purl.obolibrary.org/obo/X_1")?.into();
    /// assert!(!summary.document().declarations().kinds_of(&class).is_empty());
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// This pass makes no axioms of the frames, so it finds fewer errors than
    /// [`Self::next_event`], and it does not say what OWL 2 has no axiom for.
    /// If the document has imports, see
    /// [`OboSummary::unexplained_relations`].
    ///
    /// # Errors
    ///
    /// The source fails, a line or a clause is not OBO, an ID gives no IRI, or
    /// a limit is passed.
    pub async fn summary(
        source: R,
        limits: Limits,
        held_bytes: NonZeroUsize,
    ) -> Result<OboSummary, ReadError> {
        let mut clauses = ClauseReader::new(source, limits.clause_bytes);
        let mut scan = Scan::new(limits, held_bytes);
        while let Some(item) = clauses.next().await? {
            scan.item(item).await?;
        }
        scan.finish().await
    }
}
