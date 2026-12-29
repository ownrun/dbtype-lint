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
}

/// The names of `strum` are for people.
#[derive(EnumIter, DeriveActiveEnum, strum::Display)]
#[strum(serialize_all = "snake_case")]
#[sea_orm(rs_type = "String", db_type = "Text")]
pub enum Kind {
    #[sea_orm(string_value = "B")]
    Black,
    #[sea_orm(string_value = "G")]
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
