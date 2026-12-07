use std::fs;
use std::path::Path;

use super::temp_home;
use crate::model::favorites::{
    FavoriteIcon, FavoritesStore, PinSetIcon, DEFAULT_PIN_SET_ICON,
    DEFAULT_PIN_SET_NAME, FAVORITES_FILE,
};
use crate::model::identicon::Identicon;
use crate::model::query::STAR_QUERY;
use crate::test_support::TempHome;

const SAMPLE: &str = r#"home = "status:todo"

[[favorite]]
query = "project:selector"
name = "Selector"
icon = "folder-symbolic"
pin = 2

[[favorite]]
query = "extension:rs"
symbol = "♪"
pin = 1

[[favorite]]
query = "status:done"
"#;

fn store_with(queries: &[&str]) -> (TempHome, FavoritesStore) {
    let dir = temp_home("fav");
    let mut store = FavoritesStore::load(dir.to_path_buf()).unwrap();
    for query in queries {
        store.add(query, None).unwrap();
    }
    (dir, store)
}

fn file_names(dir: &Path) -> Vec<String> {
    fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .map(|name| name.into_string().unwrap())
        .collect()
}

#[test]
fn loads_defaults_when_missing_and_roundtrips_toml_entries() {
    let dir = temp_home("fav-load");
    let store = FavoritesStore::load(dir.to_path_buf()).unwrap();
    assert!(store.is_home_empty());
    assert!(store.entries.is_empty());
    assert!(store.icons.is_empty());
    assert_eq!(store.pin_sets().len(), 1);
    assert_eq!(store.pin_sets()[0].name, DEFAULT_PIN_SET_NAME);
    assert_eq!(store.active_pin_set(), 0);
    assert!(!dir.join(FAVORITES_FILE).exists());

    fs::write(dir.join(FAVORITES_FILE), SAMPLE).unwrap();
    let store = FavoritesStore::load(dir.to_path_buf()).unwrap();
    assert_eq!(store.home_query(), "status:todo");
    assert_eq!(store.entries.len(), 3);
    assert_eq!(store.entries[0].name.as_deref(), Some("Selector"));
    assert_eq!(store.query_symbol("extension:rs"), Some("♪"));
    let sel = store.icon_entry("project:selector").unwrap();
    assert_eq!(sel.icon.as_deref(), Some("folder-symbolic"));
    assert_eq!(store.icons.len(), 2);
    assert!(store.is_pinned("extension:rs"));
    assert!(store.is_pinned("project:selector"));
    assert!(!store.is_pinned("status:done"));
    assert_eq!(store.pinned_indices(), vec![1, 0]);
    assert_eq!(store.unpinned_indices(), vec![2]);

    store.save().unwrap();
    let saved = fs::read_to_string(dir.join(FAVORITES_FILE)).unwrap();
    assert!(saved.starts_with("home = \"status:todo\""), "{saved}");
    assert!(saved.contains("[[query_icon]]"), "{saved}");
    assert!(saved.contains("[[pin_set]]"), "{saved}");
    assert!(!saved.contains("name = \"\""), "{saved}");
    let again = FavoritesStore::load(dir.to_path_buf()).unwrap();
    assert_eq!(again.entries, store.entries);
    assert_eq!(again.icons, store.icons);
    assert_eq!(again.pin_sets, store.pin_sets);
    assert_eq!(again.home, store.home);
    assert_eq!(file_names(&dir), [FAVORITES_FILE]);

    fs::write(dir.join(FAVORITES_FILE), "home = [").unwrap();
    assert!(FavoritesStore::load(dir.to_path_buf()).is_err());
}

#[test]
fn home_empty_normalizes_star_query_and_validates_ttql() {
    let (dir, mut store) = store_with(&[]);
    assert_eq!(store.home_query(), STAR_QUERY);
    assert!(store.matches_home(STAR_QUERY));
    assert!(store.matches_home("  "));

    store.set_home(" project:selector ").unwrap();
    assert_eq!(store.home_query(), "project:selector");
    assert!(!store.is_home_empty());
    assert!(store.matches_home("project:selector"));
    assert!(!store.matches_home(STAR_QUERY));

    assert!(store.set_home("a:1 |").is_err());
    assert_eq!(store.home_query(), "project:selector");
    let again = FavoritesStore::load(dir.to_path_buf()).unwrap();
    assert_eq!(again.home, "project:selector");

    store.set_home(STAR_QUERY).unwrap();
    assert!(store.is_home_empty());
    assert_eq!(store.home, "");
    store.set_home("project:selector").unwrap();
    store.set_home("").unwrap();
    assert!(store.is_home_empty());
    let again = FavoritesStore::load(dir.to_path_buf()).unwrap();
    assert_eq!(again.home, "");
}

