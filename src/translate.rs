//! Clauses to axioms, one clause at a time.

mod common;
mod frame;
mod header;
mod instance;
mod question;
mod restriction;
mod term;
mod translator;
mod typedef;

pub(crate) use {frame::Frame, header::Header, translator::Translator};
