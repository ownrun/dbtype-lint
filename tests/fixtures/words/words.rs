pub struct Words {
    pub same: Same,
    pub more: More,
    pub code_same: CodeSame,
    pub code_more: CodeMore,
    pub capitals: Capitals,
}

pub struct Same(String);

impl TryFrom<String> for Same {
    type Error = ();

    fn try_from(text: String) -> Result<Self, ()> {
        if !matches!(text.as_str(), "né" | "abc") {
            return Err(());
        }
        Ok(Self(text))
    }
}

pub struct More(String);

impl TryFrom<String> for More {
    type Error = ();

    fn try_from(text: String) -> Result<Self, ()> {
        if !matches!(text.as_str(), "abcd") {
            return Err(());
        }
        Ok(Self(text))
    }
}

pub struct CodeSame(String);

impl TryFrom<String> for CodeSame {
    type Error = ();

    fn try_from(text: String) -> Result<Self, ()> {
        if text.len() < 3 {
            return Err(());
        }
        if !matches!(text.as_str(), "né" | "abc") {
            return Err(());
        }
        Ok(Self(text))
    }
}

pub struct CodeMore(String);

impl TryFrom<String> for CodeMore {
    type Error = ();

    fn try_from(text: String) -> Result<Self, ()> {
        if text.len() < 4 {
            return Err(());
        }
        if !matches!(text.as_str(), "abcd" | "béb") {
            return Err(());
        }
        Ok(Self(text))
    }
}

pub struct Capitals(String);

impl TryFrom<String> for Capitals {
    type Error = ();

    fn try_from(text: String) -> Result<Self, ()> {
        if !matches!(text.as_str(), "abc" | "def") {
            return Err(());
        }
        Ok(Self(text))
    }
}