#[test]
fn pin_unpin_reorder_and_remove_resequence_indices() {
    let queries = [
        "project:selector",
        "status:todo",
        "extension:rs",
        "status:done",
    ];
    let (dir, mut store) = store_with(&queries);
    assert_eq!(store.registration_index("extension:rs"), Some(2));
    assert!(store.add("project:selector", None).is_err());
    assert!(store.add("a:1 |", None).is_err());
    assert_eq!(store.entries.len(), 4);

    store.pin_at(2, None).unwrap();
    store.pin_at(0, Some(0)).unwrap();
    assert_eq!(store.pinned_indices(), vec![0, 2]);
    store.pin_at(2, Some(0)).unwrap();
    assert_eq!(store.pinned_indices(), vec![2, 0]);
    assert!(store.is_pinned("extension:rs"));
    assert!(store.is_pinned("project:selector"));
    assert_eq!(store.unpinned_indices(), vec![1, 3]);

    store.unpin(2).unwrap();
    assert_eq!(store.pinned_indices(), vec![0]);
    assert!(store.is_pinned("project:selector"));
    assert!(!store.is_pinned("extension:rs"));

    assert_eq!(store.add("album:holiday", Some(0)).unwrap(), 4);
    assert_eq!(store.pinned_indices(), vec![4, 0]);
    store.remove(0).unwrap();
    assert_eq!(store.pinned_indices(), vec![3]);
    assert_eq!(store.registration_index("album:holiday"), Some(3));
    assert!(store.is_pinned("album:holiday"));
    assert!(!store.is_pinned("status:todo"));
    assert!(store.is_registered("status:todo"));

    assert_eq!(store.toggle_current("status:todo").unwrap(), None);
    assert!(!store.is_registered("status:todo"));
    assert_eq!(store.toggle_current(" status:todo ").unwrap(), Some(3));
    assert!(store.remove(99).is_err());
    assert!(store.pin_at(99, None).is_err());
    assert!(store.unpin(99).is_err());

    let again = FavoritesStore::load(dir.to_path_buf()).unwrap();
    assert_eq!(again.entries, store.entries);
    assert_eq!(again.pin_sets, store.pin_sets);
}

#[test]
fn pin_sets_name_sequentially_and_clamp_step_without_wrap() {
    let (dir, mut store) = store_with(&[]);
    assert_eq!(store.next_pin_set_name(), "ピン留め2");
    assert_eq!(store.create_pin_set().unwrap(), 1);
    assert_eq!(store.active_pin_set(), 1);
    assert_eq!(store.pin_sets()[1].name, "ピン留め2");
    assert_eq!(store.create_pin_set().unwrap(), 2);
    assert_eq!(store.active_pin_set(), 2);
    assert_eq!(store.pin_sets()[2].name, "ピン留め3");

    store.rename_pin_set(0, "仕事").unwrap();
    assert_eq!(store.next_pin_set_name(), "ピン留め4");
    assert_eq!(store.delete_pin_set(1).unwrap(), 1);
    assert_eq!(store.next_pin_set_name(), "ピン留め2");

    assert_eq!(store.step_pin_set(1), None);
    assert_eq!(store.step_pin_set(0), None);
    assert_eq!(store.step_pin_set(-1), Some(0));
    assert_eq!(store.step_pin_set(-1), None);
    assert_eq!(store.step_pin_set(1), Some(1));

    assert!(store.select_pin_set(99).is_err());
    assert_eq!(store.clamp_active_pin_set(99), 1);

    let reloaded = FavoritesStore::load(dir.to_path_buf()).unwrap();
    assert_eq!(reloaded.pin_sets, store.pin_sets);
}

