use std::fs;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

pub struct TempHome(PathBuf);

impl TempHome {
    pub fn new(tag: &str) -> Self {
        let serial = NEXT.fetch_add(1, Ordering::Relaxed);
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let name =
            format!("selector-{tag}-{}-{stamp}-{serial}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        fs::create_dir_all(&dir).expect("the temporary home must be creatable");
        Self(dir)
    }
}

impl Deref for TempHome {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.0) {
            let path = self.0.display();
            eprintln!("一時ディレクトリを削除できません: {path}: {error}");
        }
    }
}

pub fn write_gz(path: &Path, text: &str) {
    let write = ttfm::itemdata::DataWrite {
        body: ttfm::itemdata::DataBody::Bytes(text.as_bytes().into()),
        recode: ttfm::itemdata::Recode::Compress,
        permissions_of: None,
    };
    write.create(path).expect("gzip fixture must be writable");
}
