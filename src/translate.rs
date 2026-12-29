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

pub(crate) use {
    common::FLAGS,
    frame::Frame,
    header::Header,
    restriction::{GCI_FILLER, GCI_RELATION, is_logical, value_of},
    translator::Translator,
};
