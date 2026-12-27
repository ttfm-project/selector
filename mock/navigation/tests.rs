fn temp_home(tag: &str) -> crate::test_support::TempHome {
    crate::test_support::TempHome::new(tag)
}

mod favorites_store_tests {
    use std::fs;
    use std::path::Path;

    use super::super::favorites::{
        FavoriteIcon, FavoritesStore, PinSetIcon, DEFAULT_PIN_SET_ICON,
        DEFAULT_PIN_SET_NAME, FAVORITES_FILE,
    };
    use super::temp_home;
    use crate::domain::identicon::Identicon;
    use crate::query_bar::STAR_QUERY;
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
        let auto_sel =
            FavoriteIcon::Auto(Identicon::for_query("project:selector"));
        let auto_todo = FavoriteIcon::Auto(Identicon::for_query("status:todo"));
        let auto_other =
            FavoriteIcon::Auto(Identicon::for_query("extension:rs"));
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
}

mod history_store_tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    use super::super::history::{HistoryStore, HISTORY_FILE};
    use super::temp_home;
    use crate::query_bar::{QueryBar, STAR_QUERY};

    fn numbered(count: usize) -> Vec<String> {
        (0..count).map(|i| format!("name:q{i:02}")).collect()
    }

    fn write_lines(dir: &Path, lines: &[String]) {
        let text: String =
            lines.iter().map(|line| line.clone() + "\n").collect();
        fs::write(dir.join(HISTORY_FILE), text).unwrap();
    }

    fn saved(dir: &Path) -> String {
        fs::read_to_string(dir.join(HISTORY_FILE)).unwrap()
    }

    #[test]
    fn startup_reads_tail_and_pages_older_entries_on_demand() {
        let dir = temp_home("hist-tail");
        let lines = numbered(50);
        write_lines(&dir, &lines);
        let mut store = HistoryStore::open_tail(dir.to_path_buf(), 10).unwrap();
        assert_eq!(store.entries(), &lines[40..]);
        assert!(store.has_older());
        assert_eq!(store.from_newest(0), Some(lines[49].as_str()));

        store.ensure_loaded(16).unwrap();
        assert_eq!(store.entries(), &lines[34..]);
        store.ensure_loaded(10).unwrap();
        assert_eq!(store.entries(), &lines[34..]);
        store.ensure_loaded(100).unwrap();
        assert_eq!(store.entries(), &lines[..]);
        assert!(!store.has_older());
        store.ensure_loaded(200).unwrap();
        assert_eq!(store.from_newest(49), Some(lines[0].as_str()));
        assert_eq!(store.from_newest(50), None);

        let long: Vec<String> = (0..5)
            .map(|i| format!("name:{}", i.to_string().repeat(3000)))
            .collect();
        write_lines(&dir, &long);
        let mut store = HistoryStore::open_tail(dir.to_path_buf(), 2).unwrap();
        assert_eq!(store.entries(), &long[3..]);
        store.ensure_loaded(4).unwrap();
        assert_eq!(store.entries(), &long[1..]);

        let none = temp_home("hist-none");
        let store = HistoryStore::open_tail(none.to_path_buf(), 10).unwrap();
        assert!(store.entries().is_empty());
        assert!(!store.has_older());
        assert!(!none.join(HISTORY_FILE).exists());
    }

    #[test]
    fn commit_skips_consecutive_duplicate_and_appends() {
        let dir = temp_home("hist-append");
        let mut store = HistoryStore::open_tail(dir.to_path_buf(), 10).unwrap();
        assert_eq!(store.append("a:1").unwrap(), 0);
        assert_eq!(store.append("b:2").unwrap(), 1);
        assert_eq!(store.append("b:2").unwrap(), 1);
        assert_eq!(store.append("c:3").unwrap(), 2);
        assert_eq!(store.append("a:1").unwrap(), 2);
        assert_eq!(store.entries(), ["b:2", "c:3", "a:1"]);
        assert_eq!(saved(&dir), "a:1\nb:2\nc:3\na:1\n");

        let mut tail = HistoryStore::open_tail(dir.to_path_buf(), 1).unwrap();
        assert_eq!(tail.entries(), ["a:1"]);
        assert_eq!(tail.append("d:4").unwrap(), 1);
        assert_eq!(tail.entries(), ["a:1", "d:4"]);
        assert_eq!(saved(&dir), "a:1\nb:2\nc:3\na:1\nd:4\n");
        tail.ensure_loaded(10).unwrap();
        assert_eq!(tail.entries(), ["b:2", "c:3", "a:1", "d:4"]);
        assert!(!tail.has_older());

        fs::write(dir.join(HISTORY_FILE), "a:1\nb:2").unwrap();
        let mut open = HistoryStore::open_tail(dir.to_path_buf(), 10).unwrap();
        assert_eq!(open.entries(), ["a:1", "b:2"]);
        assert_eq!(open.append("c:3").unwrap(), 2);
        assert_eq!(saved(&dir), "a:1\nb:2\nc:3\n");

        let mut memory = HistoryStore::in_memory("x:1");
        assert_eq!(memory.append("y:2").unwrap(), 1);
        assert_eq!(memory.entries(), ["x:1", "y:2"]);
    }

    #[test]
    fn append_preserves_concurrent_writes_and_recovers_after_truncation() {
        let dir = temp_home("hist-concurrent");
        let path = dir.join(HISTORY_FILE);
        let mut store = HistoryStore::open_tail(dir.to_path_buf(), 10).unwrap();
        store.append("a:1").unwrap();

        // Simulate another process appending after `store` recorded end_offset.
        let mut existing = saved(&dir);
        existing.push_str("other:proc");
        fs::write(&path, existing).unwrap();

        store.append("b:2").unwrap();
        assert_eq!(saved(&dir), "a:1\nother:proc\nb:2\n");

        // Simulate external truncation/deletion.
        fs::remove_file(&path).unwrap();
        store.append("c:3").unwrap();
        assert_eq!(saved(&dir), "c:3\n");
    }

    #[test]
    fn query_bar_submit_keeps_query_and_records_warning_on_write_failure() {
        let dir = temp_home("hist-write-fail");
        let store = HistoryStore::open_tail(dir.to_path_buf(), 10).unwrap();
        let mut bar = QueryBar::with_history(store, STAR_QUERY).unwrap();
        let path = dir.join(HISTORY_FILE);
        fs::remove_file(&path).unwrap();
        fs::create_dir_all(&path).unwrap();

        assert!(bar.submit("status:todo").unwrap());
        assert_eq!(bar.committed, "status:todo");
        assert!(bar.take_history_warning().is_some());
        assert!(bar.take_history_warning().is_none());
    }

    #[test]
    fn open_tail_handles_read_only_file_and_sanitizes_newlines() {
        let dir = temp_home("hist-ro");
        let path = dir.join(HISTORY_FILE);
        fs::write(&path, "a:1\nb:2").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();

        let store = HistoryStore::open_tail(dir.to_path_buf(), 10).unwrap();
        assert_eq!(store.entries(), ["a:1", "b:2"]);
        assert_eq!(saved(&dir), "a:1\nb:2");

        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        let mut store = HistoryStore::open_tail(dir.to_path_buf(), 10).unwrap();
        let pos = store.append("c:3\r\n| d:4").unwrap();
        assert_eq!(pos, 2);
        assert_eq!(store.entries(), ["a:1", "b:2", "c:3 | d:4"]);
        assert_eq!(saved(&dir), "a:1\nb:2\nc:3 | d:4\n");
        assert_eq!(store.append("c:3\n| d:4").unwrap(), pos);
    }

    fn to_strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| (*item).to_string()).collect()
    }

    #[test]
    fn open_tail_and_ensure_loaded_skip_older_duplicates_and_set_has_older() {
        let dir = temp_home("hist-dedup");
        write_lines(&dir, &to_strings(&["a:1", "b:2", "a:1", "c:3"]));
        let store = HistoryStore::open_tail(dir.to_path_buf(), 3).unwrap();
        assert_eq!(store.entries(), ["b:2", "a:1", "c:3"]);
        assert!(!store.has_older());

        write_lines(&dir, &to_strings(&["x:0", "a:1", "b:2", "a:1", "c:3"]));
        let mut store = HistoryStore::open_tail(dir.to_path_buf(), 3).unwrap();
        assert_eq!(store.entries(), ["b:2", "a:1", "c:3"]);
        assert!(store.has_older());
        store.ensure_loaded(4).unwrap();
        assert_eq!(store.entries(), ["x:0", "b:2", "a:1", "c:3"]);
        assert!(!store.has_older());

        write_lines(&dir, &to_strings(&["x:0", "a:1", "b:2"]));
        let mut store = HistoryStore::open_tail(dir.to_path_buf(), 2).unwrap();
        assert_eq!(store.entries(), ["a:1", "b:2"]);
        assert!(store.has_older());
        assert_eq!(store.append("x:0").unwrap(), 2);
        assert_eq!(store.entries(), ["a:1", "b:2", "x:0"]);
        store.ensure_loaded(3).unwrap();
        assert_eq!(store.entries(), ["a:1", "b:2", "x:0"]);
        assert!(!store.has_older());

        let long = |ch: char| format!("name:{}", ch.to_string().repeat(3000));
        let (l0, l1, l2) = (long('a'), long('b'), long('c'));
        let lines = vec![l0.clone(), l1.clone(), l0.clone(), l2.clone()];
        write_lines(&dir, &lines);
        let mut store = HistoryStore::open_tail(dir.to_path_buf(), 2).unwrap();
        assert_eq!(store.entries(), &[l0.clone(), l2.clone()]);
        assert!(store.has_older());
        store.ensure_loaded(3).unwrap();
        assert_eq!(store.entries(), &[l1, l0, l2]);
        assert!(!store.has_older());
    }

    #[test]
    fn query_bar_slice_tracks_newest_first_selection_and_scroll() {
        let single = QueryBar::new(STAR_QUERY);
        assert!(!single.history_slice().has_older);

        let dir = temp_home("hist-slice");
        write_lines(&dir, &numbered(25));
        let history = HistoryStore::open_tail(dir.to_path_buf(), 32).unwrap();
        let mut bar = QueryBar::with_history(history, "").unwrap();
        assert_eq!(bar.committed, STAR_QUERY);
        let slice = bar.history_slice();
        assert_eq!((slice.base_age, slice.scroll_age), (0, 0));
        assert_eq!(slice.total_loaded, 26);
        assert_eq!(slice.entries.len(), 26);
        assert!(!slice.has_older);
        assert_eq!(slice.entries[0].query, STAR_QUERY);
        assert!(slice.entries[0].current);
        assert_eq!(slice.entries[1].query, "name:q24");
        assert_eq!(slice.entries[25].query, "name:q00");

        assert!(bar.select_history(3).unwrap());
        assert_eq!(bar.committed, "name:q22");
        let slice = bar.history_slice();
        assert_eq!(slice.scroll_age, 0);
        assert!(!slice.entries[0].current);
        assert!(slice.entries[3].current);
        assert_eq!(slice.entries[3].query, "name:q22");
        assert!(!bar.select_history(99).unwrap());
        assert_eq!(bar.committed, "name:q22");

        bar.scroll_history(2, 5).unwrap();
        assert_eq!(bar.history_slice().scroll_age, 2);
        bar.scroll_history(30, 5).unwrap();
        assert_eq!(bar.history_slice().scroll_age, 21);
        let tail = bar.history_slice();
        assert!(!tail.has_older);
        let oldest = tail.entries.last().unwrap();
        assert_eq!((oldest.age, oldest.query.as_str()), (25, "name:q00"));
        bar.scroll_history(-30, 5).unwrap();
        assert_eq!(bar.history_slice().scroll_age, 0);

        assert!(bar.submit("name:q99").unwrap());
        let slice = bar.history_slice();
        assert_eq!(slice.scroll_age, 0);
        assert_eq!(slice.entries[0].query, "name:q99");
        assert!(slice.entries[0].current);
        assert_eq!(slice.entries[1].query, STAR_QUERY);
        assert!(saved(&dir).ends_with("*:*\nname:q99\n"));

        bar.set_draft("name:q");
        let slice = bar.history_slice();
        assert_eq!(slice.entries[0].text, "name:q");
        assert_eq!(slice.entries[0].query, "name:q99");
        assert_eq!(bar.committed, "name:q99");

        let small = HistoryStore::open_tail(dir.to_path_buf(), 2).unwrap();
        let mut bar = QueryBar::with_history(small, "name:q05").unwrap();
        assert_eq!(bar.committed, "name:q05");
        let partial = bar.history_slice();
        assert_eq!(partial.total_loaded, 19);
        assert!(partial.has_older);
        bar.scroll_history(21, 5).unwrap();
        let almost = bar.history_slice();
        assert_eq!((almost.scroll_age, almost.total_loaded), (21, 26));
        assert!(almost.has_older);
        assert!(bar.select_history(26).unwrap());
        assert_eq!(bar.committed, "name:q00");
        let full = bar.history_slice();
        assert!(!full.has_older);
        let oldest = full.entries.last().unwrap();
        assert_eq!((oldest.age, oldest.query.as_str()), (26, "name:q00"));
        assert!(!bar.select_history(27).unwrap());

        let memory = HistoryStore::in_memory(STAR_QUERY);
        assert!(QueryBar::with_history(memory, "a:1 |").is_err());
    }

    #[test]
    fn scroll_history_clamps_base_when_visible_rows_expand() {
        let mut bar = QueryBar::new("q:00");
        for i in 1..20 {
            assert!(bar.submit(&format!("q:{i:02}")).unwrap());
        }
        bar.scroll_history(17, 3).unwrap();
        assert_eq!(bar.history_slice().scroll_age, 17);
        bar.scroll_history(-1, 13).unwrap();
        assert_eq!(bar.history_slice().scroll_age, 6);

        let dir = temp_home("hist-expand-scroll");
        write_lines(&dir, &numbered(25));
        let history = HistoryStore::open_tail(dir.to_path_buf(), 2).unwrap();
        let mut disk = QueryBar::with_history(history, "name:q25").unwrap();
        disk.scroll_history(16, 3).unwrap();
        assert_eq!(disk.history_slice().scroll_age, 16);
        assert_eq!(disk.history_slice().total_loaded, 19);
        disk.scroll_history(1, 13).unwrap();
        let slice = disk.history_slice();
        assert_eq!(slice.scroll_age, 7);
        assert_eq!(slice.total_loaded, 20);
    }
}

