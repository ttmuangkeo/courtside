use std::collections::HashMap;

use courtside::Config;

fn cfg(pairs: &[(&str, &str)]) -> anyhow::Result<Config> {
    let m: HashMap<String, String> = pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    Config::from_lookup(|k| m.get(k).cloned())
}

#[test]
fn defaults_apply_when_only_database_url_is_set() {
    let c = cfg(&[("DATABASE_URL", "postgres://x")]).unwrap();
    assert_eq!(c.database_url, "postgres://x");
    assert_eq!(c.archive_dir, std::path::PathBuf::from("./data/archive"));
    assert_eq!(c.bind_addr.to_string(), "127.0.0.1:8080");
    assert_eq!(c.espn_site_base.as_str(), courtside_espn::DEFAULT_SITE_BASE);
}

#[test]
fn missing_database_url_is_an_error() {
    assert!(cfg(&[]).is_err());
}

#[test]
fn site_base_without_trailing_slash_is_normalised() {
    let c = cfg(&[
        ("DATABASE_URL", "postgres://x"),
        ("ESPN_SITE_BASE", "http://localhost:9/apis/site"),
    ])
    .unwrap();
    assert_eq!(c.espn_site_base.as_str(), "http://localhost:9/apis/site/");
}

#[test]
fn bad_site_base_is_an_error() {
    for bad in ["mailto:x", "not a url", "ftp://host/path/"] {
        assert!(
            cfg(&[("DATABASE_URL", "postgres://x"), ("ESPN_SITE_BASE", bad)]).is_err(),
            "{bad} should be rejected"
        );
    }
}

#[test]
fn debug_output_redacts_the_database_password() {
    let c = cfg(&[("DATABASE_URL", "postgres://u:hunter2@db/x")]).unwrap();
    let shown = format!("{c:?}");
    assert!(!shown.contains("hunter2"), "{shown}");
    assert!(shown.contains("<redacted>"));
}
