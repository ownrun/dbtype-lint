#[derive(FromRow)]
pub struct Parcel {
    pub id: i64,
    #[sqlx(flatten)]
    pub buyer: Buyer,
    #[sqlx(flatten)]
    pub hidden: ByHand,
    #[sqlx(flatten)]
    pub base: library::Base,
    #[sqlx(flatten, try_from = "ConvertedRow")]
    pub converted: Converted,
    #[sqlx(flatten)]
    pub profile: Profile,
}

// From a `JOIN`: `parcels` has no email.
#[derive(FromRow)]
pub struct Buyer {
    pub joined: Wrong,
    pub email: String,
    #[sqlx(flatten)]
    pub below: Below,
}

// Also from that `JOIN`.
#[derive(FromRow)]
pub struct Below {
    pub below: Wrong,
}

// Its own code can read another column.
pub struct ByHand {
    pub hidden: Wrong,
}

#[derive(FromRow)]
pub struct Base {
    pub foreign_base: Wrong,
}

#[derive(FromRow)]
pub struct Converted {
    pub converted: Wrong,
}

// For `user_profiles`.
#[derive(FromRow)]
pub struct Profile {
    pub profile: Wrong,
}

pub mod joined {
    // The own field of the other `Order` says more about `orders.mode`.
    #[derive(FromRow)]
    pub struct Order {
        pub id: i64,
        #[sqlx(flatten)]
        pub extra: Extra,
    }

    #[derive(FromRow)]
    pub struct Extra {
        pub mode: Wrong,
    }
}

#[derive(sqlx::Type)]
#[sqlx(rename_all = "snake_case")]
pub enum Wrong {
    X,
}

#[derive(FromRow)]
pub struct Item {
    pub id: i64,
    pub state: ItemState,
}

#[derive(FromRow)]
pub struct OrderItem {
    #[sqlx(flatten)]
    pub item: Item,
    pub quantity: i64,
}

#[derive(sqlx::Type)]
#[sqlx(rename_all = "snake_case")]
pub enum ItemState {
    Active,
    Retired,
}