mod pane_layout_tests {
    use super::super::layout::{
        allocate_for_focus, allocate_rows, allocate_with_split, clamp_scroll,
        drag_directions, drag_split, reveal_offset, separator_peaks,
        DragDirections, PaneAllocation, PaneArea, PaneDemand, PaneSplit,
        PeakInput, PeakState, SplitHandle,
    };

    #[test]
    fn reveal_offset_scrolls_only_as_far_as_needed() {
        assert_eq!(reveal_offset(4, 3, 5), 4);
        assert_eq!(reveal_offset(4, 3, 6), 4);
        assert_eq!(reveal_offset(4, 3, 2), 2);
        assert_eq!(reveal_offset(0, 3, 7), 5);
        assert_eq!(reveal_offset(0, 0, 7), 0);
    }

    fn demand(pinned: usize, fav: usize, history: usize) -> PaneDemand {
        PaneDemand {
            pinned,
            fav,
            history,
        }
    }

    fn alloc(
        pinned_rows: usize,
        fav_rows: usize,
        history_rows: usize,
    ) -> PaneAllocation {
        PaneAllocation {
            pinned_rows,
            fav_rows,
            history_rows,
        }
    }

    #[test]
    fn default_allocation_gives_extra_space_to_history_and_shrinks_by_priority()
    {
        assert_eq!(allocate_rows(40, demand(5, 10, 20)), alloc(5, 10, 25));
        assert_eq!(allocate_rows(30, demand(5, 10, 20)), alloc(5, 10, 15));
        assert_eq!(allocate_rows(29, demand(5, 10, 20)), alloc(5, 10, 14));
        assert_eq!(allocate_rows(20, demand(6, 10, 20)), alloc(6, 10, 4));
        assert_eq!(allocate_rows(19, demand(6, 10, 20)), alloc(6, 10, 3));
        assert_eq!(allocate_rows(20, demand(0, 10, 20)), alloc(0, 10, 10));
        assert_eq!(allocate_rows(40, demand(0, 3, 20)), alloc(0, 3, 37));
        assert_eq!(allocate_rows(40, demand(0, 0, 20)), alloc(0, 1, 39));
        assert_eq!(allocate_rows(15, demand(6, 10, 20)), alloc(6, 6, 3));
        assert_eq!(allocate_rows(10, demand(8, 5, 20)), alloc(6, 1, 3));
        assert_eq!(allocate_rows(10, demand(3, 5, 20)), alloc(3, 4, 3));
        assert_eq!(allocate_rows(10, demand(8, 5, 2)), alloc(7, 1, 2));
        assert_eq!(allocate_rows(3, demand(8, 5, 20)), alloc(1, 1, 1));
        assert_eq!(allocate_rows(0, demand(8, 5, 20)), alloc(0, 1, 1));
    }

