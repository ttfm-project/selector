use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use ttfm::types::ItemId;

pub const DRAFTS_SUBDIR: &str = "selector/drafts";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DraftEntry {
    pub item_id: String,
    pub base_hash: u64,
    pub text: String,
    pub fingerprint: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct SerializedDraft {
    item_id: String,
    base_hash_hex: String,
    text: String,
    #[serde(default)]
    fingerprint: Option<String>,
}

/// Deterministic 64-bit FNV-1a hash of UTF-8 text content.
pub fn content_hash(text: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// Return a filesystem-safe draft filename unique to `id`.
pub fn draft_filename(id: ItemId) -> String {
    let raw = id.to_string();
    let safe: String = raw
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '_' })
        .collect();
    format!("{safe}.toml")
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DraftStore {
    dir: Option<PathBuf>,
}

impl DraftStore {
    pub fn new(ttfm_home: PathBuf) -> Self {
        Self {
            dir: Some(ttfm_home.join(DRAFTS_SUBDIR)),
        }
    }

    pub fn detached() -> Self {
        Self { dir: None }
    }

    fn path_for(&self, id: ItemId) -> Option<PathBuf> {
        Some(self.dir.as_ref()?.join(draft_filename(id)))
    }

    #[cfg(test)]
    pub fn has_draft(&self, id: ItemId) -> bool {
        self.path_for(id).is_some_and(|p| p.is_file())
    }

    pub fn load(&self, id: ItemId) -> Result<Option<DraftEntry>, String> {
        let Some(path) = self.path_for(id) else {
            return Ok(None);
        };
        let text = match fs::read_to_string(&path) {
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
            res => res.map_err(|e| format!("下書きを読めません: {e}"))?,
        };
        let raw: SerializedDraft = toml::from_str(&text)
            .map_err(|e| format!("下書きの形式が不正です: {e}"))?;
        let base_hash = u64::from_str_radix(&raw.base_hash_hex, 16)
            .map_err(|e| format!("下書きハッシュが不正です: {e}"))?;
        Ok(Some(DraftEntry {
            item_id: raw.item_id,
            base_hash,
            text: raw.text,
            fingerprint: raw.fingerprint,
        }))
    }

    pub fn save(
        &self,
        id: ItemId,
        base_hash: u64,
        text: &str,
        fingerprint: Option<&str>,
    ) -> Result<(), String> {
        let Some(path) = self.path_for(id) else {
            return Ok(());
        };
        let Some(parent) = path.parent() else {
            return Ok(());
        };
        fs::create_dir_all(parent)
            .map_err(|e| format!("下書きフォルダを作成できません: {e}"))?;
        let entry = SerializedDraft {
            item_id: id.to_string(),
            base_hash_hex: format!("{base_hash:016x}"),
            text: text.to_string(),
            fingerprint: fingerprint.map(str::to_string),
        };
        let encoded = toml::to_string(&entry)
            .map_err(|e| format!("下書きを書き出せません: {e}"))?;
        let saving = saving_path(&path);
        fs::write(&saving, encoded)
            .map_err(|e| format!("下書きを保存できません: {e}"))?;
        if let Err(err) = fs::rename(&saving, &path) {
            // Best-effort cleanup of temp file before propagating rename error.
            let _ = fs::remove_file(&saving);
            return Err(format!("下書きを保存できません: {err}"));
        }
        Ok(())
    }

    pub fn remove(&self, id: ItemId) -> Result<(), String> {
        let Some(path) = self.path_for(id) else {
            return Ok(());
        };
        match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == ErrorKind::NotFound => Ok(()),
            Err(err) => Err(format!("下書きを削除できません: {err}")),
        }
    }
}

fn saving_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".saving");
    path.with_file_name(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempHome;

    #[test]
    fn content_hash_is_stable_and_sensitive_to_edits() {
        assert_eq!(content_hash("hello"), content_hash("hello"));
        assert_ne!(content_hash("hello"), content_hash("hello!"));
        assert_ne!(content_hash(""), content_hash("a"));
    }

    #[test]
    fn draft_filename_sanitizes_item_id() {
        let id = ItemId::Stored(42);
        let name = draft_filename(id);
        assert!(name.ends_with(".toml"));
        assert!(name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.'));
    }

    #[test]
    fn draft_store_saves_loads_removes_under_selector_drafts() {
        let home = TempHome::new("draft-store");
        let store = DraftStore::new(home.to_path_buf());
        let id = ItemId::Stored(7);
        assert!(!store.has_draft(id));
        assert!(store.load(id).unwrap().is_none());

        store
            .save(id, content_hash("orig"), "edited\nline2", Some("path:/a"))
            .unwrap();
        assert!(home.join(DRAFTS_SUBDIR).join(draft_filename(id)).is_file());
        assert!(store.has_draft(id));
        let loaded = store.load(id).unwrap().unwrap();
        assert_eq!(loaded.base_hash, content_hash("orig"));
        assert_eq!(loaded.text, "edited\nline2");
        assert_eq!(loaded.fingerprint.as_deref(), Some("path:/a"));

        // Legacy TOML without `fingerprint` still loads cleanly.
        let legacy = "item_id = \"User(7)\"\n\
            base_hash_hex = \"000000000000002a\"\n\
            text = \"legacy\"\n";
        fs::write(home.join(DRAFTS_SUBDIR).join(draft_filename(id)), legacy)
            .unwrap();
        let loaded_legacy = store.load(id).unwrap().unwrap();
        assert_eq!(loaded_legacy.fingerprint, None);
        assert_eq!(loaded_legacy.text, "legacy");

        store.remove(id).unwrap();
        assert!(!store.has_draft(id));
        store.remove(id).unwrap();

        let detached = DraftStore::detached();
        detached.save(id, 1, "ignored", None).unwrap();
        assert!(detached.load(id).unwrap().is_none());
    }
}

/// Compute a stable fingerprint identifying the item's backing path or kind.
pub fn item_draft_fingerprint(item: &ttfm::Item) -> String {
    if let Some(path) = crate::domain::tags::item_path(item) {
        let canon = std::fs::canonicalize(&path).unwrap_or(path);
        return format!("path:{}", canon.display());
    }
    format!("item_kind:{:?}", item.item_kind)
}

/// Return true if a stored draft matches the item's fingerprint or hash.
pub fn draft_matches_item(draft: &DraftEntry, fp: &str, saved: &str) -> bool {
    draft.fingerprint.as_deref().is_none_or(|saved_fp| {
        saved_fp == fp || draft.base_hash == content_hash(saved)
    })
}