#[test]
fn pin_sets_allow_overlap_filter_favorites_and_preserve_on_delete() {
    let (_, mut store) = store_with(&["a:1", "b:2", "c:3", "d:4"]);
    assert_eq!(store.create_pin_set().unwrap(), 1);
    store.select_pin_set(0).unwrap();
    store.pin_at(0, None).unwrap();
    store.pin_at(1, None).unwrap();
    store.select_pin_set(1).unwrap();
    store.pin_at(0, None).unwrap();
    store.pin_at(2, None).unwrap();

    store.select_pin_set(0).unwrap();
    assert_eq!(store.pinned_indices(), vec![0, 1]);
    assert_eq!(store.unpinned_indices(), vec![2, 3]);
    assert!(store.is_pinned("a:1") && !store.is_pinned("c:3"));

    store.select_pin_set(1).unwrap();
    assert_eq!(store.pinned_indices(), vec![0, 2]);
    assert_eq!(store.unpinned_indices(), vec![1, 3]);
    assert!(store.is_pinned("a:1") && store.is_pinned("c:3"));
    assert!(!store.is_pinned("b:2"));

    store.unpin(0).unwrap();
    assert_eq!(store.pinned_indices(), vec![2]);
    store.select_pin_set(0).unwrap();
    assert_eq!(store.pinned_indices(), vec![0, 1]);

    store.select_pin_set(1).unwrap();
    store.pin_at(0, Some(0)).unwrap();
    store.remove(0).unwrap();
    assert_eq!(store.pinned_indices(), vec![1]);
    store.select_pin_set(0).unwrap();
    assert_eq!(store.pinned_indices(), vec![0]);

    assert_eq!(store.create_pin_set().unwrap(), 2);
    store.select_pin_set(1).unwrap();
    assert_eq!(store.delete_pin_set(0).unwrap(), 0);
    assert_eq!(store.delete_pin_set(1).unwrap(), 0);
    assert_eq!(store.entries.len(), 3);
    assert!(store.delete_pin_set(0).is_err());
}

#[test]
fn pin_set_icons_rename_validation_and_toml_sanitization() {
    let dir = temp_home("pin-set-sanitize");
    let raw = r#"
[[favorite]]
query = "status:todo"

[[favorite]]
query = "status:done"

[[pin_set]]
name = "  "
icon = "folder-symbolic"
queries = [" status:done ", "ghost:1", "status:done"]

[[pin_set]]
name = "作業"
symbol = "🔥"
queries = ["status:todo"]
"#;
    fs::write(dir.join(FAVORITES_FILE), raw).unwrap();
    let mut store = FavoritesStore::load(dir.to_path_buf()).unwrap();
    assert_eq!(store.pin_sets().len(), 2);
    assert_eq!(store.pin_sets()[0].name, DEFAULT_PIN_SET_NAME);
    assert_eq!(store.pin_sets()[0].queries, ["status:done"]);
    assert_eq!(store.pin_sets()[1].name, "作業");

    let has_folder = |name: &str| name == "folder-symbolic";
    assert_eq!(
        store.resolve_pin_set_icon(0, has_folder),
        PinSetIcon::Theme("folder-symbolic".into())
    );
    assert_eq!(
        store.resolve_pin_set_icon(0, |_| false),
        PinSetIcon::Theme(DEFAULT_PIN_SET_ICON.into())
    );
    assert_eq!(
        store.resolve_pin_set_icon(1, has_folder),
        PinSetIcon::Symbol("🔥".into())
    );

    store.rename_pin_set(0, "  メイン  ").unwrap();
    assert_eq!(store.pin_sets()[0].name, "メイン");
    assert!(store.rename_pin_set(0, "   ").is_err());
    assert!(store.rename_pin_set(9, "x").is_err());

    store.set_pin_set_symbol(0, " 👨‍👩‍👧x").unwrap();
    assert_eq!(store.pin_set_symbol(0), Some("👨‍👩‍👧"));
    assert_eq!(store.pin_sets()[0].icon, None);
    assert!(store.set_pin_set_symbol(0, "   ").is_err());

    store.clear_pin_set_icon(0).unwrap();
    assert_eq!(
        store.resolve_pin_set_icon(0, has_folder),
        PinSetIcon::Theme(DEFAULT_PIN_SET_ICON.into())
    );
    assert!(store.set_pin_set_theme_icon(9, "folder-symbolic").is_err());
    assert!(store.clear_pin_set_icon(9).is_err());

    let reloaded = FavoritesStore::load(dir.to_path_buf()).unwrap();
    assert_eq!(reloaded.pin_sets, store.pin_sets);
}

