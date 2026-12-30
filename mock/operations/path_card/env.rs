use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::rc::Rc;
use std::time::UNIX_EPOCH;

use ttfm::types::SType;
use ttfm::Item;

use super::path_parts::{
    format_drv_on_commit, has_windows_drive_prefix, normalize_path,
};
use crate::domain::db::Db;
use crate::domain::tags::{is_dir, item_path, tag_value};

pub trait PathEnv {
    fn has_file(&self, path: &str) -> bool;
    fn has_dir(&self, path: &str) -> bool;
    fn is_taken(&self, path: &str) -> bool {
        self.has_file(path) || self.has_dir(path)
    }
    fn is_outside_index(&self, dir: &str) -> bool;
    fn is_replaced(&self, path: &str) -> bool;
    fn existing_dirs(&self) -> Vec<String>;
    fn drv_candidates(&self) -> Vec<String>;
    fn mark_refreshed(&self, paths: &[String]);
}

fn unescape_mount_path(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let bytes = raw.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 3 < bytes.len() {
            let code = &raw[i + 1..i + 4];
            let decoded = match code {
                "040" => Some(' '),
                "011" => Some('\t'),
                "012" => Some('\n'),
                "134" => Some('\\'),
                _ => None,
            };
            if let Some(ch) = decoded {
                out.push(ch);
                i += 4;
                continue;
            }
        }
        let ch = raw[i..].chars().next().unwrap_or('\0');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn is_pseudo_fs(fs_type: &str, mount_point: &str) -> bool {
    if fs_type == "tmpfs" {
        return mount_point != "/tmp";
    }
    matches!(
        fs_type,
        "proc"
            | "sysfs"
            | "devtmpfs"
            | "devpts"
            | "cgroup"
            | "cgroup2"
            | "pstore"
            | "securityfs"
            | "debugfs"
            | "tracefs"
            | "configfs"
            | "fusectl"
            | "hugetlbfs"
            | "mqueue"
            | "autofs"
            | "rpc_pipefs"
            | "overlay"
            | "squashfs"
            | "nsfs"
            | "efivarfs"
            | "bpf"
            | "ramfs"
    )
}

fn is_system_mount_prefix(mount_point: &str) -> bool {
    const PREFIXES: &[&str] = &[
        "/mnt/wsl",
        "/mnt/wslg",
        "/run",
        "/dev",
        "/proc",
        "/sys",
        "/boot",
        "/etc",
        "/usr",
        "/lib",
        "/var",
        "/snap",
    ];
    PREFIXES
        .iter()
        .any(|p| mount_point == *p || mount_point.starts_with(&format!("{p}/")))
}

/// Parse `/proc/self/mountinfo` into normalized user-facing drive roots.
pub fn parse_linux_mountinfo(content: &str) -> Vec<String> {
    let mut mounts: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for line in content.lines() {
        let Some((left, right)) = line.split_once(" - ") else {
            continue;
        };
        let fields: Vec<&str> = left.split_whitespace().collect();
        let Some(raw_mp) = fields.get(4) else {
            continue;
        };
        let Some(fs_type) = right.split_whitespace().next() else {
            continue;
        };
        let mp = unescape_mount_path(raw_mp);
        if !mp.starts_with('/') {
            continue;
        }
        if mp != "/" && fields.get(3).copied() != Some("/") {
            continue;
        }
        if mp != "/" && is_pseudo_fs(fs_type, &mp) {
            continue;
        }
        if mp != "/" && is_system_mount_prefix(&mp) {
            continue;
        }
        let formatted = format_drv_on_commit(&mp, false);
        let norm = normalize_path(&formatted);
        if seen.insert(norm) {
            mounts.push(formatted);
        }
    }
    let root = "/".to_string();
    if seen.insert(normalize_path(&root)) {
        mounts.push(root);
    }
    mounts.sort();
    mounts
}

fn detect_real_mounts(
    sources: &[Item],
    extra_dest: Option<&Path>,
) -> Vec<String> {
    #[cfg(target_os = "linux")]
    let mut mounts = {
        // Fall back to "/" when mountinfo cannot be read.
        let content =
            std::fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
        parse_linux_mountinfo(&content)
    };
    #[cfg(not(target_os = "linux"))]
    let mut mounts = vec!["/".to_string()];

    let mut add_if_prefix = |p: &Path| {
        let text = p.to_string_lossy();
        if has_windows_drive_prefix(text.trim()) {
            let drv = format_drv_on_commit(&text.trim()[..2], true);
            if !mounts.contains(&drv) {
                mounts.push(drv);
            }
        }
    };
    for item in sources {
        if let Some(p) = item_path(item) {
            add_if_prefix(&p);
        }
    }
    if let Some(dest) = extra_dest {
        add_if_prefix(dest);
    }
    mounts.sort();
    mounts.dedup();
    mounts
}

fn item_is_externally_replaced(item: &Item, path: &Path) -> bool {
    if tag_value(item, SType::Itemfile).is_some_and(|v| !v.is_empty()) {
        return false;
    }
    if is_dir(item) {
        return false;
    }
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if let Some(raw_size) = tag_value(item, SType::Size) {
        if let Ok(stored_size) = raw_size.parse::<u64>() {
            if stored_size != meta.len() {
                return true;
            }
        }
    }
    if let Some(raw_mtime) = tag_value(item, SType::Mtime) {
        if let Ok(stored_mtime) = raw_mtime.parse::<i64>() {
            if let Ok(modified) = meta.modified() {
                if let Ok(dur) = modified.duration_since(UNIX_EPOCH) {
                    let disk_secs = dur.as_secs() as i64;
                    if (disk_secs - stored_mtime).abs() > 1 {
                        return true;
                    }
                }
            }
        }
    }
    false
}

pub struct RealPathEnv {
    db: Rc<Db>,
    dirs: Vec<String>,
    drvs: Vec<String>,
    replaced: RefCell<HashSet<String>>,
    outside_cache: RefCell<HashMap<String, bool>>,
}

impl RealPathEnv {
    pub fn from_db(
        db: &Rc<Db>,
        sources: &[Item],
        extra_dest: Option<&Path>,
    ) -> Rc<Self> {
        let mut dir_set: HashSet<String> = HashSet::new();
        let mut dirs: Vec<String> = Vec::new();
        let mut push_dir = |raw: String| {
            let norm = normalize_path(&raw);
            if !norm.is_empty() && dir_set.insert(norm) {
                dirs.push(raw);
            }
        };
        let drvs = detect_real_mounts(sources, extra_dest);
        for d in &drvs {
            push_dir(d.clone());
        }
        for p in db.indexed_dirs() {
            push_dir(p.to_string_lossy().to_string());
        }
        if let Some(dest) = extra_dest {
            push_dir(dest.to_string_lossy().to_string());
        }
        dirs.sort();

        let mut replaced = HashSet::new();
        for item in sources {
            let Some(p) = item_path(item) else {
                continue;
            };
            if item_is_externally_replaced(item, &p) {
                replaced.insert(normalize_path(&p.to_string_lossy()));
            }
        }

        Rc::new(Self {
            db: Rc::clone(db),
            dirs,
            drvs,
            replaced: RefCell::new(replaced),
            outside_cache: RefCell::new(HashMap::new()),
        })
    }
}

impl PathEnv for RealPathEnv {
    fn has_file(&self, path: &str) -> bool {
        let p = Path::new(path.trim());
        p.is_file() || p.symlink_metadata().is_ok_and(|m| m.is_symlink())
    }

    fn has_dir(&self, path: &str) -> bool {
        Path::new(path.trim()).is_dir()
    }

    fn is_outside_index(&self, dir: &str) -> bool {
        let norm = normalize_path(dir);
        if norm.is_empty() {
            return false;
        }
        if let Some(&cached) = self.outside_cache.borrow().get(&norm) {
            return cached;
        }
        let outside = !self.db.is_dir_indexed(Path::new(dir.trim()));
        self.outside_cache.borrow_mut().insert(norm, outside);
        outside
    }

    fn is_replaced(&self, path: &str) -> bool {
        self.replaced.borrow().contains(&normalize_path(path))
    }

    fn existing_dirs(&self) -> Vec<String> {
        self.dirs.clone()
    }

    fn drv_candidates(&self) -> Vec<String> {
        self.drvs.clone()
    }

    fn mark_refreshed(&self, paths: &[String]) {
        let mut rep = self.replaced.borrow_mut();
        for p in paths {
            rep.remove(&normalize_path(p));
        }
        self.outside_cache.borrow_mut().clear();
    }
}

#[cfg(test)]
#[derive(Clone, Debug, Default)]
pub(crate) struct MockPathEnv {
    files_norm: RefCell<HashSet<String>>,
    dirs: RefCell<Vec<String>>,
    dirs_norm: RefCell<HashSet<String>>,
    outside_norm: RefCell<HashSet<String>>,
    replaced_norm: RefCell<HashSet<String>>,
    drvs: Vec<String>,
}

#[cfg(test)]
impl MockPathEnv {
    pub(crate) fn new(
        files: &[&str],
        dirs: &[&str],
        outside: &[&str],
        replaced: &[&str],
        drvs: &[&str],
    ) -> Rc<Self> {
        Rc::new(Self {
            files_norm: RefCell::new(
                files.iter().map(|p| normalize_path(p)).collect(),
            ),
            dirs: RefCell::new(dirs.iter().map(|s| (*s).to_string()).collect()),
            dirs_norm: RefCell::new(
                dirs.iter().map(|p| normalize_path(p)).collect(),
            ),
            outside_norm: RefCell::new(
                outside.iter().map(|p| normalize_path(p)).collect(),
            ),
            replaced_norm: RefCell::new(
                replaced.iter().map(|p| normalize_path(p)).collect(),
            ),
            drvs: drvs.iter().map(|s| (*s).to_string()).collect(),
        })
    }
}

#[cfg(test)]
impl PathEnv for MockPathEnv {
    fn has_file(&self, path: &str) -> bool {
        self.files_norm.borrow().contains(&normalize_path(path))
    }

    fn has_dir(&self, path: &str) -> bool {
        self.dirs_norm.borrow().contains(&normalize_path(path))
    }

    fn is_outside_index(&self, dir: &str) -> bool {
        self.outside_norm.borrow().contains(&normalize_path(dir))
    }

    fn is_replaced(&self, path: &str) -> bool {
        self.replaced_norm.borrow().contains(&normalize_path(path))
    }

    fn existing_dirs(&self) -> Vec<String> {
        self.dirs.borrow().clone()
    }

    fn drv_candidates(&self) -> Vec<String> {
        self.drvs.clone()
    }

    fn mark_refreshed(&self, paths: &[String]) {
        let mut rep = self.replaced_norm.borrow_mut();
        for p in paths {
            rep.remove(&normalize_path(p));
        }
    }
}
