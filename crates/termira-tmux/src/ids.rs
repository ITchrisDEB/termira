//! tmux identifiers: `$n` (session), `@n` (window), `%n` (pane).
//!
//! Commands we emit never name their target (a name is controlled by programs in the pane);
//! they use only these validated numeric identifiers.

use std::fmt;

macro_rules! id_type {
    ($(#[$m:meta])* $name:ident, $sigil:literal) => {
        $(#[$m])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(pub u32);
        impl $name {
            /// Parses `<sigil>n` (n: 1 to 10 decimal digits that fit in a `u32`).
            pub fn parse(s: &str) -> Option<Self> {
                let rest = s.strip_prefix($sigil)?;
                if rest.is_empty() || rest.len() > 10 || !rest.bytes().all(|b| b.is_ascii_digit()) {
                    return None;
                }
                rest.parse::<u32>().ok().map($name)
            }
        }
        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}{}", $sigil, self.0)
            }
        }
    };
}

id_type!(/// Session identifier (`$n`).
    SessionId, '$');
id_type!(/// Window identifier (`@n`).
    WindowId, '@');
id_type!(/// Pane identifier (`%n`).
    PaneId, '%');

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_et_affichage() {
        assert_eq!(PaneId::parse("%12"), Some(PaneId(12)));
        assert_eq!(WindowId::parse("@0").unwrap().to_string(), "@0");
        assert_eq!(SessionId::parse("$3"), Some(SessionId(3)));
    }

    #[test]
    fn rejets() {
        for s in ["", "%", "%-1", "%1a", "@1", "%99999999999", "% 1", "%+1", "%１"] {
            assert_eq!(PaneId::parse(s), None, "{s:?}");
        }
    }
}
