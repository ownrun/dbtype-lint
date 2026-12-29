//! What the linter keeps of Java and Kotlin: expressions, annotations, types and classes.

use std::path::Path;
use std::sync::Arc;

use crate::Values;
use crate::code::Literal;
use crate::report::Place;
use crate::values::amount::Amounts;
use crate::values::bytes::Bytes;
use crate::values::rule::Rule;

/// An expression, as far as it matters here.
#[derive(Debug, Clone)]
pub enum Value {
    Literal(Literal),
    Flag(bool),
    /// `Tables.ORDERS`, and also `Status::class`.
    Name(Vec<String>),
    /// `"a" + B`
    Joined(Vec<Value>),
    /// `Pattern.compile("a+")` or `Regex("a+")`
    Pattern(Box<Value>),
    /// `@Column(name = "a")` in another annotation. Kotlin has no `@` there.
    Annotation(Annotation),
    /// `{ a, b }`, and `[a, b]` in Kotlin.
    List(Vec<Value>),
    Other,
}

/// Arguments with their names. One without a name has an empty one.
pub(super) type Arguments = Vec<(String, Value)>;

#[derive(Debug, Clone)]
pub struct Annotation {
    pub(super) name: String,
    pub(super) arguments: Arguments,
    /// In a constructor of Kotlin, `@Size` is for the parameter, and only `@field:Size` for the field.
    pub(super) is_for_field: bool,
}

/// The name of a type, such as `List<Order.Status>?`.
#[derive(Debug, Clone)]
pub(super) struct Ty {
    pub(super) name: Vec<String>,
    pub(super) arguments: Vec<Ty>,
    pub(super) is_nullable: bool,
    pub(super) is_array: bool,
}

/// `varchar("name", 10).nullable()`
#[derive(Debug, Clone)]
pub(super) struct Call {
    pub(super) name: String,
    pub(super) of: Option<Ty>,
    pub(super) arguments: Arguments,
    pub(super) then: Vec<String>,
}

#[derive(Debug, Clone)]
pub(super) struct Member {
    pub(super) name: String,
    pub(super) place: Place,
    pub(super) ty: Option<Ty>,
    pub(super) annotations: Vec<Annotation>,
    pub(super) call: Option<Call>,
}

#[derive(Debug)]
pub(super) struct Entry {
    pub(super) name: String,
    pub(super) annotations: Vec<Annotation>,
    pub(super) arguments: Arguments,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Shape {
    Enum,
    Class,
    /// `object Orders : Table("orders")`
    Table,
}

#[derive(Debug)]
pub(super) struct Class {
    pub(super) shape: Shape,
    /// With the outer classes, as Java itself writes it: `Order$Status`.
    pub(super) name: String,
    pub(super) package: String,
    pub(super) imports: Arc<Vec<String>>,
    pub(super) place: Place,
    pub(super) annotations: Vec<Annotation>,
    pub(super) members: Vec<Member>,
    pub(super) entries: Vec<Entry>,
    /// The parameters of a constructor in Kotlin.
    pub(super) parameters: Vec<String>,
    /// What the base class of an Exposed table gets.
    pub(super) base: Arguments,
    /// JPA reads the methods if they have the annotations.
    pub(super) has_getters: bool,
    pub(super) getters: Vec<Member>,
    pub(super) extends: Option<Ty>,
    /// The file and the place in it, if the class has one value and code that can check it.
    pub(super) checks: Option<(Arc<Path>, String, usize)>,
}

pub(super) fn by_name(class: &Class) -> String {
    format!("{} by name", class.name)
}

pub(super) fn by_number(class: &Class) -> String {
    format!("{} by number", class.name)
}

impl Class {
    pub(super) fn has(&self, wanted: &[&str]) -> bool {
        let mut all = self.annotations.iter();
        all.any(|one| wanted.contains(&one.name.as_str()))
    }

    /// The annotation that makes it a table.
    pub(super) fn table(&self) -> Option<&Annotation> {
        let names = ["Table", "TableName", "MappedEntity", "Entity"];
        let find = |name: &&str| self.annotations.iter().find(|one| one.name == **name);
        names.iter().find_map(find)
    }
}

impl Annotation {
    /// JPA reads the fields or the methods, whichever have these.
    pub(super) fn is_column(&self) -> bool {
        let names = ["Id", "Column", "Enumerated", "Basic", "Convert", "Access"];
        names.contains(&self.name.as_str())
    }

    pub(super) fn argument(&self, names: &[&str]) -> Option<&Value> {
        let is_it =
            |name: &str| names.contains(&name) || name.is_empty() && names.contains(&"value");
        let mut all = self.arguments.iter();
        all.find(|(name, _)| is_it(name)).map(|(_, value)| value)
    }
}

impl Ty {
    pub(super) fn last(&self) -> &str {
        self.name.last().map_or("", String::as_str)
    }

    /// Hibernate fails if a primitive field gets NULL. `Int` in Kotlin is one, and `Int?` is not.
    pub(super) fn takes_null(&self, is_kotlin: bool) -> Option<bool> {
        let primitive: &[&str] = match is_kotlin {
            true => &[
                "Int", "Long", "Short", "Byte", "Boolean", "Double", "Float", "Char",
            ],
            false => &[
                "int", "long", "short", "byte", "boolean", "double", "float", "char",
            ],
        };
        match primitive.contains(&self.last()) {
            _ if self.is_nullable => Some(true),
            true if !self.is_array => Some(false),
            // Kotlin has no NULL here, but Hibernate stores it without a word.
            _ => (!is_kotlin).then_some(true),
        }
    }
}

/// All values of a type of the language.
pub(super) fn basic(ty: &Ty) -> Option<Values> {
    if ty.is_array {
        return (ty.last() == "byte").then(|| Values::Bytes(Bytes::any()));
    }
    let whole = |bits: u32| {
        let most = 1_i128 << (bits - 1);
        Some(Values::Number(Amounts::new([(-most, most - 1)])))
    };
    match ty.last() {
        "String" | "CharSequence" => Some(Values::Text(Rule::any())),
        "ByteArray" => Some(Values::Bytes(Bytes::any())),
        "byte" | "Byte" => whole(8),
        "short" | "Short" => whole(16),
        "int" | "Integer" | "Int" => whole(32),
        "long" | "Long" => whole(64),
        _ => None,
    }
}
