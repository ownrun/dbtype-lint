use sqlx::Type;

#[derive(DeriveEntityModel)]
#[sea_orm(table_name = "teas")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,
    pub kind: Kind,
    pub shade: Shade,
    pub sort: Sort,
    pub level: Level,
    pub size: Size,
    pub login: Login,
    pub role: Role,
    pub taste: Taste,
    pub origin: Origin,
    pub grade: Grade,
    pub form: Form,
}

/// The names of `strum` are for people.
#[derive(EnumIter, DeriveActiveEnum, strum::Display)]
#[strum(serialize_all = "snake_case")]
#[sea_orm(rs_type = "String", db_type = "Text")]
pub enum Kind {
    #[sea_orm(string_value = "B")]
    Black,
    #[sea_orm(string_value = "G", rename = "UPPERCASE")]
    Green,
}

#[derive(EnumIter, DeriveActiveEnum)]
#[sea_orm(rs_type = "String", db_type = "Text", rename_all = "snake_case")]
pub enum Shade {
    VeryLight,
    #[sea_orm(rename = "UPPERCASE")]
    Dark,
}

#[derive(EnumIter)]
#[cfg_attr(feature = "db", derive(DeriveActiveEnum), sea_orm(rs_type = "String", db_type = "Text"))]
pub enum Sort {
    #[cfg_attr(feature = "db", sea_orm(string_value = "leaf"))]
    Leaf,
    #[cfg_attr(feature = "db", sea_orm(string_value = "bag"))]
    Bag,
}

#[derive(EnumIter, DeriveActiveEnum, strum::Display)]
#[strum(serialize_all = "snake_case")]
#[sea_orm(rs_type = "i32", db_type = "Integer")]
pub enum Level {
    #[sea_orm(num_value = 1)]
    Low,
    #[sea_orm(num_value = 2)]
    High,
}

#[derive(EnumIter, DeriveActiveEnum)]
#[sea_orm(rs_type = "String", db_type = "Text", rename_all = "UPPERCASE")]
pub enum Size {
    Small,
    Large,
}

/// Two capitals in a row are not clear, so the texts of `strum` count.
#[derive(EnumIter, DeriveActiveEnum, strum::Display)]
#[strum(serialize_all = "snake_case")]
#[sea_orm(rs_type = "String", db_type = "Text", rename_all = "snake_case")]
pub enum Login {
    #[strum(serialize = "o_auth")]
    OAuth,
    Password,
}

/// SeaORM stores `Admin`.
#[derive(EnumIter, DeriveActiveEnum)]
#[sea_orm(rs_type = "String", db_type = "Text", rename_all = "PascalCase")]
#[allow(non_camel_case_types)]
pub enum Role {
    admin,
    user,
}

/// The code writes `as_str` to another database.
#[derive(EnumIter, DeriveActiveEnum)]
#[sea_orm(rs_type = "String", db_type = "Text", rename_all = "UPPERCASE")]
pub enum Taste {
    Sweet,
    Bitter,
}

impl Taste {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Sweet => "sweet",
            Self::Bitter => "bitter",
        }
    }
}

/// The same with `sqlx`.
#[derive(EnumIter, DeriveActiveEnum, sqlx::Type)]
#[sqlx(rename_all = "lowercase")]
#[sea_orm(rs_type = "String", db_type = "Text", rename_all = "UPPERCASE")]
pub enum Origin {
    China,
    India,
}

/// The linter cannot read this `as_str`, so SeaORM does not count.
#[derive(EnumIter, DeriveActiveEnum, strum::Display)]
#[strum(serialize_all = "lowercase")]
#[sea_orm(rs_type = "String", db_type = "Text", rename_all = "UPPERCASE")]
pub enum Grade {
    Good,
    Best,
}

impl Grade {
    pub fn as_str(&self) -> &'static str {
        use Grade::*;
        match self {
            Good => "good",
            Best => "best",
        }
    }
}

/// `Type` is the one of `sqlx`.
#[derive(EnumIter, DeriveActiveEnum, Type, strum::Display)]
#[strum(serialize_all = "PascalCase")]
#[sea_orm(rs_type = "String", db_type = "Text", rename_all = "UPPERCASE")]
pub enum Form {
    Loose,
    Pressed,
}
