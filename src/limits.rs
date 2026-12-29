use std::num::NonZeroUsize;

/// What a reader may hold at most. More is a typed error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// The bytes of one clause.
    pub clause_bytes: NonZeroUsize,
    /// The bytes of the header, which is held as a whole: its clauses can
    /// stand in any order.
    pub header_bytes: NonZeroUsize,
    /// The bytes of all `intersection_of` and `union_of` clauses of a frame.
    pub operand_bytes: NonZeroUsize,
    /// The bytes of what is remembered until the end of the document: the
    /// properties that were declared, the answers of a
    /// [`RelationContext`](crate::RelationContext), and for each term with an
    /// `intersection_of` or `union_of` a hash of its ID.
    pub remembered_bytes: NonZeroUsize,
}

impl Limits {
    /// One size for each part.
    #[must_use]
    pub const fn uniform(bytes: NonZeroUsize) -> Self {
        Self {
            clause_bytes: bytes,
            header_bytes: bytes,
            operand_bytes: bytes,
            remembered_bytes: bytes,
        }
    }
}

/// The part of a reader that a limit is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Held {
    /// [`Limits::header_bytes`].
    Header,
    /// [`Limits::operand_bytes`].
    Operands,
    /// [`Limits::remembered_bytes`].
    Remembered,
    /// The limit given to
    /// [`OboReader::declared_relations`](crate::OboReader::declared_relations).
    Relations,
    /// The limit given to [`OboReader::summary`](crate::OboReader::summary).
    Summary,
}

impl std::fmt::Display for Held {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str(match self {
            Self::Header => "the header (Limits::header_bytes) takes",
            Self::Operands => "the operands of a frame (Limits::operand_bytes) take",
            Self::Remembered => {
                "what is remembered of the document, with the answers about \
                 imported relations (Limits::remembered_bytes), takes"
            }
            Self::Relations => "the declared relations take",
            Self::Summary => "the summary of the document takes",
        })
    }
}

/// Counts bytes against a limit.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Budget {
    held: Held,
    limit: NonZeroUsize,
    used: usize,
}

impl Budget {
    /// What an entry of a map or list costs besides its text.
    pub(crate) const ENTRY: usize = 128;

    pub(crate) const fn new(held: Held, limit: NonZeroUsize) -> Self {
        Self {
            held,
            limit,
            used: 0,
        }
    }

    pub(crate) fn charge(&mut self, bytes: usize) -> Result<(), Exceeded> {
        self.used = self.used.saturating_add(bytes);
        if self.used > self.limit.get() {
            return Err(Exceeded {
                held: self.held,
                limit: self.limit.get(),
            });
        }
        Ok(())
    }
}

/// A limit that is passed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Exceeded {
    pub(crate) held: Held,
    pub(crate) limit: usize,
}
