//! The table `app.parcels` has two structs.

pub struct Parcel {
    pub size: String,
}

pub mod wire {
    pub struct Parcel {
        pub size: super::super::PaperSize,
    }
}

/// `len` counts bytes.
pub struct Hand(String);

impl Hand {
    pub fn new(value: String) -> Result<Self, Invalid> {
        if value.is_empty() || value.len() > 6 || !value.chars().all(|c| c.is_ascii_lowercase()) {
            return Err(Invalid);
        }
        Ok(Self(value))
    }
}

pub struct Site(String);

impl Site {
    pub fn new(value: String) -> Result<Self, Invalid> {
        if value.is_empty() {
            return Err(Invalid);
        }
        let _url = Url::parse(&value)?;
        Ok(Self(value))
    }
}

pub struct Count(u8);

impl Count {
    pub fn new(value: u8) -> Result<Self, Invalid> {
        if value == 0 || value > 9 {
            return Err(Invalid);
        }
        Ok(Self(value))
    }
}

pub struct Digest([u8; 32]);
