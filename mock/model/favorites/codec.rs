use std::fs;
use std::io::{self, ErrorKind};
use std::path::Path;

use serde::{Deserialize, Serialize};
use unicode_segmentation::UnicodeSegmentation;

use super::{FavoriteEntry, PinSet, QueryIconEntry, DEFAULT_PIN_SET_NAME};
use crate::model::query::{normalized, validate};

pub const FAVORITES_FILE: &str = "favorites";
const SAVING_FILE: &str = "favorites.saving";

#[derive(Default, Deserialize)]
pub(super) struct RawFavoriteEntry {
    pub(super) query: String,
    #[serde(default)]
    pub(super) name: Option<String>,
    #[serde(default)]
    pub(super) icon: Option<String>,
    #[serde(default)]
    pub(super) symbol: Option<String>,
    #[serde(default)]
    pub(super) pin: Option<usize>,
}

#[derive(Default, Deserialize)]
pub(super) struct RawPinSet {
    #[serde(default)]
    name: String,
    #[serde(default)]
    icon: Option<String>,
    #[serde(default)]
    symbol: Option<String>,
    #[serde(default)]
    queries: Vec<String>,
}

#[derive(Default, Deserialize)]
pub(super) struct RawFavoritesFile {
    #[serde(default)]
    pub(super) home: String,
    #[serde(default)]
    pub(super) favorite: Vec<RawFavoriteEntry>,
    #[serde(default)]
    pub(super) query_icon: Vec<QueryIconEntry>,
    #[serde(default)]
    pub(super) pin_set: Vec<RawPinSet>,
}

#[derive(Serialize)]
struct SavedFavoritesFile<'a> {
    home: &'a str,
    favorite: &'a [FavoriteEntry],
    query_icon: &'a [QueryIconEntry],
    pin_set: &'a [PinSet],
}

fn unreadable(error: io::Error) -> String {
    format!("お気に入りを読めません: {error}")
}

fn malformed(error: toml::de::Error) -> String {
    format!("お気に入りの形式が不正です: {error}")
}

fn unwritable(error: toml::ser::Error) -> String {
    format!("お気に入りを書き出せません: {error}")
}

fn unsaved(error: io::Error) -> String {
    format!("お気に入りを保存できません: {error}")
}

pub(super) fn read_file(path: &Path) -> Result<RawFavoritesFile, String> {
    let text = match fs::read_to_string(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => String::new(),
        read => read.map_err(unreadable)?,
    };
    toml::from_str(&text).map_err(malformed)
}

pub(super) fn write_favorites_file(
    dir: &Path,
    home: &str,
    entries: &[FavoriteEntry],
    icons: &[QueryIconEntry],
    pin_sets: &[PinSet],
) -> Result<(), String> {
    let file = SavedFavoritesFile {
        home,
        favorite: entries,
        query_icon: icons,
        pin_set: pin_sets,
    };
    let text = toml::to_string(&file).map_err(unwritable)?;
    fs::create_dir_all(dir).map_err(unsaved)?;
    let saving = dir.join(SAVING_FILE);
    fs::write(&saving, text).map_err(unsaved)?;
    if let Err(error) = fs::rename(&saving, dir.join(FAVORITES_FILE)) {
        // リネーム失敗時は一時ファイルの削除のみ試み、元のエラーを返す。
        let _ = fs::remove_file(&saving);
        return Err(unsaved(error));
    }
    Ok(())
}

fn push_icon(icons: &mut Vec<QueryIconEntry>, entry: QueryIconEntry) {
    if entry.icon.is_none() && entry.symbol.is_none() {
        return;
    }
    let query = normalized(&entry.query);
    if icons.iter().any(|existing| existing.query == query) {
        return;
    }
    icons.push(QueryIconEntry {
        query: query.to_string(),
        icon: entry.icon,
        symbol: entry.symbol,
    });
}

