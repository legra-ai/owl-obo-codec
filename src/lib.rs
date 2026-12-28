#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]

mod document;
mod error;
mod event;
mod ids;
mod item;
mod limits;
mod owl_axioms;
mod reader;
mod relations;
mod text;
mod translate;
mod value;
mod vocabulary;

pub use document::OboReader;
pub use error::{MeaningError, ReadError, SyntaxError};
pub use event::{OboEvent, Untranslated};
pub use item::{Clause, FrameKind, FrameStart, Item, Tag};
pub use limits::{Held, Limits};
pub use rdf_structural_model::DocumentPosition;
pub use reader::ClauseReader;
pub use relations::{Relation, RelationLevel, RelationRole, Relations};
pub use value::{Qualifier, Qualifiers, Value, Xref, Xrefs};
