use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use super::temp_home;
use crate::model::history::{HistoryStore, HISTORY_FILE};
use crate::model::query::{QueryBar, STAR_QUERY};

fn numbered(count: usize) -> Vec<String> {
    (0..count).map(|i| format!("name:q{i:02}")).collect()
}

fn write_lines(dir: &Path, lines: &[String]) {
    let text: String = lines.iter().map(|line| line.clone() + "\n").collect();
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
