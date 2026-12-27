#[derive(sqlx::Type)]
#[sqlx(rename_all = "lowercase")]
pub enum Switch {
    On,
    Off,
}

/// Two structs for one table, with other types.
pub struct Account {
    pub state: Switch,
}

pub mod api {
    pub struct Account {
        pub state: String,
    }
}

/// The type is not in these files.
pub struct Badge {
    pub state: other::State,
}

/// Two types have this name, and both are in other files.
pub struct Card {
    pub level: Level,
}

#[derive(Queryable)]
#[diesel(table_name = drafts)]
pub struct Draft {
    #[diesel(deserialize_as = String)]
    pub state: Switch,
    pub other: Vec<Switch>,
}

/// Two tables have this name.
pub struct Event {
    pub state: Switch,
}

/// Diesel writes the texts below, and not those of strum.
#[derive(strum::Display)]
#[strum(serialize_all = "lowercase")]
pub enum FileState {
    On,
    Off,
}

impl ToSql<Text, Pg> for FileState {
    fn to_sql<'b>(&'b self, out: &mut Output<'b, '_, Pg>) -> serialize::Result {
        out.write_all(b"on")?;
        Ok(IsNull::No)
    }
}

pub struct File {
    pub state: FileState,
}

/// Other code turns the text into a number.
pub struct Game {
    pub state: Switch,
}

/// Belongs to another table.
#[diesel(table_name = old_hints)]
pub struct Hint {
    pub state: Switch,
}

pub struct Item {
    #[sqlx(skip)]
    pub state: Switch,
}

/// Rust has no rule here.
pub struct Job {
    pub state: Option<String>,
}

pub struct Key {
    pub state: Switch,
}

pub struct Link {
    pub state: Switch,
}

/// The name of the column is another one.
pub struct Map {
    #[sqlx(rename = "status")]
    pub state: Switch,
}

/// The column has no rule.
pub struct Note {
    pub state: Switch,
}

/// `diesel(sql_type)` names no variant. The texts are those of `as_str`, which is hard to read here.
#[derive(AsExpression, FromSqlRow)]
#[diesel(sql_type = Text)]
pub enum Phase {
    Queued,
    Done,
    Unknown,
}

impl Phase {
    pub fn as_str(&self) -> &str {
        use Phase::*;
        match self {
            Queued => "queued",
            Done => "done",
            Unknown => "*unknown*",
        }
    }
}

impl ToSql<Text, Pg> for Phase {
    fn to_sql<'b>(&'b self, out: &mut Output<'b, '_, Pg>) -> serialize::Result {
        <str as ToSql<Text, Pg>>::to_sql(self.as_str(), &mut out.reborrow())
    }
}

pub struct Order {
    pub phase: Phase,
}

#[derive(Insertable)]
#[diesel(table_name = pages)]
pub struct NewPage {
    #[diesel(serialize_as = String)]
    pub state: Switch,
    /// These two hold several columns, and not the one of their name.
    #[diesel(embed)]
    pub parts: Switch,
    #[sqlx(flatten)]
    pub rest: Switch,
}

/// sqlx writes the texts below, and not those of strum.
#[derive(strum::Display)]
#[strum(serialize_all = "lowercase")]
pub enum QueueState {
    On,
    Off,
}

impl sqlx::Encode<'_, Postgres> for QueueState {
    fn encode_by_ref(&self, buf: &mut PgArgumentBuffer) -> Result<IsNull, BoxDynError> {
        <&str as sqlx::Encode<Postgres>>::encode("on", buf)
    }
}

pub struct Queue {
    pub state: QueueState,
}
