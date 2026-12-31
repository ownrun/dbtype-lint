pub struct Tasks {
    pub state: State,
    pub year: Year,
}

pub struct State(String);

impl TryFrom<String> for State {
    type Error = ();

    fn try_from(text: String) -> Result<Self, ()> {
        if !matches!(text.as_str(), "new" | "done") {
            return Err(());
        }
        Ok(Self(text))
    }
}

pub struct Year(String);

impl TryFrom<String> for Year {
    type Error = ();

    fn try_from(text: String) -> Result<Self, ()> {
        if !(text == "NONE"
            || (text.chars().count() == 4 && text.chars().all(|c| matches!(c, '0'..='9'))))
        {
            return Err(());
        }
        Ok(Self(text))
    }
}

pub fn queries() {
    sqlx::query("SELECT year FROM tasks WHERE state = 'NEW'");
    sqlx::query("SELECT year FROM tasks WHERE state = 'OLD'");
}
