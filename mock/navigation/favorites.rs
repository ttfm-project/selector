mod codec;

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

pub use self::codec::FAVORITES_FILE;
use self::codec::{
    checked_query, first_grapheme, next_name_for, read_file, split_loaded,
    write_favorites_file,
};
use crate::domain::identicon::Identicon;
use crate::query_bar::{normalized, STAR_QUERY};

pub const DEFAULT_PIN_SET_NAME: &str = "ピン留め";
pub const DEFAULT_PIN_SET_ICON: &str = "view-pin-symbolic";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FavoriteEntry {
    pub query: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PinSet {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub symbol: Option<String>,
    #[serde(default)]
    pub queries: Vec<String>,
}

impl Default for PinSet {
    fn default() -> Self {
        Self {
            name: DEFAULT_PIN_SET_NAME.to_string(),
            icon: None,
            symbol: None,
            queries: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PinSetIcon {
    Theme(String),
    Symbol(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueryIconEntry {
    pub query: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub symbol: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FavoriteIcon {
    Theme(String),
    Symbol(String),
    Auto(Identicon),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FavoritesStore {
    dir: Option<PathBuf>,
    pub home: String,
    pub entries: Vec<FavoriteEntry>,
    pub icons: Vec<QueryIconEntry>,
    pub pin_sets: Vec<PinSet>,
    active_set: usize,
}

impl Default for FavoritesStore {
    fn default() -> Self {
        Self {
            dir: None,
            home: String::new(),
            entries: Vec::new(),
            icons: Vec::new(),
            pin_sets: vec![PinSet::default()],
            active_set: 0,
        }
    }
}

impl FavoritesStore {
    pub fn load(dir: PathBuf) -> Result<Self, String> {
        let file = read_file(&dir.join(FAVORITES_FILE))?;
        let home = file.home.clone();
        let (entries, icons, pin_sets) = split_loaded(file);
        Ok(Self {
            dir: Some(dir),
            home,
            entries,
            icons,
            pin_sets,
            active_set: 0,
        })
    }

    pub fn detached() -> Self {
        Self::default()
    }

    pub fn save(&self) -> Result<(), String> {
        match &self.dir {
            Some(dir) => write_favorites_file(
                dir,
                &self.home,
                &self.entries,
                &self.icons,
                &self.pin_sets,
            ),
            None => Ok(()),
        }
    }

    pub fn home_query(&self) -> &str {
        normalized(&self.home)
    }

    pub fn is_home_empty(&self) -> bool {
        self.home_query() == STAR_QUERY
    }

    pub fn matches_home(&self, query: &str) -> bool {
        self.home_query() == normalized(query)
    }

    pub fn active_pin_set(&self) -> usize {
        self.active_set
    }

    pub fn pin_sets(&self) -> &[PinSet] {
        &self.pin_sets
    }

    pub fn next_pin_set_name(&self) -> String {
        next_name_for(&self.pin_sets)
    }

    fn entry_mut(
        &mut self,
        index: usize,
    ) -> Result<&mut FavoriteEntry, String> {
        self.entries
            .get_mut(index)
            .ok_or_else(|| format!("お気に入り {} は存在しません", index + 1))
    }

    fn pin_set_mut(&mut self, index: usize) -> Result<&mut PinSet, String> {
        self.pin_sets.get_mut(index).ok_or_else(|| {
            format!("ピン留めセット {} は存在しません", index + 1)
        })
    }

    fn try_save<T>(
        &mut self,
        apply: impl FnOnce(&mut Self) -> Result<T, String>,
    ) -> Result<T, String> {
        let home = self.home.clone();
        let entries = self.entries.clone();
        let icons = self.icons.clone();
        let pin_sets = self.pin_sets.clone();
        let active_set = self.active_set;
        let out = apply(self)?;
        if let Err(error) = self.save() {
            self.home = home;
            self.entries = entries;
            self.icons = icons;
            self.pin_sets = pin_sets;
            self.active_set = active_set;
            return Err(error);
        }
        Ok(out)
    }

    fn active_queries(&self) -> &[String] {
        self.pin_sets
            .get(self.active_set)
            .map_or(&[], |set| set.queries.as_slice())
    }

    fn apply_pin(&mut self, index: usize, slot: Option<usize>) {
        let query = normalized(&self.entries[index].query).to_string();
        let queries = &mut self.pin_sets[self.active_set].queries;
        queries.retain(|pinned| normalized(pinned) != query);
        let slot = slot.unwrap_or(queries.len()).min(queries.len());
        queries.insert(slot, query);
    }

    pub fn select_pin_set(&mut self, index: usize) -> Result<usize, String> {
        if index >= self.pin_sets.len() {
            return Err(format!("ピン留めセット {} は存在しません", index + 1));
        }
        self.active_set = index;
        Ok(index)
    }

    pub fn clamp_active_pin_set(&mut self, index: usize) -> usize {
        let last = self.pin_sets.len().saturating_sub(1);
        self.active_set = index.min(last);
        self.active_set
    }

    pub fn step_pin_set(&mut self, delta: isize) -> Option<usize> {
        if delta == 0 || self.pin_sets.is_empty() {
            return None;
        }
        let last = self.pin_sets.len() - 1;
        let next = self.active_set.saturating_add_signed(delta).min(last);
        if next == self.active_set {
            return None;
        }
        self.active_set = next;
        Some(next)
    }

    fn append_pin_set(&mut self) -> Result<usize, String> {
        let set = PinSet {
            name: self.next_pin_set_name(),
            ..PinSet::default()
        };
        self.pin_sets.push(set);
        self.active_set = self.pin_sets.len() - 1;
        Ok(self.active_set)
    }

    pub fn create_pin_set(&mut self) -> Result<usize, String> {
        self.try_save(Self::append_pin_set)
    }

    pub fn rename_pin_set(
        &mut self,
        index: usize,
        name: &str,
    ) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("セット名を入力してください".into());
        }
        let name = name.to_string();
        self.try_save(|store| {
            store.pin_set_mut(index)?.name = name;
            Ok(())
        })
    }

    pub fn delete_pin_set(&mut self, index: usize) -> Result<usize, String> {
        if self.pin_sets.len() <= 1 {
            return Err("最後のピン留めセットは削除できません".into());
        }
        if index >= self.pin_sets.len() {
            return Err(format!("ピン留めセット {} は存在しません", index + 1));
        }
        self.try_save(|store| {
            store.pin_sets.remove(index);
            let past_end = store.active_set >= store.pin_sets.len();
            if index < store.active_set || past_end {
                store.active_set = store.active_set.saturating_sub(1);
            }
            Ok(store.active_set)
        })
    }

    pub fn pin_set_symbol(&self, index: usize) -> Option<&str> {
        self.pin_sets.get(index)?.symbol.as_deref()
    }

    pub fn set_pin_set_theme_icon(
        &mut self,
        index: usize,
        icon: &str,
    ) -> Result<(), String> {
        let icon = Some(icon.to_string());
        self.try_save(|store| {
            let set = store.pin_set_mut(index)?;
            set.icon = icon;
            set.symbol = None;
            Ok(())
        })
    }

    pub fn set_pin_set_symbol(
        &mut self,
        index: usize,
        raw: &str,
    ) -> Result<(), String> {
        let Some(symbol) = first_grapheme(raw).map(str::to_string) else {
            return Err("アイコンにする文字を入力してください".into());
        };
        self.try_save(|store| {
            let set = store.pin_set_mut(index)?;
            set.icon = None;
            set.symbol = Some(symbol);
            Ok(())
        })
    }

    pub fn clear_pin_set_icon(&mut self, index: usize) -> Result<(), String> {
        self.try_save(|store| {
            let set = store.pin_set_mut(index)?;
            set.icon = None;
            set.symbol = None;
            Ok(())
        })
    }

    pub fn resolve_pin_set_icon(
        &self,
        index: usize,
        has_icon: impl Fn(&str) -> bool,
    ) -> PinSetIcon {
        let default = || PinSetIcon::Theme(DEFAULT_PIN_SET_ICON.to_string());
        let Some(set) = self.pin_sets.get(index) else {
            return default();
        };
        let theme = set.icon.as_deref().filter(|icon| has_icon(icon));
        if let Some(icon) = theme {
            return PinSetIcon::Theme(icon.to_string());
        }
        match &set.symbol {
            Some(symbol) => PinSetIcon::Symbol(symbol.clone()),
            None => default(),
        }
    }

    pub fn set_home(&mut self, query: &str) -> Result<(), String> {
        let query = checked_query(query)?.to_string();
        self.try_save(|store| {
            store.home = match query.as_str() {
                STAR_QUERY => String::new(),
                _ => query,
            };
            Ok(())
        })
    }

    pub fn registration_index(&self, query: &str) -> Option<usize> {
        let query = normalized(query);
        self.entries
            .iter()
            .position(|entry| normalized(&entry.query) == query)
    }

    pub fn is_registered(&self, query: &str) -> bool {
        self.registration_index(query).is_some()
    }

    pub fn is_pinned(&self, query: &str) -> bool {
        let query = normalized(query);
        self.active_queries()
            .iter()
            .any(|pinned| normalized(pinned) == query)
    }

    pub fn pinned_indices(&self) -> Vec<usize> {
        self.active_queries()
            .iter()
            .filter_map(|query| self.registration_index(query))
            .collect()
    }

    pub fn unpinned_indices(&self) -> Vec<usize> {
        (0..self.entries.len())
            .filter(|index| !self.is_pinned(&self.entries[*index].query))
            .collect()
    }

    pub fn toggle_current(
        &mut self,
        query: &str,
    ) -> Result<Option<usize>, String> {
        match self.registration_index(query) {
            Some(index) => self.remove(index).map(|_| None),
            None => self.add(query, None).map(Some),
        }
    }

    pub fn add(
        &mut self,
        query: &str,
        pin_at: Option<usize>,
    ) -> Result<usize, String> {
        let query = checked_query(query)?.to_string();
        if self.is_registered(&query) {
            return Err(format!("お気に入りに登録済みです: {query}"));
        }
        self.try_save(|store| {
            store.entries.push(FavoriteEntry {
                query,
                ..FavoriteEntry::default()
            });
            let index = store.entries.len() - 1;
            if let Some(slot) = pin_at {
                store.apply_pin(index, Some(slot));
            }
            Ok(index)
        })
    }

    pub fn remove(&mut self, index: usize) -> Result<(), String> {
        self.try_save(|store| {
            let query = normalized(&store.entry_mut(index)?.query).to_string();
            store.entries.remove(index);
            for set in &mut store.pin_sets {
                set.queries.retain(|pinned| normalized(pinned) != query);
            }
            Ok(())
        })
    }

    pub fn pin_at(
        &mut self,
        index: usize,
        slot: Option<usize>,
    ) -> Result<(), String> {
        self.try_save(|store| {
            store.entry_mut(index)?;
            store.apply_pin(index, slot);
            Ok(())
        })
    }

    pub fn unpin(&mut self, index: usize) -> Result<(), String> {
        self.try_save(|store| {
            let query = normalized(&store.entry_mut(index)?.query).to_string();
            let active = store.active_set;
            let queries = &mut store.pin_sets[active].queries;
            queries.retain(|pinned| normalized(pinned) != query);
            Ok(())
        })
    }

    pub fn set_name(&mut self, index: usize, name: &str) -> Result<(), String> {
        let name = name.trim();
        let name = (!name.is_empty()).then(|| name.to_string());
        self.try_save(|store| {
            store.entry_mut(index)?.name = name;
            Ok(())
        })
    }

    pub fn icon_entry(&self, query: &str) -> Option<&QueryIconEntry> {
        let query = normalized(query);
        self.icons.iter().find(|entry| entry.query == query)
    }

    pub fn query_symbol(&self, query: &str) -> Option<&str> {
        self.icon_entry(query)?.symbol.as_deref()
    }

    fn upsert_icon(
        &mut self,
        query: String,
        icon: Option<String>,
        symbol: Option<String>,
    ) {
        if let Some(pos) = self.icons.iter().position(|e| e.query == query) {
            self.icons[pos].icon = icon;
            self.icons[pos].symbol = symbol;
            return;
        }
        self.icons.push(QueryIconEntry {
            query,
            icon,
            symbol,
        });
    }

    pub fn set_query_theme_icon(
        &mut self,
        query: &str,
        icon: &str,
    ) -> Result<(), String> {
        let query = checked_query(query)?.to_string();
        let icon = Some(icon.to_string());
        self.try_save(|store| {
            store.upsert_icon(query, icon, None);
            Ok(())
        })
    }

    pub fn set_query_symbol(
        &mut self,
        query: &str,
        raw: &str,
    ) -> Result<(), String> {
        let query = checked_query(query)?.to_string();
        let Some(symbol) = first_grapheme(raw).map(str::to_string) else {
            return Err("アイコンにする文字を入力してください".into());
        };
        self.try_save(|store| {
            store.upsert_icon(query, None, Some(symbol));
            Ok(())
        })
    }

    pub fn clear_query_icon(&mut self, query: &str) -> Result<(), String> {
        let query = normalized(query);
        self.try_save(|store| {
            store.icons.retain(|entry| entry.query != query);
            Ok(())
        })
    }

    pub fn resolve_icon(
        &self,
        index: usize,
        has_icon: impl Fn(&str) -> bool,
    ) -> FavoriteIcon {
        let Some(entry) = self.entries.get(index) else {
            return FavoriteIcon::Auto(Identicon::for_query(STAR_QUERY));
        };
        self.resolve_query_icon(&entry.query, has_icon)
    }

    pub fn resolve_query_icon(
        &self,
        query: &str,
        has_icon: impl Fn(&str) -> bool,
    ) -> FavoriteIcon {
        let query = normalized(query);
        let Some(entry) = self.icon_entry(query) else {
            return FavoriteIcon::Auto(Identicon::for_query(query));
        };
        let theme = entry.icon.as_deref().filter(|icon| has_icon(icon));
        if let Some(icon) = theme {
            return FavoriteIcon::Theme(icon.to_string());
        }
        match &entry.symbol {
            Some(symbol) => FavoriteIcon::Symbol(symbol.clone()),
            None => FavoriteIcon::Auto(Identicon::for_query(query)),
        }
    }
}
