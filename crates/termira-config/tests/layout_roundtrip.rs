//! A layout saved from the window (`layout-save`) is written to `layouts/NAME.toml` and reads back identical.

use termira_config::Config;
use termira_layout::{LayoutSpec, Orientation, PaneSpec, Spec, TabSpec};

#[test]
fn le_fichier_ecrit_se_recharge_a_l_identique() {
    let dir = std::env::temp_dir().join(format!("termira-layout-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("layouts")).unwrap();
    std::fs::write(dir.join("config.toml"), "# settings\n[window]\nseparator_width = 4.0\n").unwrap();
    let layout = LayoutSpec {
        description: Some("saved from the running window".into()),
        tabs: vec![
            TabSpec {
                title: Some("dev".into()),
                root: Some(Spec::Split {
                    split: Orientation::Vertical,
                    ratio: 0.6,
                    children: vec![
                        Spec::Pane(PaneSpec { cwd: Some("/tmp".into()), title: Some("editor".into()), focus: Some(true), ..Default::default() }),
                        Spec::Split {
                            split: Orientation::Horizontal,
                            ratio: 0.5,
                            children: vec![Spec::pane(), Spec::Pane(PaneSpec { profile: Some("default".into()), group: Some("g1".into()), ..Default::default() })],
                        },
                    ],
                }),
            },
            TabSpec { title: None, root: Some(Spec::pane()) },
        ],
    };
    let text = termira_toml::to_string(&termira_toml::ToToml::to_toml(&layout));
    std::fs::write(dir.join("layouts/ma-vue.toml"), &text).unwrap();
    let c = Config::load(&dir.join("config.toml")).unwrap_or_else(|e| panic!("{e:?}\n{text}"));
    assert_eq!(c.layouts["ma-vue"], layout, "{text}");
    // The main file was left untouched.
    assert!(std::fs::read_to_string(dir.join("config.toml")).unwrap().contains("# settings"));
    let _ = std::fs::remove_dir_all(&dir);
}
