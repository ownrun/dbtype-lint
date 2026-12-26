const MAX: usize = 100;

pub struct Twice(String);

impl Twice {
    pub fn new(s: &str) -> Result<Self, Error> {
        if s.chars().count() > 9 {
            return Err(Error);
        }
        Ok(Self(s.to_owned()))
    }
}