    #[test]
    fn custom_split_respects_targets_and_clamps_on_small_budget_or_demand() {
        let needs = demand(8, 8, 12);
        assert!(!PaneSplit::default().is_custom());
        assert_eq!(
            allocate_with_split(20, needs, PaneSplit::default()),
            allocate_rows(20, needs)
        );

        let split = PaneSplit {
            pinned_rows: Some(4),
            fav_rows: Some(6),
        };
        assert!(split.is_custom());
        assert_eq!(allocate_with_split(20, needs, split), alloc(4, 6, 10));
        assert_eq!(allocate_with_split(8, needs, split), alloc(4, 3, 1));
        assert_eq!(allocate_with_split(4, needs, split), alloc(2, 1, 1));
        assert_eq!(
            allocate_with_split(12, demand(0, 8, 12), split),
            alloc(0, 6, 6)
        );
        assert_eq!(
            allocate_with_split(12, demand(8, 2, 12), split),
            alloc(4, 2, 6)
        );
    }

    #[test]
    fn drag_split_moves_middle_and_bottom_boundaries_within_bounds() {
        let needs = demand(8, 5, 12);
        let start = alloc(4, 3, 8);

        let mid_down = drag_split(start, 15, needs, SplitHandle::Middle, 2);
        assert_eq!(allocate_with_split(15, needs, mid_down), alloc(6, 1, 8));

        let mid_push = drag_split(start, 15, needs, SplitHandle::Middle, 4);
        assert_eq!(allocate_with_split(15, needs, mid_push), alloc(8, 1, 6));

        let mid_up = drag_split(start, 15, needs, SplitHandle::Middle, -3);
        assert_eq!(allocate_with_split(15, needs, mid_up), alloc(1, 5, 9));

        let empty_pin = alloc(0, 5, 10);
        let mid_noop =
            drag_split(empty_pin, 15, demand(0, 8, 12), SplitHandle::Middle, 2);
        assert_eq!(
            allocate_with_split(15, demand(0, 8, 12), mid_noop),
            empty_pin
        );

        let bot_down = drag_split(start, 15, needs, SplitHandle::Bottom, 5);
        assert_eq!(allocate_with_split(15, needs, bot_down), alloc(4, 5, 6));

        let bot_up = drag_split(start, 15, needs, SplitHandle::Bottom, -2);
        assert_eq!(allocate_with_split(15, needs, bot_up), alloc(4, 1, 10));

        let bot_push = drag_split(start, 15, needs, SplitHandle::Bottom, -4);
        assert_eq!(allocate_with_split(15, needs, bot_push), alloc(2, 1, 12));
    }

