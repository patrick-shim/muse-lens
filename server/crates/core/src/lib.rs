//! Validated contracts, pure domain decisions and application ports.
pub mod archive;
pub mod base;
pub mod captions;
pub mod collection;
pub mod computers;
pub mod contracts;
pub mod names;
pub mod photos;
pub mod services;
pub mod setup;
pub use base::error::{Error, ErrorKind, Result};
pub use base::identity::{BOTH_LINE, PRODUCT_COMMIT, SERVER_LINE, SERVER_MADE};
pub use base::misfit::Misfit;
pub use base::product::{
    CLIENT_BUILD, CLIENT_CONTRACT, CLIENT_VERSION, DATABASE_VERSION, PRODUCT_NAME,
    PRODUCT_REPOSITORY, SERVER_BUILD, SERVER_CONTRACT, SERVER_VERSION,
};
