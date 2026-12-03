//! A partial section of the configuration file must keep the REAL default values for missing keys
//! (regression: `General` derived `Default`, which set missing booleans to `false` and `replay_snapshots` to 0).

use termira_config::Config;

#[test]
fn general_partiel_garde_les_valeurs_par_defaut() {
    let c = Config::parse("[general]\nsocket = \"/tmp/x.sock\"\n").unwrap();
    let d = Config::default().general;
    assert_eq!(c.general.socket, "/tmp/x.sock");
    assert_eq!(c.general.confirm_close, d.confirm_close);
    assert_eq!(c.general.watch_config, d.watch_config);
    assert_eq!(c.general.single_instance, d.single_instance);
    assert_eq!(c.general.replay_snapshots, d.replay_snapshots);
    assert_eq!(c.general.accessibility, d.accessibility);
    assert_eq!(c.general.file_transfer, d.file_transfer);
    assert!(c.general.confirm_close && c.general.watch_config && c.general.file_transfer, "the documented defaults are true");
    assert_eq!(c.general.replay_snapshots, 120);
}

#[test]
fn chaque_section_partielle_equivaut_aux_defauts_plus_la_cle_donnee() {
    // For each section, a single given key (its default value) must not change the rest.
    let base = Config::default();
    let texts = [
        "[general]\nsocket = \"\"\n".to_string(),
        format!("[appearance]\nsmooth_scroll = {}\n", base.appearance.smooth_scroll),
        format!("[broadcast]\nindicator = {}\n", base.broadcast.indicator),
        format!("[session]\nrestore = {}\n", base.session.restore),
        format!("[hints]\nenabled = {}\n", base.hints.enabled),
    ];
    for text in texts.iter().map(String::as_str) {
        let c = Config::parse(text).unwrap_or_else(|e| panic!("{text}: {e:?}"));
        assert_eq!(c.general, base.general, "{text}");
        assert_eq!(c.appearance, base.appearance, "{text}");
        assert_eq!(c.broadcast, base.broadcast, "{text}");
        assert_eq!(c.session, base.session, "{text}");
        assert_eq!(c.hints, base.hints, "{text}");
        assert_eq!(c.quake, base.quake, "{text}");
    }
}
