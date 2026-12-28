use std::fmt::{self, Display};

#[derive(diesel_derive_enum::DbEnum)]
pub enum Fruit {
    Apple,
    Pear,
    BlackCurrant,
}

/// `Display` and serde agree, so these are the texts.
#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    Ready,
    HalfDone,
    Failed,
}

impl fmt::Display for JobState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ready => write!(f, "ready"),
            JobState::HalfDone => f.write_str("half_done"),
            Self::Failed => write!(f, "failed"),
        }
    }
}

/// `Display` is for people here.
#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
pub enum JobLabel {
    Ready,
    HalfDone,
}

impl Display for JobLabel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ready => write!(f, "Ready"),
            Self::HalfDone => write!(f, "Half done"),
        }
    }
}

/// Nothing confirms what `Display` writes.
pub enum JobAlone {
    Ready,
}

impl Display for JobAlone {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ready => write!(f, "ready"),
        }
    }
}

pub enum Jar {
    Glass,
}

impl Jar {
    pub fn as_str(&self) -> &str {
        match self {
            Self::Glass => "glass",
        }
    }
}

/// One arm stands for several variants.
#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ShownRest {
    Ready,
    HalfDone,
}

impl Display for ShownRest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ready => write!(f, "ready"),
            _ => write!(f, "half_done"),
        }
    }
}

/// The text comes from a value.
#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ShownFilled {
    Ready,
    HalfDone,
}

impl Display for ShownFilled {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ready => write!(f, "ready"),
            Self::HalfDone => write!(f, "{}", HALF),
        }
    }
}

/// `half{HALF}` is not the text.
#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ShownBraces {
    Ready,
    HalfDone,
}

impl Display for ShownBraces {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ready => write!(f, "ready"),
            Self::HalfDone => write!(f, "half{HALF}"),
        }
    }
}

/// `as_str` decides, and `Display` is for people.
#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ShownBoth {
    Ready,
    HalfDone,
}

impl ShownBoth {
    pub fn as_str(&self) -> &str {
        match self {
            Self::Ready => "ready",
            Self::HalfDone => "half_done",
        }
    }
}

impl Display for ShownBoth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ready => write!(f, "Ready"),
            Self::HalfDone => write!(f, "Half done"),
        }
    }
}

/// sqlx writes to the database, so it decides.
#[derive(Serialize, sqlx::Type)]
#[sqlx(rename_all = "snake_case")]
#[serde(rename_all = "camelCase")]
pub enum ShownStored {
    Ready,
    HalfDone,
}

impl Display for ShownStored {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ready => write!(f, "Ready"),
            Self::HalfDone => write!(f, "Half done"),
        }
    }
}
