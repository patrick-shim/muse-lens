//! What this server can do that one from before could not, told in `/healthz`. An app offers such a
//! thing only when it is there: to show a button that comes to nothing helps nobody, and a server
//! refuses a field that it does not know. The number of the contract is for what neither side can
//! do without. Nothing is ever taken out of this list as long as the server can do it.
use serde::Serialize;

/// Beside the version in `/healthz`.
pub const FIELD: &str = "can";

macro_rules! features {
    ($($(#[$about:meta])* $feature:ident $name:literal;)+) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
        pub enum Feature { $($(#[$about])* #[serde(rename = $name)] $feature),+ }
        impl Feature {
            pub const ALL: &[Self] = &[$(Self::$feature),+];
        }
    };
}
features! {
    /// `PUT /api/v1/computers/own/name`.
    NameComputer "name_computer";
    /// `POST /api/v1/computers/own/disconnect`.
    LeaveServer "leave_server";
}