    fn dirs(up: bool, down: bool) -> DragDirections {
        DragDirections { up, down }
    }

    #[test]
    fn drag_directions_reports_movable_vertical_sides() {
        let needs = demand(8, 5, 12);
        let mid_both =
            drag_directions(alloc(4, 3, 8), 15, needs, SplitHandle::Middle);
        assert_eq!(mid_both, dirs(true, true));
        let mid_down =
            drag_directions(alloc(1, 6, 8), 15, needs, SplitHandle::Middle);
        assert_eq!(mid_down, dirs(false, true));
        let mid_up =
            drag_directions(alloc(8, 1, 6), 15, needs, SplitHandle::Middle);
        assert_eq!(mid_up, dirs(true, false));
        let mid_empty = drag_directions(
            alloc(0, 5, 10),
            15,
            demand(0, 8, 12),
            SplitHandle::Middle,
        );
        assert_eq!(mid_empty, dirs(false, false));
        let mid_one = drag_directions(
            alloc(1, 5, 9),
            15,
            demand(1, 8, 12),
            SplitHandle::Middle,
        );
        assert_eq!(mid_one, dirs(false, false));
        let mid_tiny = drag_directions(
            alloc(0, 1, 1),
            2,
            demand(3, 5, 10),
            SplitHandle::Middle,
        );
        assert_eq!(mid_tiny, dirs(false, false));

        let bot_both =
            drag_directions(alloc(4, 3, 8), 15, needs, SplitHandle::Bottom);
        assert_eq!(bot_both, dirs(true, true));
        let bot_up_fav =
            drag_directions(alloc(4, 5, 6), 15, needs, SplitHandle::Bottom);
        assert_eq!(bot_up_fav, dirs(true, false));
        let bot_up_hist =
            drag_directions(alloc(4, 3, 1), 8, needs, SplitHandle::Bottom);
        assert_eq!(bot_up_hist, dirs(true, false));
        let bot_down =
            drag_directions(alloc(1, 1, 13), 15, needs, SplitHandle::Bottom);
        assert_eq!(bot_down, dirs(false, true));
        let bot_push_pin = drag_directions(
            alloc(3, 1, 6),
            10,
            demand(3, 5, 10),
            SplitHandle::Bottom,
        );
        assert_eq!(bot_push_pin, dirs(true, true));
        let bot_fixed = drag_directions(
            alloc(0, 1, 9),
            10,
            demand(0, 1, 12),
            SplitHandle::Bottom,
        );
        assert_eq!(bot_fixed, dirs(false, false));
    }

    #[test]
    fn focus_allocation_expands_from_split_up_to_demand() {
        let split = PaneSplit {
            pinned_rows: Some(4),
            fav_rows: Some(5),
        };
        let needs = demand(15, 20, 20);
        let base = allocate_with_split(15, needs, split);
        assert_eq!(base, alloc(4, 5, 6));
        assert_eq!(allocate_for_focus(15, needs, split, None), base);

        let pin = allocate_for_focus(15, needs, split, Some(PaneArea::Pinned));
        assert_eq!(pin, alloc(13, 1, 1));

        let fav =
            allocate_for_focus(15, needs, split, Some(PaneArea::Favorites));
        assert_eq!(fav, alloc(1, 13, 1));

        let hist =
            allocate_for_focus(15, needs, split, Some(PaneArea::History));
        assert_eq!(hist, alloc(1, 1, 13));

        let fits = demand(2, 3, 4);
        let fits_base = allocate_rows(20, fits);
        for area in [PaneArea::Pinned, PaneArea::Favorites, PaneArea::History] {
            let next =
                allocate_for_focus(20, fits, PaneSplit::default(), Some(area));
            assert_eq!(next, fits_base);
        }

        let no_pin = demand(0, 8, 12);
        let no_pin_base = allocate_rows(10, no_pin);
        let pinned_try = allocate_for_focus(
            10,
            no_pin,
            PaneSplit::default(),
            Some(PaneArea::Pinned),
        );
        assert_eq!(pinned_try, no_pin_base);
        assert_eq!(pinned_try.pinned_rows, 0);
    }