#[test]
fn icon_resolution_prefers_theme_then_symbol_then_auto() {
    let (dir, mut store) = store_with(&["project:selector", "status:todo"]);
    let has_icon = |name: &str| name == "folder-symbolic";
    let auto_sel = FavoriteIcon::Auto(Identicon::for_query("project:selector"));
    let auto_todo = FavoriteIcon::Auto(Identicon::for_query("status:todo"));
    let auto_other = FavoriteIcon::Auto(Identicon::for_query("extension:rs"));
    assert_eq!(store.resolve_icon(0, has_icon), auto_sel);
    assert_eq!(
        store.resolve_query_icon("project:selector", has_icon),
        auto_sel
    );
    assert_eq!(
        store.resolve_query_icon("extension:rs", has_icon),
        auto_other
    );

    store.set_query_symbol("project:selector", "♪").unwrap();
    let symbol = FavoriteIcon::Symbol("♪".to_string());
    assert_eq!(store.resolve_icon(0, has_icon), symbol);
    assert_eq!(
        store.resolve_query_icon("project:selector", has_icon),
        symbol
    );

    store.set_query_symbol("extension:rs", "★").unwrap();
    let star = FavoriteIcon::Symbol("★".to_string());
    assert_eq!(store.resolve_query_icon("extension:rs", has_icon), star);
    let added = store.add("extension:rs", None).unwrap();
    assert_eq!(store.resolve_icon(added, has_icon), star);
    store.remove(added).unwrap();
    assert_eq!(store.resolve_query_icon("extension:rs", has_icon), star);
    let reloaded = FavoritesStore::load(dir.to_path_buf()).unwrap();
    assert_eq!(reloaded.resolve_query_icon("extension:rs", has_icon), star);

    store
        .set_query_theme_icon("project:selector", "folder-symbolic")
        .unwrap();
    let theme = FavoriteIcon::Theme("folder-symbolic".to_string());
    assert_eq!(store.resolve_icon(0, has_icon), theme);
    assert_eq!(
        store.resolve_query_icon("project:selector", has_icon),
        theme
    );
    assert_eq!(store.query_symbol("project:selector"), None);

    store
        .set_query_theme_icon("status:todo", "missing-symbolic")
        .unwrap();
    assert_eq!(store.resolve_icon(1, has_icon), auto_todo);

    store.clear_query_icon("project:selector").unwrap();
    assert_eq!(store.resolve_icon(0, has_icon), auto_sel);
    assert!(store.icon_entry("project:selector").is_none());

    store.set_name(0, " 写真 ").unwrap();
    assert_eq!(store.entries[0].name.as_deref(), Some("写真"));
    store.set_name(0, "  ").unwrap();
    assert_eq!(store.entries[0].name, None);
    assert!(store.set_name(9, "x").is_err());

    let again = FavoritesStore::load(dir.to_path_buf()).unwrap();
    assert_eq!(again.entries, store.entries);
    assert_eq!(again.icons, store.icons);
}

#[test]
fn symbol_takes_first_grapheme_and_clears_theme_icon() {
    let (_dir, mut store) = store_with(&["project:selector"]);
    let q = "project:selector";
    store.set_query_theme_icon(q, "folder-symbolic").unwrap();
    store.set_query_symbol(q, "👨‍👩‍👧x").unwrap();
    assert_eq!(store.query_symbol(q), Some("👨‍👩‍👧"));
    assert_eq!(store.icon_entry(q).unwrap().icon, None);

    store.set_query_symbol(q, " か\u{3099}き").unwrap();
    assert_eq!(store.query_symbol(q), Some("か\u{3099}"));
    store.set_query_symbol(q, "3").unwrap();
    assert_eq!(store.query_symbol(q), Some("3"));

    assert!(store.set_query_symbol(q, "   ").is_err());
    assert_eq!(store.query_symbol(q), Some("3"));
    assert!(store.set_query_symbol("a:1 |", "★").is_err());
    assert!(store
        .set_query_theme_icon("a:1 |", "folder-symbolic")
        .is_err());
}

