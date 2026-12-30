// Generated from release.json by scripts/release.mjs. What the numbers mean: VERSIONS.md
use crate::base::contract::Contract;

pub const CLIENT_VERSION: &str = "0.00.55";
pub const CLIENT_BUILD: i64 = 224;
pub const SERVER_VERSION: &str = "0.00.56";
pub const SERVER_BUILD: i64 = 225;
/// The number of the schema in `sql/compact`.
pub const DATABASE_VERSION: i64 = 6;
/// What each side speaks, and the oldest of the other side that it still understands.
pub const CLIENT_CONTRACT: Contract = Contract {
    number: 1,
    accepts_from: 1,
};
pub const SERVER_CONTRACT: Contract = Contract {
    number: 1,
    accepts_from: 1,
};
/// What people read.
pub const PRODUCT_NAME: &str = "MuseLens";
/// Where releases are published.
pub const PRODUCT_REPOSITORY: &str = "patrick-shim/muse-lens";