    #[test]
    fn separator_peaks_reflect_hidden_rows_including_history() {
        let none = PeakInput {
            pinned_offset: 0,
            pinned_shown: 3,
            pinned_total: 3,
            fav_offset: 0,
            fav_shown: 5,
            fav_total: 5,
            history_scroll: 0,
            history_shown: 4,
            history_total: 4,
            history_has_older: false,
        };
        assert_eq!(separator_peaks(none), PeakState::default());

        let mid = PeakInput {
            pinned_offset: 0,
            pinned_shown: 3,
            pinned_total: 6,
            fav_offset: 2,
            fav_shown: 5,
            fav_total: 10,
            history_scroll: 1,
            history_shown: 4,
            history_total: 10,
            history_has_older: false,
        };
        let expected = PeakState {
            pinned_above: false,
            pinned_below: true,
            fav_above: true,
            fav_below: true,
            history_above: true,
            history_below: true,
        };
        assert_eq!(separator_peaks(mid), expected);

        let disk = PeakInput {
            pinned_offset: 3,
            pinned_shown: 3,
            pinned_total: 6,
            fav_offset: 5,
            fav_shown: 5,
            fav_total: 10,
            history_scroll: 6,
            history_shown: 4,
            history_total: 10,
            history_has_older: true,
        };
        let peaks = separator_peaks(disk);
        assert!(peaks.pinned_above && !peaks.pinned_below);
        assert!(peaks.fav_above && !peaks.fav_below);
        assert!(peaks.history_above && peaks.history_below);

        let at_end = PeakInput {
            history_has_older: false,
            ..disk
        };
        assert!(!separator_peaks(at_end).history_below);

        assert_eq!(clamp_scroll(9, 3, 6), 3);
        assert_eq!(clamp_scroll(2, 3, 6), 2);
        assert_eq!(clamp_scroll(4, 5, 3), 0);
    }
}

mod left_pane_tests {
    use std::cell::Cell;

    use relm4::gtk;
    use relm4::gtk::prelude::{ButtonExt, Cast, WidgetExt};

    use super::super::favorites::{
        FavoriteIcon, FavoritesStore, PinSetIcon, DEFAULT_PIN_SET_ICON,
        DEFAULT_PIN_SET_NAME,
    };
    use super::super::layout::{
        DragDirections, PaneAllocation, PaneArea, SplitHandle,
    };
    use super::super::{
        area_menu, drag_delta_rows, fixed_chrome_height, header_corners,
        history_rows, paint_header_band, peak_bounds, pin_set_menu,
        pin_set_wheel_delta, snapshot, visible, ActiveDrag, HeaderCornerColor,
        HeaderCorners, HistoryRow, PinSetSummary,
    };
    use crate::app::Msg;
    use crate::domain::db::Db;
    use crate::domain::identicon::Identicon;
    use crate::kit::history_scale::HistoryTick;
    use crate::kit::overlay::Panel;
    use crate::kit::UiShell;
    use crate::navigation::history::HistoryStore;
    use crate::query_bar::{QueryBar, STAR_QUERY};

    #[test]
    fn snapshot_splits_pinned_favorites_and_history() {
        let mut store = FavoritesStore::detached();
        store.add("project:selector", None).unwrap();
        store.add("status:todo", Some(0)).unwrap();
        store.add("extension:rs", None).unwrap();
        store.set_query_symbol("extension:rs", "♪").unwrap();
        store.set_query_symbol("status:done", "★").unwrap();
        store.set_name(0, "Selector").unwrap();
        let history = HistoryStore::in_memory("status:done");
        let mut query = QueryBar::with_history(history, "").unwrap();
        assert!(query.submit("status:todo").unwrap());
        let has_icon = |_: &str| false;
        let shot = snapshot(&store, &query, &has_icon);

        assert!(shot.home.empty && !shot.home.active);
        assert_eq!(shot.home.query, STAR_QUERY);
        let pinned: Vec<usize> =
            shot.pinned.iter().map(|r| r.fav_index).collect();
        assert_eq!(pinned, [1]);
        assert!(shot.pinned[0].active && shot.pinned[0].pinned);
        assert_eq!(shot.favorites[0].label, "Selector");
        assert_eq!(
            shot.favorites[0].icon,
            FavoriteIcon::Auto(Identicon::for_query("project:selector"))
        );
        let symbol = FavoriteIcon::Symbol("♪".to_string());
        assert_eq!(shot.favorites[1].icon, symbol);
        assert_eq!(shot.favorites[1].symbol.as_deref(), Some("♪"));

        assert_eq!(shot.history.len(), 3);
        let cur = &shot.history[0];
        assert!(cur.current && cur.registered && cur.pinned);
        assert_eq!(cur.query, "status:todo");
        assert_eq!(shot.history[1].query, STAR_QUERY);
        assert_eq!(shot.history[2].query, "status:done");
        assert!(!shot.history[2].registered);
        assert_eq!(shot.history[2].icon, FavoriteIcon::Symbol("★".into()));
        assert_eq!(shot.history[2].symbol.as_deref(), Some("★"));
        assert!(!shot.history_has_older);
        let ticks: Vec<_> = shot.history.iter().map(|row| row.tick).collect();
        assert_eq!(
            ticks,
            [Some(HistoryTick::Medium), None, Some(HistoryTick::Minor)]
        );
    }

    #[test]
    fn visible_clamps_the_offset_and_keeps_area_slots() {
        let mut store = FavoritesStore::detached();
        for query in ["a:1", "b:2", "c:3", "d:4"] {
            store.add(query, None).unwrap();
        }
        let query = QueryBar::new(STAR_QUERY);
        let has_icon = |_: &str| false;
        let rows = snapshot(&store, &query, &has_icon).favorites;
        let offset = Cell::new(9);
        let shown = visible(&offset, 3, &rows);
        assert_eq!(offset.get(), 1);
        let slots: Vec<usize> = shown.iter().map(|(slot, _)| *slot).collect();
        assert_eq!(slots, [1, 2, 3]);
        assert_eq!(shown[0].1.query, "b:2");
        assert!(visible(&Cell::new(0), 0, &rows).is_empty());
    }

