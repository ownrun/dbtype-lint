pub struct Product {
    pub id: i64,
    pub stars: Stars,
    pub stock: Stock,
    pub picture_hash: PictureHash,
}

pub struct Stars(i16);

impl Stars {
    pub fn new(value: i16) -> Result<Self, Invalid> {
        if !(0..=5).contains(&value) {
            return Err(Invalid);
        }
        Ok(Self(value))
    }
}

pub struct Stock(i32);

impl Stock {
    pub fn new(value: i32) -> Result<Self, Invalid> {
        if value < 0 {
            return Err(Invalid);
        }
        Ok(Self(value))
    }
}

pub struct PictureHash([u8; 32]);
