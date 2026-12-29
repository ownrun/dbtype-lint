//! Read the rules of Rust types: enums, `nutype` newtypes, and newtypes that check their text in
//! `FromStr`, `TryFrom` or a constructor.

mod accepted;
mod attributes;
mod enums;
mod fields;
mod model;
mod reader;
mod source;
mod syntax;

pub use model::{Column, Definition, Field, Held, Holds, Reading, RustType};
pub use source::Crate;