    fn rows_shape(rows: &[HistoryRow]) -> (Vec<&str>, Vec<bool>, Vec<bool>) {
        let queries = rows.iter().map(|r| r.query.as_str()).collect();
        let current = rows.iter().map(|r| r.current).collect();
        let enabled = rows.iter().map(|r| r.enabled).collect();
        (queries, current, enabled)
    }

    fn rows_ticks(rows: &[HistoryRow]) -> Vec<Option<HistoryTick>> {
        rows.iter().map(|row| row.tick).collect()
    }

    #[test]
    fn history_rows_lists_newest_first_with_scroll_and_pads_bottom() {
        let mut store = FavoritesStore::detached();
        store.add("a:1", None).unwrap();
        store.set_query_symbol("a:1", "♪").unwrap();
        let has_icon = |_: &str| false;
        let alloc = PaneAllocation {
            pinned_rows: 0,
            fav_rows: 1,
            history_rows: 7,
        };

        let mut query = QueryBar::new(STAR_QUERY);
        let single = history_rows(&snapshot(&store, &query, &has_icon), &alloc);
        assert_eq!(
            rows_ticks(&single),
            [
                Some(HistoryTick::Medium),
                None,
                None,
                None,
                None,
                None,
                None
            ]
        );

        assert!(query.submit("a:1").unwrap());
        let rows = history_rows(&snapshot(&store, &query, &has_icon), &alloc);
        assert_eq!(rows.len(), 7);
        assert_eq!(
            rows_shape(&rows),
            (
                vec!["a:1", STAR_QUERY, "", "", "", "", ""],
                vec![true, false, false, false, false, false, false],
                vec![true, true, false, false, false, false, false],
            )
        );
        assert_eq!(
            rows_ticks(&rows),
            [
                Some(HistoryTick::Medium),
                None,
                None,
                None,
                None,
                None,
                None
            ]
        );
        assert_eq!(rows[0].icon, FavoriteIcon::Symbol("♪".to_string()));
        assert!(rows[0].registered);

        let mut query = QueryBar::new("q:0");
        for i in 1..=10 {
            assert!(query.submit(&format!("q:{i}")).unwrap());
        }
        assert!(query.select_history(3).unwrap());
        let narrow = PaneAllocation {
            pinned_rows: 0,
            fav_rows: 1,
            history_rows: 5,
        };
        let rows = history_rows(&snapshot(&store, &query, &has_icon), &narrow);
        assert_eq!(
            rows_shape(&rows),
            (
                vec!["q:10", "q:9", "q:8", "q:7", "q:6"],
                vec![false, false, false, true, false],
                vec![true; 5],
            )
        );
        assert_eq!(
            rows_ticks(&rows),
            [
                Some(HistoryTick::Medium),
                None,
                Some(HistoryTick::Minor),
                None,
                Some(HistoryTick::Medium),
            ]
        );

        query.scroll_history(2, 5).unwrap();
        let rows = history_rows(&snapshot(&store, &query, &has_icon), &narrow);
        assert_eq!(
            rows_shape(&rows),
            (
                vec!["q:8", "q:7", "q:6", "q:5", "q:4"],
                vec![false, true, false, false, false],
                vec![true; 5],
            )
        );
        assert_eq!(
            rows_ticks(&rows),
            [
                Some(HistoryTick::Minor),
                None,
                Some(HistoryTick::Medium),
                None,
                Some(HistoryTick::Minor),
            ]
        );

        query.scroll_history(4, 5).unwrap();
        let rows = history_rows(&snapshot(&store, &query, &has_icon), &narrow);
        assert_eq!(
            rows_shape(&rows),
            (
                vec!["q:4", "q:3", "q:2", "q:1", "q:0"],
                vec![false; 5],
                vec![true; 5],
            )
        );
        assert_eq!(
            rows_ticks(&rows),
            [
                Some(HistoryTick::Minor),
                None,
                Some(HistoryTick::Medium),
                None,
                Some(HistoryTick::Minor),
            ]
        );
    }

    #[test]
    fn drag_delta_rows_snaps_to_row_height() {
        assert_eq!(drag_delta_rows(0.0), 0);
        assert_eq!(drag_delta_rows(15.0), 0);
        assert_eq!(drag_delta_rows(16.0), 1);
        assert_eq!(drag_delta_rows(32.0), 1);
        assert_eq!(drag_delta_rows(-15.0), 0);
        assert_eq!(drag_delta_rows(-16.0), -1);
        assert_eq!(drag_delta_rows(-32.0), -1);
        assert_eq!(drag_delta_rows(48.0), 2);
        assert_eq!(drag_delta_rows(-48.0), -2);
        assert_eq!(drag_delta_rows(f64::NAN), 0);
    }

    fn menu_labels(menu: &gtk::Box) -> Vec<(String, bool)> {
        let mut items = Vec::new();
        let mut child = menu.first_child();
        while let Some(node) = child {
            if let Some(btn) = node.downcast_ref::<gtk::Button>() {
                let text = btn.label().unwrap_or_default().to_string();
                items.push((text, btn.is_sensitive()));
            }
            child = node.next_sibling();
        }
        items
    }

