//! Optional `macro_rules!` macros (no proc-macro).

/// Implements `FromToml` and `ToToml` for a struct whose TOML keys
/// are the field names. An `Option<T>` field is optional; `= value`
/// gives a default. Unknown keys are rejected.
///
/// ```
/// use termira_toml::{toml_struct, FromToml};
/// #[derive(Debug, PartialEq)]
/// struct Profil { nom: String, taille: f64, theme: Option<String> }
/// toml_struct!(Profil { nom: String, taille: f64 = 12.0, theme: Option<String> });
/// let v = termira_toml::parse("nom = \"a\"").unwrap();
/// assert_eq!(Profil::from_toml(&v).unwrap().taille, 12.0);
/// ```
#[macro_export]
macro_rules! toml_struct {
    ($name:ident { $($field:ident : $ty:ty $(= $default:expr)?),* $(,)? }) => {
        impl $crate::FromToml for $name {
            fn from_toml(v: &$crate::Value) -> ::std::result::Result<Self, $crate::DecodeError> {
                let mut r = $crate::TableReader::new(v)?;
                $( let $field: $ty = $crate::__toml_field!(r, $field, $ty $(, $default)?); )*
                r.finish()?;
                Ok($name { $($field),* })
            }
        }
        impl $crate::ToToml for $name {
            fn to_toml(&self) -> $crate::Value {
                let mut b = $crate::TableBuilder::new();
                $( b.insert(stringify!($field), &self.$field); )*
                b.finish()
            }
        }
    };
}

/// Like [`toml_struct!`] for a struct that implements `Default`: each
/// missing field takes the value of `Default::default()` (equivalent to
/// `#[serde(default)]`). Unknown keys are rejected.
#[macro_export]
macro_rules! toml_struct_default {
    ($name:ident { $($field:ident : $ty:ty),* $(,)? }) => {
        impl $crate::FromToml for $name {
            fn from_toml(v: &$crate::Value) -> ::std::result::Result<Self, $crate::DecodeError> {
                let d = <$name as ::std::default::Default>::default();
                let mut r = $crate::TableReader::new(v)?;
                $( let $field: $ty = r.field_or::<$ty>(stringify!($field), d.$field)?; )*
                r.finish()?;
                Ok($name { $($field),* })
            }
        }
        impl $crate::ToToml for $name {
            fn to_toml(&self) -> $crate::Value {
                let mut b = $crate::TableBuilder::new();
                $( b.insert(stringify!($field), &self.$field); )*
                b.finish()
            }
        }
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __toml_field {
    ($r:ident, $field:ident, $ty:ty) => {
        $r.field::<$ty>(stringify!($field))?
    };
    ($r:ident, $field:ident, $ty:ty, $default:expr) => {
        $r.field_or::<$ty>(stringify!($field), $default)?
    };
}

/// Implements `FromToml` and `ToToml` for a string enumeration. An
/// unknown value is rejected with the list of allowed values and, when
/// possible, a suggestion.
///
/// ```
/// use termira_toml::{toml_enum, FromToml};
/// #[derive(Debug, PartialEq)]
/// enum Mode { Auto, Sombre }
/// toml_enum!(Mode { Auto = "auto", Sombre = "sombre" });
/// let v = termira_toml::Value::from("sombr");
/// assert!(Mode::from_toml(&v).unwrap_err().to_string().contains("sombre"));
/// ```
#[macro_export]
macro_rules! toml_enum {
    ($name:ident { $($variant:ident = $text:expr),+ $(,)? }) => {
        impl $crate::FromToml for $name {
            fn from_toml(v: &$crate::Value) -> ::std::result::Result<Self, $crate::DecodeError> {
                let s = v.as_str().ok_or_else(|| $crate::DecodeError::expected("a string", v))?;
                match s {
                    $( $text => Ok($name::$variant), )+
                    other => {
                        let all = [$($text),+];
                        let mut e = $crate::DecodeError::new(format!(
                            "unknown value `{other}` (allowed: {})", all.join(", ")));
                        if let Some(n) = $crate::suggest::closest(other, all) {
                            e = e.with_suggestion(format!("did you mean \"{n}\"?"));
                        }
                        Err(e)
                    }
                }
            }
        }
        impl $crate::ToToml for $name {
            fn to_toml(&self) -> $crate::Value {
                match self { $( $name::$variant => $crate::Value::from($text), )+ }
            }
        }
    };
}
