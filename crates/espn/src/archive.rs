use crate::Fetched;
use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use rand::RngExt;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

/// Content-addressed, gzipped copy of every raw ESPN response on local disk.
/// Lets us re-parse history after a parser fix without re-fetching from ESPN.
#[derive(Debug, Clone)]
pub struct Archive {
    root: PathBuf,
}

impl Archive {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// Store `f` at `{endpoint}/{YYYY}/{MM}/{DD}/{sha256}.json.gz` and return that
    /// path relative to the root. Identical bodies on the same day share a file,
    /// so re-storing is a no-op.
    pub fn store(&self, f: &Fetched) -> io::Result<PathBuf> {
        let rel = Path::new(f.endpoint.name())
            .join(f.fetched_at.format("%Y/%m/%d").to_string())
            .join(format!("{}.json.gz", f.sha256));
        let dest = self.root.join(&rel);
        if dest.exists() {
            return Ok(rel);
        }
        let dir = dest.parent().unwrap_or(&self.root);
        fs::create_dir_all(dir)?;

        // Write to a temp file and rename into place: rename is atomic on the
        // same filesystem, so a crash can never leave a truncated `.json.gz`
        // that the `exists()` dedupe check above would then trust forever.
        let tmp = dir.join(format!(
            ".{}.{:016x}.tmp",
            f.sha256,
            rand::rng().random::<u64>()
        ));
        let written = write_gz(&tmp, &f.body).and_then(|()| fs::rename(&tmp, &dest));
        if written.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        written.map(|()| rel)
    }

    /// Decompressed body of a file previously returned by [`Archive::store`].
    pub fn load(&self, path: &Path) -> io::Result<Vec<u8>> {
        let mut body = Vec::new();
        GzDecoder::new(File::open(self.root.join(path))?).read_to_end(&mut body)?;
        Ok(body)
    }
}

fn write_gz(path: &Path, body: &[u8]) -> io::Result<()> {
    let mut gz = GzEncoder::new(File::create(path)?, Compression::default());
    gz.write_all(body)?;
    // Flush to disk before the rename makes the file visible under its real name.
    gz.finish()?.sync_all()
}
