//! The values that the types of each database hold.

use sqlparser::ast::{
    ArrayElemTypeDef, BinaryLength, CharacterLength, DataType, EnumMember, ObjectName,
};

use crate::Values;
use crate::sql::{ValueType, key};
use crate::values::amount::Amounts;
use crate::values::bytes::Bytes;
use crate::values::rule::Rule;

const CUT: &str = "char(n) ignores spaces at the end, use text or varchar";

pub(super) const fn texts(rule: Rule) -> ValueType {
    ValueType::Known(Values::Text(rule))
}

pub(super) fn numbers(from: i128, to: i128) -> ValueType {
    ValueType::Known(Values::Number(Amounts::new([(from, to)])))
}

/// `varchar(9)`, or without a limit.
fn varying(length: Option<&CharacterLength>) -> ValueType {
    texts(match length {
        Some(CharacterLength::IntegerLength { length, .. }) => {
            Rule::length(0, usize::try_from(*length).ok())
        }
        _ => Rule::any(),
    })
}

/// The bits of a whole number that the database counts itself. `"Serial"` is a type of the project.
pub(super) fn serial(name: &ObjectName) -> Option<u32> {
    match name.to_string().to_lowercase().as_str() {
        "smallserial" | "serial2" => Some(16),
        "serial" | "serial4" => Some(32),
        "bigserial" | "serial8" => Some(64),
        _ => None,
    }
}

/// The type of the values, and whether there is a list of them.
pub(super) fn postgres_type(data_type: &DataType) -> (ValueType, bool) {
    let number = |from: i64, to: i64| numbers(from.into(), to.into());
    let value = match data_type {
        DataType::Array(ArrayElemTypeDef::SquareBracket(element, _)) => {
            return (postgres_type(element).0, true);
        }
        DataType::Text => texts(Rule::any()),
        DataType::Varchar(length)
        | DataType::CharVarying(length)
        | DataType::CharacterVarying(length) => varying(length.as_ref()),
        DataType::SmallInt(_) | DataType::Int2(_) => number(i16::MIN.into(), i16::MAX.into()),
        DataType::Int(_) | DataType::Integer(_) | DataType::Int4(_) => {
            number(i32::MIN.into(), i32::MAX.into())
        }
        DataType::BigInt(_) | DataType::Int8(_) => number(i64::MIN, i64::MAX),
        DataType::Bytea => ValueType::Known(Values::Bytes(Bytes::any())),
        DataType::Char(_) | DataType::Character(_) => ValueType::OddText(CUT),
        DataType::Custom(name, _) if serial(name).is_some() => serial(name)
            .map_or(ValueType::Other, |bits| {
                ValueType::Known(Values::Number(Amounts::signed(bits)))
            }),
        DataType::Custom(name, _) => match key(name).as_str() {
            "bpchar" => ValueType::OddText("bpchar ignores spaces at the end, use text or varchar"),
            "name" => ValueType::OddText("PostgreSQL cuts a long name instead of refusing it"),
            name => ValueType::Named(name.to_owned()),
        },
        _ => ValueType::Other,
    };
    (value, false)
}

pub(super) fn mysql_type(data_type: &DataType) -> ValueType {
    use DataType as Type;
    let signed = |bits: u32| ValueType::Known(Values::Number(Amounts::signed(bits)));
    let unsigned = |bits: u32| numbers(0, (1 << bits) - 1);
    match data_type {
        Type::Enum(members, _) => {
            let words = members.iter().map(|member| match member {
                EnumMember::Name(word) | EnumMember::NamedValue(word, _) => word.clone(),
            });
            texts(Rule::loosely_listed(words))
        }
        Type::Varchar(length)
        | Type::Nvarchar(length)
        | Type::CharVarying(length)
        | Type::CharacterVarying(length) => varying(length.as_ref()),
        Type::Text | Type::MediumText | Type::LongText => texts(Rule::any()),
        Type::TinyText => ValueType::OddText("tinytext holds 255 bytes, use varchar"),
        Type::Char(_) | Type::Character(_) => ValueType::OddText(CUT),
        Type::TinyInt(_) | Type::Bool | Type::Boolean => signed(8),
        Type::TinyIntUnsigned(_) => unsigned(8),
        Type::SmallInt(_) | Type::Int2(_) => signed(16),
        Type::SmallIntUnsigned(_) | Type::Int2Unsigned(_) => unsigned(16),
        Type::MediumInt(_) => signed(24),
        Type::MediumIntUnsigned(_) => unsigned(24),
        Type::Int(_) | Type::Integer(_) | Type::Int4(_) => signed(32),
        Type::IntUnsigned(_) | Type::IntegerUnsigned(_) | Type::Int4Unsigned(_) => unsigned(32),
        Type::BigInt(_) | Type::Int8(_) => signed(64),
        Type::BigIntUnsigned(_) | Type::Int8Unsigned(_) => unsigned(64),
        Type::Varbinary(Some(BinaryLength::IntegerLength { length })) => {
            let length = Amounts::new([(0, i128::from(*length))]);
            ValueType::Known(Values::Bytes(Bytes::length(&length)))
        }
        Type::Blob(_) | Type::MediumBlob | Type::LongBlob => {
            ValueType::Known(Values::Bytes(Bytes::any()))
        }
        _ => ValueType::Other,
    }
}

/// SQLite looks for words in the name of the type, and does not know lengths.
pub(super) fn sqlite_type(data_type: &DataType) -> ValueType {
    let name = data_type.to_string().to_uppercase();
    let has = |words: &[&str]| words.iter().any(|word| name.contains(word));
    if has(&["INT"]) {
        numbers(i64::MIN.into(), i64::MAX.into())
    } else if has(&["CHAR", "CLOB", "TEXT"]) {
        texts(Rule::any())
    } else if has(&["BLOB"]) {
        ValueType::Known(Values::Bytes(Bytes::any()))
    } else {
        ValueType::Other
    }
}
