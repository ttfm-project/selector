use std::fs;
use std::path::{Path, PathBuf};

/// An OS-provided new-file template discovered on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OsTemplate {
    pub display_name: String,
    pub filename: String,
    pub path: PathBuf,
}

/// Discover regular, non-hidden template files inside `dir`, sorted by name.
pub fn discover_templates_in(dir: &Path) -> Vec<OsTemplate> {
    // Missing or unreadable template directories simply yield no entries.
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries {
        // Skip unreadable individual entries without failing discovery.
        let Ok(entry) = entry else {
            continue;
        };
        let path = entry.path();
        // Skip entries whose metadata cannot be read or that are not files.
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let Some(filename) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if filename.is_empty() || filename.starts_with('.') {
            continue;
        }
        out.push(OsTemplate {
            display_name: filename.to_string(),
            filename: filename.to_string(),
            path,
        });
    }
    out.sort_by(|a, b| {
        a.filename
            .to_ascii_lowercase()
            .cmp(&b.filename.to_ascii_lowercase())
            .then_with(|| a.filename.cmp(&b.filename))
    });
    out
}

/// Return the platform's default user templates directory when supported.
#[cfg(target_os = "linux")]
pub fn default_templates_dir() -> Option<PathBuf> {
    use relm4::gtk::glib;

    if let Some(dir) = glib::user_special_dir(glib::UserDirectory::Templates) {
        return Some(dir);
    }
    std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Templates"))
}

/// Return the platform's default user templates directory when supported.
#[cfg(not(target_os = "linux"))]
pub fn default_templates_dir() -> Option<PathBuf> {
    None
}

/// Discover OS templates from `override_dir` or the platform default folder.
pub fn discover_os_templates(override_dir: Option<&Path>) -> Vec<OsTemplate> {
    let dir = override_dir
        .map(Path::to_path_buf)
        .or_else(default_templates_dir);
    let Some(dir) = dir else {
        return Vec::new();
    };
    discover_templates_in(&dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempHome;

    #[test]
    fn discover_templates_in_filters_hidden_and_dirs_and_sorts_case_insensitively(
    ) {
        let dir = TempHome::new("tpl-unit");
        fs::write(dir.join("zebra.txt"), "z").unwrap();
        fs::write(dir.join("Alpha.md"), "a").unwrap();
        fs::write(dir.join("beta.csv"), "b").unwrap();
        fs::write(dir.join(".secret"), "h").unwrap();
        fs::create_dir(dir.join("nested")).unwrap();

        let found = discover_templates_in(&dir);
        let names: Vec<&str> =
            found.iter().map(|t| t.filename.as_str()).collect();
        assert_eq!(names, vec!["Alpha.md", "beta.csv", "zebra.txt"]);
        assert_eq!(found[0].display_name, "Alpha.md");
        assert_eq!(found[0].path, dir.join("Alpha.md"));
    }

    #[test]
    fn discover_templates_in_returns_empty_for_missing_dir() {
        let missing = PathBuf::from("/nonexistent-ttfm-templates-dir-xyz");
        assert!(discover_templates_in(&missing).is_empty());
        assert!(discover_os_templates(Some(&missing)).is_empty());
    }
}
