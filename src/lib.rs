#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]

mod context;
mod document;
mod error;
mod event;
#[cfg(feature = "format")]
mod format;
mod ids;
mod item;
mod limits;
mod owl_axioms;
mod reader;
mod relations;
mod summary;
mod text;
mod translate;
mod value;
mod vocabulary;

pub use context::{ImportedRelation, RelationContext, RelationLookupError};
pub use document::OboReader;
pub use error::{FailedLookup, MeaningError, ReadError, SyntaxError};
pub use event::{OboEvent, Untranslated};
#[cfg(feature = "format")]
pub use format::{OboFormat, OboFormatError};
pub use item::{Clause, FrameKind, FrameStart, Item, Tag};
pub use limits::{Held, Limits};
pub use rdf_structural_model::DocumentPosition;
pub use reader::ClauseReader;
pub use relations::{Relation, RelationLevel, RelationRole, Relations};
pub use summary::OboSummary;
pub use value::{Qualifier, Qualifiers, Value, Xref, Xrefs};
