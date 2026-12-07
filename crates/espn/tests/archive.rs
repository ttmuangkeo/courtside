use bytes::Bytes;
use chrono::{DateTime, Utc};
use courtside_espn::{Archive, Endpoint, Fetched};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

fn files_under(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let p = entry.unwrap().path();
        if p.is_dir() {
            out.extend(files_under(&p));
        } else {
            out.push(p);
        }
    }
    out
}

#[test]
fn archive_dedupes() {
    let dir = tempfile::tempdir().unwrap();
    let archive = Archive::new(dir.path());
    let body = Bytes::from_static(br#"{"ok":true}"#);
    let fetched = Fetched {
        endpoint: Endpoint::Injuries,
        sha256: hex::encode(Sha256::digest(&body)),
        body: body.clone(),
        fetched_at: "2026-12-07T03:04:05Z".parse::<DateTime<Utc>>().unwrap(),
        status: 200,
    };

    let first = archive.store(&fetched).unwrap();
    let second = archive.store(&fetched).unwrap();

    assert_eq!(first, second);
    assert_eq!(
        first,
        Path::new("injuries/2026/12/07").join(format!("{}.json.gz", fetched.sha256))
    );
    assert_eq!(files_under(dir.path()), vec![dir.path().join(&first)]);
    assert_eq!(archive.load(&first).unwrap(), body.to_vec());
}
