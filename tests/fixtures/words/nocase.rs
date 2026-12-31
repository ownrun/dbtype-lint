pub struct Codes {
    pub large: Large,
    pub fewer: Fewer,
    pub refused: Small,
    pub pattern: Small,
    pub accent: Small,
    pub twice: Fewer,
    pub fine: Small,
    pub wrong: Small,
    pub counted: Counted,
    pub exact: Small,
}

pub struct Large(String);

impl TryFrom<String> for Large {
    type Error = ();

    fn try_from(text: String) -> Result<Self, ()> {
        if !matches!(text.as_str(), "ABC" | "DEF") {
            return Err(());
        }
        Ok(Self(text))
    }
}

pub struct Fewer(String);

impl TryFrom<String> for Fewer {
    type Error = ();

    fn try_from(text: String) -> Result<Self, ()> {
        if !matches!(text.as_str(), "ABC") {
            return Err(());
        }
        Ok(Self(text))
    }
}

pub struct Small(String);

impl TryFrom<String> for Small {
    type Error = ();

    fn try_from(text: String) -> Result<Self, ()> {
        if !matches!(text.as_str(), "abc" | "def") {
            return Err(());
        }
        Ok(Self(text))
    }
}

pub struct Counted(String);

impl TryFrom<String> for Counted {
    type Error = ();

    fn try_from(text: String) -> Result<Self, ()> {
        if text.len() > 2 {
            return Err(());
        }
        if !matches!(text.as_str(), "A" | "é") {
            return Err(());
        }
        Ok(Self(text))
    }
}
