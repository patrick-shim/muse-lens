//! Values that are one word of a fixed list, such as the state of a job.

/// An enum of which each value is written once with its word: that word is sent, is stored and
/// is read back.
macro_rules! words {
    ($($(#[$about:meta])* pub enum $name:ident { $($(#[$note:meta])* $value:ident = $word:literal,)+ })+) => {$(
        $(#[$about])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
        pub enum $name {
            $($(#[$note])* #[serde(rename = $word)] $value,)+
        }
        impl $name {
            pub fn as_str(&self) -> &'static str {
                match self {
                    $(Self::$value => $word,)+
                }
            }
        }
        impl std::str::FromStr for $name {
            type Err = crate::Error;
            fn from_str(value: &str) -> crate::Result<Self> {
                match value {
                    $($word => Ok(Self::$value),)+
                    _ => Err(crate::Error::invalid("Invalid contract enum value.")),
                }
            }
        }
    )+};
}
pub(crate) use words;
