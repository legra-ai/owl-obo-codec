use {crate::value::Value, rdf_structural_model::DocumentPosition};

/// One line of a document that says something.
///
/// The clauses before the first frame are the header.
#[derive(Debug)]
pub enum Item<'a> {
    /// The start of a frame, such as `[Term]`.
    Frame(FrameStart<'a>),
    /// A tag with its value.
    Clause(Clause<'a>),
}

/// The line that a frame starts with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameStart<'a> {
    /// What the frame describes.
    pub kind: FrameKind<'a>,
    /// Where its bracket is.
    pub position: DocumentPosition,
}

/// What a frame describes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameKind<'a> {
    /// A class.
    Term,
    /// A relation.
    Typedef,
    /// An individual.
    Instance,
    /// A frame that OBO 1.4 does not have.
    Other(&'a str),
}

impl<'a> FrameKind<'a> {
    pub(crate) fn of(name: &'a str) -> Self {
        match name {
            "Term" => Self::Term,
            "Typedef" => Self::Typedef,
            "Instance" => Self::Instance,
            other => Self::Other(other),
        }
    }
}

/// The tag of a clause, such as `is_a`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Tag<'a>(&'a str);

impl<'a> Tag<'a> {
    pub(crate) fn new(text: &'a str) -> Self {
        Self(text)
    }

    /// The tag as it is written.
    #[must_use]
    pub fn as_str(self) -> &'a str {
        self.0
    }
}

/// A tag and its value, which is read by the kind of the tag.
#[derive(Debug, Clone)]
pub struct Clause<'a> {
    pub(crate) tag: Tag<'a>,
    pub(crate) position: DocumentPosition,
    pub(crate) value: Value<'a>,
}

impl<'a> Clause<'a> {
    /// The tag.
    #[must_use]
    pub fn tag(&self) -> Tag<'a> {
        self.tag
    }

    /// Where the tag starts.
    #[must_use]
    pub fn position(&self) -> DocumentPosition {
        self.position
    }

    /// The value, from its first character.
    #[must_use]
    pub fn into_value(self) -> Value<'a> {
        self.value
    }
}