#[test]
fn set_query_symbol_keeps_single_emoji_grapheme_intact() {
    let (dir, mut store) = store_with(&["project:selector"]);
    let q = "project:selector";
    let has_icon = |_: &str| true;
    let cases = [
        ("🚀", "🚀"),
        ("❤️", "❤️"),
        ("🇯🇵", "🇯🇵"),
        ("👩‍💻", "👩‍💻"),
        ("🚀🔥", "🚀"),
    ];
    for (raw, expected) in cases {
        store.set_query_symbol(q, raw).unwrap();
        assert_eq!(store.query_symbol(q), Some(expected));
        assert_eq!(
            store.resolve_query_icon(q, has_icon),
            FavoriteIcon::Symbol(expected.to_string())
        );
    }
    let reloaded = FavoritesStore::load(dir.to_path_buf()).unwrap();
    assert_eq!(reloaded.query_symbol(q), Some("🚀"));
}

#[test]
fn save_failure_rolls_back_in_memory_changes() {
    let dir = temp_home("fav-rollback");
    let mut guarded = FavoritesStore::load(dir.to_path_buf()).unwrap();
    guarded.set_home("status:todo").unwrap();
    guarded.add("project:selector", Some(0)).unwrap();
    guarded.set_name(0, "Sel").unwrap();
    guarded
        .set_query_theme_icon("project:selector", "folder-symbolic")
        .unwrap();
    guarded.create_pin_set().unwrap();
    guarded.select_pin_set(0).unwrap();
    let snap_home = guarded.home.clone();
    let snap_entries = guarded.entries.clone();
    let snap_icons = guarded.icons.clone();
    let snap_sets = guarded.pin_sets.clone();
    let snap_active = guarded.active_pin_set();

    let bad_path = dir.join(FAVORITES_FILE);
    fs::remove_file(&bad_path).unwrap();
    fs::create_dir(&bad_path).unwrap();

    assert!(guarded.set_home("extension:rs").is_err());
    assert_eq!(guarded.home, snap_home);
    assert!(guarded.add("extension:rs", None).is_err());
    assert_eq!(guarded.entries, snap_entries);
    assert!(guarded.remove(0).is_err());
    assert_eq!(guarded.entries, snap_entries);
    assert!(guarded.unpin(0).is_err());
    assert_eq!(guarded.pin_sets, snap_sets);
    assert!(guarded.set_name(0, "Changed").is_err());
    assert_eq!(guarded.entries, snap_entries);
    assert!(guarded.set_query_symbol("project:selector", "★").is_err());
    assert_eq!(guarded.icons, snap_icons);
    assert!(guarded
        .set_query_theme_icon("extension:rs", "folder-symbolic")
        .is_err());
    assert_eq!(guarded.icons, snap_icons);
    assert!(guarded.clear_query_icon("project:selector").is_err());
    assert_eq!(guarded.icons, snap_icons);
    assert!(guarded.pin_at(0, Some(0)).is_err());
    assert_eq!(guarded.pin_sets, snap_sets);
    assert!(guarded.create_pin_set().is_err());
    assert_eq!(guarded.pin_sets, snap_sets);
    assert_eq!(guarded.active_pin_set(), snap_active);
    assert!(guarded.rename_pin_set(0, "Renamed").is_err());
    assert_eq!(guarded.pin_sets, snap_sets);
    assert!(guarded.delete_pin_set(1).is_err());
    assert_eq!(guarded.pin_sets, snap_sets);
    assert!(guarded
        .set_pin_set_theme_icon(0, "folder-symbolic")
        .is_err());
    assert_eq!(guarded.pin_sets, snap_sets);
    assert!(guarded.set_pin_set_symbol(0, "★").is_err());
    assert_eq!(guarded.pin_sets, snap_sets);
    assert!(guarded.clear_pin_set_icon(0).is_err());
    assert_eq!(guarded.pin_sets, snap_sets);
    fs::remove_dir(&bad_path).unwrap();
}
