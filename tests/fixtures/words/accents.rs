pub struct Places {
    pub same: Same,
    pub fewer: Fewer,
    pub other: Other,
    pub exact: Exact,
    pub both_lists: BothLists,
    pub half: Half,
    pub state: State,
    pub place: Place,
}

pub struct Same(String);

impl TryFrom<String> for Same {
    type Error = ();

    fn try_from(text: String) -> Result<Self, ()> {
        if !matches!(text.as_str(), "cafe" | "strasse") {
            return Err(());
        }
        Ok(Self(text))
    }
}

pub struct Fewer(String);

impl TryFrom<String> for Fewer {
    type Error = ();

    fn try_from(text: String) -> Result<Self, ()> {
        if !matches!(text.as_str(), "cafe") {
            return Err(());
        }
        Ok(Self(text))
    }
}

pub struct Other(String);

impl TryFrom<String> for Other {
    type Error = ();

    fn try_from(text: String) -> Result<Self, ()> {
        if !matches!(text.as_str(), "школа" | "дача") {
            return Err(());
        }
        Ok(Self(text))
    }
}

pub struct Exact(String);

impl TryFrom<String> for Exact {
    type Error = ();

    fn try_from(text: String) -> Result<Self, ()> {
        if !matches!(text.as_str(), "cafe") {
            return Err(());
        }
        Ok(Self(text))
    }
}

pub struct BothLists(String);

impl TryFrom<String> for BothLists {
    type Error = ();

    fn try_from(text: String) -> Result<Self, ()> {
        if !matches!(text.as_str(), "cafe" | "bar") {
            return Err(());
        }
        Ok(Self(text))
    }
}

pub struct Half(String);

impl TryFrom<String> for Half {
    type Error = ();

    fn try_from(text: String) -> Result<Self, ()> {
        if !matches!(text.as_str(), "cafe") || !is_open(&text) {
            return Err(());
        }
        Ok(Self(text))
    }
}

pub struct State(String);

impl TryFrom<String> for State {
    type Error = ();

    fn try_from(text: String) -> Result<Self, ()> {
        if !matches!(text.as_str(), "Open" | "bar") {
            return Err(());
        }
        Ok(Self(text))
    }
}

pub struct Place(String);

impl TryFrom<String> for Place {
    type Error = ();

    fn try_from(text: String) -> Result<Self, ()> {
        if !matches!(text.as_str(), "café" | "bar") {
            return Err(());
        }
        Ok(Self(text))
    }
}

pub fn find() {
    sqlx::query("SELECT 1 FROM places WHERE slug = 'café'");
    sqlx::query("SELECT 1 FROM places WHERE slug = 'expired'");
    sqlx::query("SELECT 1 FROM places WHERE same = 'strasse'");
    sqlx::query("SELECT 1 FROM places WHERE same = 'bar'");
    sqlx::query("SELECT 1 FROM places WHERE dots = 'wait...'");
    sqlx::query("SELECT 1 FROM places WHERE country = 'EU'");
    sqlx::query("SELECT 1 FROM places WHERE short = 'CHE'");
}