fn legacy_icon(
    query: &str,
    icon: Option<String>,
    symbol: Option<String>,
) -> QueryIconEntry {
    QueryIconEntry {
        query: query.to_string(),
        icon,
        symbol,
    }
}

fn is_registered_query(entries: &[FavoriteEntry], query: &str) -> bool {
    entries
        .iter()
        .any(|entry| normalized(&entry.query) == query)
}

fn valid_pin_queries(raw: &[String], entries: &[FavoriteEntry]) -> Vec<String> {
    let mut queries = Vec::new();
    for query in raw {
        let query = normalized(query);
        let registered = is_registered_query(entries, query);
        if registered && !queries.iter().any(|seen| seen == query) {
            queries.push(query.to_string());
        }
    }
    queries
}

pub(super) fn next_name_for(sets: &[PinSet]) -> String {
    let mut num = 2usize;
    loop {
        let candidate = format!("{DEFAULT_PIN_SET_NAME}{num}");
        if !sets.iter().any(|set| set.name == candidate) {
            return candidate;
        }
        num += 1;
    }
}

fn migrate_legacy_pins(
    mut pins: Vec<(usize, usize, String)>,
    entries: &[FavoriteEntry],
) -> Vec<PinSet> {
    pins.sort_by_key(|(slot, order, _)| (*slot, *order));
    let raw_q: Vec<String> = pins.into_iter().map(|(_, _, q)| q).collect();
    let queries = valid_pin_queries(&raw_q, entries);
    vec![PinSet {
        queries,
        ..PinSet::default()
    }]
}

fn parse_pin_set_entry(
    raw: RawPinSet,
    sets: &[PinSet],
    entries: &[FavoriteEntry],
) -> PinSet {
    let trimmed = raw.name.trim();
    let name = if !trimmed.is_empty() {
        trimmed.to_string()
    } else if sets.is_empty() {
        DEFAULT_PIN_SET_NAME.to_string()
    } else {
        next_name_for(sets)
    };
    let queries = valid_pin_queries(&raw.queries, entries);
    let raw_sym = raw.symbol.as_deref().unwrap_or_default();
    let symbol = first_grapheme(raw_sym).map(String::from);
    PinSet {
        name,
        icon: raw.icon,
        symbol,
        queries,
    }
}

fn parse_pin_sets(
    raw_sets: Vec<RawPinSet>,
    legacy_pins: Vec<(usize, usize, String)>,
    entries: &[FavoriteEntry],
) -> Vec<PinSet> {
    if raw_sets.is_empty() {
        return migrate_legacy_pins(legacy_pins, entries);
    }
    let mut sets = Vec::with_capacity(raw_sets.len());
    for raw in raw_sets {
        let entry = parse_pin_set_entry(raw, &sets, entries);
        sets.push(entry);
    }
    sets
}

pub(super) fn split_loaded(
    file: RawFavoritesFile,
) -> (Vec<FavoriteEntry>, Vec<QueryIconEntry>, Vec<PinSet>) {
    let mut icons = Vec::new();
    for entry in file.query_icon {
        push_icon(&mut icons, entry);
    }
    let mut entries = Vec::with_capacity(file.favorite.len());
    let mut legacy_pins = Vec::new();
    for (order, raw) in file.favorite.into_iter().enumerate() {
        push_icon(&mut icons, legacy_icon(&raw.query, raw.icon, raw.symbol));
        if let Some(pin) = raw.pin {
            legacy_pins.push((pin, order, raw.query.clone()));
        }
        let fav = FavoriteEntry {
            query: raw.query,
            name: raw.name,
        };
        entries.push(fav);
    }
    let sets = parse_pin_sets(file.pin_set, legacy_pins, &entries);
    (entries, icons, sets)
}

pub(super) fn checked_query(query: &str) -> Result<&str, String> {
    let query = normalized(query);
    validate(query).map_err(|error| format!("TTQL構文エラー: {error}"))?;
    Ok(query)
}

pub(super) fn first_grapheme(raw: &str) -> Option<&str> {
    raw.trim().graphemes(true).next()
}
