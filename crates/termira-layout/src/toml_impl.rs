//! TOML decode/encode (without serde) of declarative layouts
//! `[layouts.*]`, via the `termira-toml` traits.
//!
//! Format: `[layouts.NAME]` with `description` and `[[layouts.NAME.tab]]` entries;
//! a node is either a pane (`command`, `cwd`, `profile`, `title`, `group`,
//! `send`, `focus`) or a split (`split`, `ratio`, `children`).
//! Unknown keys are rejected.

use crate::{LayoutSpec, Orientation, PaneSpec, Spec, TabSpec};
use termira_toml::{DecodeError, FromToml, TableBuilder, TableReader, ToToml, Value};

termira_toml::toml_enum!(Orientation { Horizontal = "horizontal", Vertical = "vertical" });

termira_toml::toml_struct!(PaneSpec {
    command: Option<String>,
    cwd: Option<String>,
    profile: Option<String>,
    title: Option<String>,
    group: Option<String>,
    send: Option<String>,
    focus: Option<bool>,
});

termira_toml::toml_struct!(TabSpec { title: Option<String>, root: Option<Spec> });

impl FromToml for Spec {
    fn from_toml(v: &Value) -> Result<Self, DecodeError> {
        let t = v.as_table().ok_or_else(|| DecodeError::expected("a table", v))?;
        if !t.contains_key("split") {
            return PaneSpec::from_toml(v).map(Spec::Pane);
        }
        let mut r = TableReader::new(v)?;
        let split: Orientation = r.field("split")?;
        let ratio: f32 = r.field_or("ratio", 0.5)?;
        let children: Vec<Spec> = r.field("children")?;
        r.finish()?;
        Ok(Spec::Split { split, ratio, children })
    }
}

impl ToToml for Spec {
    fn to_toml(&self) -> Value {
        match self {
            Spec::Pane(p) => p.to_toml(),
            Spec::Split { split, ratio, children } => {
                let mut b = TableBuilder::new();
                b.insert("split", split);
                b.insert("ratio", ratio);
                b.insert("children", children);
                b.finish()
            }
        }
    }
}

impl FromToml for LayoutSpec {
    fn from_toml(v: &Value) -> Result<Self, DecodeError> {
        let mut r = TableReader::new(v)?;
        let description: Option<String> = r.field("description")?;
        let tabs: Vec<TabSpec> = r.field_or("tab", Vec::new())?;
        r.finish()?;
        Ok(LayoutSpec { description, tabs })
    }
}

impl ToToml for LayoutSpec {
    fn to_toml(&self) -> Value {
        let mut b = TableBuilder::new();
        b.insert("description", &self.description);
        b.insert("tab", &self.tabs);
        b.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_roundtrip_and_strictness() {
        let src = "description = \"d\"\n[[tab]]\ntitle = \"t\"\n[tab.root]\nsplit = \"vertical\"\nchildren = [{ command = \"vim\" }, { focus = true }]\n";
        let v = termira_toml::parse(src).unwrap();
        let l = LayoutSpec::from_toml(&v).unwrap();
        assert_eq!(l.tabs[0].root.as_ref().unwrap().pane_count(), 2);
        assert_eq!(LayoutSpec::from_toml(&l.to_toml()).unwrap(), l);
        let bad = termira_toml::parse("[[tab]]\n[tab.root]\ncomand = \"x\"\n").unwrap();
        let e = LayoutSpec::from_toml(&bad).unwrap_err();
        assert_eq!(e.path_string(), "tab[0].root.comand");
    }
}