    fn run_area_menu_cases() {
        let _db = Db::shared_samples();
        let (tx, _rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let shell = UiShell {
            tx,
            panel: Panel::new(&overlay),
        };

        let pin = area_menu(&shell, PaneArea::Pinned, None, true, false);
        let exp = vec![
            ("ピン留めを広げる".to_string(), true),
            ("配分をリセット".to_string(), false),
        ];
        assert_eq!(menu_labels(&pin), exp);

        let pin_empty = area_menu(&shell, PaneArea::Pinned, None, false, false);
        assert!(!menu_labels(&pin_empty)[0].1);

        let fav = area_menu(&shell, PaneArea::Favorites, None, true, false);
        assert_eq!(menu_labels(&fav)[0].0, "お気に入りを広げる");

        let hist = area_menu(&shell, PaneArea::History, None, true, false);
        assert_eq!(menu_labels(&hist)[0].0, "履歴を広げる");

        let back = Some(PaneArea::History);
        let focused = area_menu(&shell, PaneArea::History, back, true, true);
        let exp = vec![
            ("元の高さに戻す".to_string(), true),
            ("配分をリセット".to_string(), true),
        ];
        assert_eq!(menu_labels(&focused), exp);
    }

    #[test]
    fn area_menu_reflects_focus_empty_and_custom_split() {
        crate::on_gtk_thread(run_area_menu_cases);
    }

    #[test]
    fn fixed_chrome_height_tracks_unified_boundaries_and_headers() {
        assert_eq!(fixed_chrome_height(false), 80);
        assert_eq!(fixed_chrome_height(true), 155);
    }

    #[test]
    fn peak_bounds_anchors_upper_and_lower_to_fixed_bands() {
        assert_eq!(peak_bounds(48, 46, true), (4, 0, 40, 10));
        assert_eq!(peak_bounds(48, 46, false), (4, 36, 40, 10));
        assert_eq!(peak_bounds(48, 21, true), (4, 0, 40, 10));
        assert_eq!(peak_bounds(48, 21, false), (4, 11, 40, 10));
        assert_eq!(peak_bounds(240, 36, false), (100, 26, 40, 10));
        assert_eq!(peak_bounds(24, 11, true), (0, 0, 24, 10));
    }

    fn render_band(w: i32, h: i32, corners: HeaderCorners) -> Vec<u8> {
        let fmt = gtk::cairo::Format::ARgb32;
        let mut surface = gtk::cairo::ImageSurface::create(fmt, w, h).unwrap();
        let cr = gtk::cairo::Context::new(&surface).unwrap();
        paint_header_band(&cr, w, h, corners);
        drop(cr);
        surface.flush();
        let bytes = surface.data().unwrap().to_vec();
        bytes
    }

    fn pixel_argb(
        data: &[u8],
        w: usize,
        x: usize,
        y: usize,
    ) -> (u8, u8, u8, u8) {
        let off = (y * w + x) * 4;
        let bytes = [data[off], data[off + 1], data[off + 2], data[off + 3]];
        let val = u32::from_ne_bytes(bytes);
        let a = (val >> 24) as u8;
        let r = (val >> 16) as u8;
        let g = (val >> 8) as u8;
        (a, r, g, val as u8)
    }

    fn is_dark_band(px: (u8, u8, u8, u8)) -> bool {
        (50..=58).contains(&px.0) && px.1 == 0 && px.2 == 0 && px.3 == 0
    }

    fn corners(
        top: HeaderCornerColor,
        bottom: HeaderCornerColor,
    ) -> HeaderCorners {
        HeaderCorners { top, bottom }
    }

    fn expected_px(color: HeaderCornerColor) -> (u8, u8, u8, u8) {
        match color {
            HeaderCornerColor::Cutout => (0, 0, 0, 0),
            HeaderCornerColor::White => (255, 255, 255, 255),
            HeaderCornerColor::Blue => (255, 53, 132, 228),
        }
    }

    fn assert_band_corners(
        data: &[u8],
        top: HeaderCornerColor,
        bottom: HeaderCornerColor,
    ) {
        let top_px = expected_px(top);
        let bot_px = expected_px(bottom);
        for (x, y) in [(1, 1), (46, 1)] {
            let px = pixel_argb(data, 48, x, y);
            assert_eq!(px, top_px);
        }
        for (x, y) in [(1, 22), (46, 22)] {
            let px = pixel_argb(data, 48, x, y);
            assert_eq!(px, bot_px);
        }
        for (x, y) in [(1, 12), (46, 12), (24, 12), (24, 1)] {
            let px = pixel_argb(data, 48, x, y);
            assert!(is_dark_band(px), "at ({x},{y}) got {px:?}");
        }
    }

    #[test]
    fn paint_header_band_paints_top_and_bottom_corner_pairs() {
        let cases = [
            (HeaderCornerColor::Cutout, HeaderCornerColor::Cutout),
            (HeaderCornerColor::White, HeaderCornerColor::White),
            (HeaderCornerColor::Blue, HeaderCornerColor::Blue),
            (HeaderCornerColor::Blue, HeaderCornerColor::Cutout),
            (HeaderCornerColor::Cutout, HeaderCornerColor::Blue),
            (HeaderCornerColor::White, HeaderCornerColor::Blue),
            (HeaderCornerColor::Blue, HeaderCornerColor::White),
        ];
        for (top, bottom) in cases {
            let data = render_band(48, 24, corners(top, bottom));
            assert_band_corners(&data, top, bottom);
        }
    }

    fn drag(handle: SplitHandle, up: bool, down: bool) -> Option<ActiveDrag> {
        let dirs = DragDirections { up, down };
        Some(ActiveDrag { handle, dirs })
    }

    fn assert_corners(
        area: PaneArea,
        focused: Option<PaneArea>,
        active: Option<ActiveDrag>,
        top: HeaderCornerColor,
        bottom: HeaderCornerColor,
    ) {
        let got = header_corners(area, focused, active);
        let want = corners(top, bottom);
        assert_eq!(got, want);
    }

    #[test]
    fn header_corners_overlays_blue_only_on_movable_directions() {
        let pin = PaneArea::Pinned;
        let fav = PaneArea::Favorites;
        let hist = PaneArea::History;
        let cut = HeaderCornerColor::Cutout;
        let white = HeaderCornerColor::White;
        let blue = HeaderCornerColor::Blue;

        assert_corners(pin, None, None, cut, cut);
        let mid_both = drag(SplitHandle::Middle, true, true);
        assert_corners(pin, None, mid_both, cut, cut);
        assert_corners(pin, Some(pin), mid_both, white, white);

        let mid_up = drag(SplitHandle::Middle, true, false);
        let mid_down = drag(SplitHandle::Middle, false, true);
        let mid_none = drag(SplitHandle::Middle, false, false);
        assert_corners(fav, None, mid_up, blue, cut);
        assert_corners(fav, None, mid_down, cut, blue);
        assert_corners(fav, None, mid_both, blue, blue);
        assert_corners(fav, None, mid_none, cut, cut);

        let bot_down = drag(SplitHandle::Bottom, false, true);
        let bot_up = drag(SplitHandle::Bottom, true, false);
        let bot_both = drag(SplitHandle::Bottom, true, true);
        let bot_none = drag(SplitHandle::Bottom, false, false);
        assert_corners(hist, Some(hist), bot_down, white, blue);
        assert_corners(hist, Some(hist), bot_up, blue, white);
        assert_corners(hist, Some(hist), bot_none, white, white);
        assert_corners(hist, Some(hist), bot_both, blue, blue);
        assert_corners(fav, Some(fav), bot_both, white, white);
    }

    #[test]
    fn pin_set_wheel_delta_stops_at_both_ends() {
        assert_eq!(pin_set_wheel_delta(0.0, true, true), None);
        assert_eq!(pin_set_wheel_delta(1.0, false, false), None);
        assert_eq!(pin_set_wheel_delta(-1.0, false, true), None);
        assert_eq!(pin_set_wheel_delta(1.0, false, true), Some(1));
        assert_eq!(pin_set_wheel_delta(-1.0, true, false), Some(-1));
        assert_eq!(pin_set_wheel_delta(1.0, true, false), None);
    }

    #[test]
    fn snapshot_tracks_pin_sets_active_index_and_icons() {
        let mut store = FavoritesStore::detached();
        store.add("a:1", Some(0)).unwrap();
        store.add("b:2", None).unwrap();
        assert_eq!(store.create_pin_set().unwrap(), 1);
        store.pin_at(1, None).unwrap();
        store.set_pin_set_theme_icon(0, "folder-symbolic").unwrap();
        store.set_pin_set_symbol(1, "🔥").unwrap();

        let query = QueryBar::new(STAR_QUERY);
        let has_icon = |name: &str| name == "folder-symbolic";
        let shot = snapshot(&store, &query, &has_icon);
        assert_eq!(shot.active_pin_set, 1);
        assert_eq!(shot.pin_sets.len(), 2);
        assert_eq!(shot.pin_sets[0].name, DEFAULT_PIN_SET_NAME);
        assert_eq!(
            shot.pin_sets[0].icon,
            PinSetIcon::Theme("folder-symbolic".to_string())
        );
        assert!(!shot.pin_sets[0].active);
        assert_eq!(shot.pin_sets[1].icon, PinSetIcon::Symbol("🔥".into()));
        assert!(shot.pin_sets[1].active);
        assert_eq!(shot.pinned.len(), 1);
        assert_eq!(shot.pinned[0].query, "b:2");
        assert_eq!(shot.favorites.len(), 1);
        assert_eq!(shot.favorites[0].query, "a:1");
    }

    fn summary(index: usize, name: &str, active: bool) -> PinSetSummary {
        PinSetSummary {
            index,
            name: name.to_string(),
            icon: PinSetIcon::Theme(DEFAULT_PIN_SET_ICON.to_string()),
            symbol: None,
            active,
        }
    }

    fn run_pin_set_menu_cases() {
        let _db = Db::shared_samples();
        let (tx, _rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let shell = UiShell {
            tx,
            panel: Panel::new(&overlay),
        };
        let single = vec![summary(0, "ピン留め", true)];
        let collapsed = pin_set_menu(&shell, &single, false, true);
        assert_eq!(
            menu_labels(&collapsed),
            vec![
                ("✓ ピン留め".to_string(), false),
                ("新しいセットを作成".to_string(), true),
                ("アイコンを変更".to_string(), true),
                ("このセットを削除".to_string(), false),
            ]
        );

        let multi =
            vec![summary(0, "仕事", true), summary(1, "ピン留め2", false)];
        let expanded = pin_set_menu(&shell, &multi, true, true);
        assert_eq!(
            menu_labels(&expanded),
            vec![
                ("✓ 仕事".to_string(), false),
                ("ピン留め2".to_string(), true),
                ("新しいセットを作成".to_string(), true),
                ("セット名を変更".to_string(), true),
                ("アイコンを変更".to_string(), true),
                ("このセットを削除".to_string(), true),
            ]
        );

        let hidden = pin_set_menu(&shell, &multi, true, false);
        let hidden_labels = menu_labels(&hidden);
        let has_rename =
            hidden_labels.iter().any(|item| item.0 == "セット名を変更");
        let has_set2 = hidden_labels
            == vec![
                ("✓ 仕事".to_string(), false),
                ("ピン留め2".to_string(), true),
                ("新しいセットを作成".to_string(), true),
                ("アイコンを変更".to_string(), true),
                ("このセットを削除".to_string(), true),
            ];
        assert!(!has_rename && has_set2, "{hidden_labels:?}");
    }

    #[test]
    fn pin_set_menu_lists_sets_respects_rename_condition_and_delete_guard() {
        crate::on_gtk_thread(run_pin_set_menu_cases);
    }
}

#[cfg(test)]
mod home_tests {
    use super::super::home::home_candidate_offset_y;
    use super::super::view_model::ROW_HEIGHT;

    #[test]
    fn home_candidate_offset_y_prefers_natural_height_before_layout() {
        assert_eq!(
            home_candidate_offset_y(ROW_HEIGHT, ROW_HEIGHT + 2),
            f64::from(ROW_HEIGHT + 2)
        );
        assert_eq!(
            home_candidate_offset_y(ROW_HEIGHT + 8, ROW_HEIGHT + 2),
            f64::from(ROW_HEIGHT + 8)
        );
        assert_eq!(
            home_candidate_offset_y(0, ROW_HEIGHT - 10),
            f64::from(ROW_HEIGHT)
        );
    }
}
