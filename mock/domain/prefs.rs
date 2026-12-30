use std::collections::BTreeMap;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::browser::prefs::{
    clamp_thumb_text_font_size, default_list_columns, first_icon_grapheme,
    normalize_list_column_width, normalize_list_column_widths,
    normalize_list_columns, CardSize, DefaultItemIcon, DefaultItemKind,
    ItemIconMode, ThumbDisplayMode, ThumbItemKind,
    THUMB_TEXT_FONT_SIZE_DEFAULT,
};
use crate::focus::preview::{
    clamp_text_font_size, PreviewKind, TEXT_FONT_SIZE_DEFAULT,
};
use crate::focus::tag_area::model::{
    clamp_stowed_drawer_height, clamp_tag_panel_width, FocusTagViewMode,
    StowedOverrides,
};
use crate::navigation::layout::PaneSplit;

pub const UI_PREFS_FILE: &str = "ui.toml";
const SAVING_FILE: &str = "ui.toml.saving";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum OpenAppPref {
    BuiltinEditor,
    OsDefault,
    DesktopApp(String),
    Command(String),
}

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum ClickMode {
    #[default]
    Replace,
    Or,
    And,
    Diff,
    Nest,
}

impl ClickMode {
    pub const ALL: [Self; 5] =
        [Self::Replace, Self::Or, Self::And, Self::Diff, Self::Nest];

    pub fn requires_type(self) -> bool {
        matches!(self, Self::Nest)
    }
}

fn default_click_cycle() -> Vec<ClickMode> {
    vec![ClickMode::Replace, ClickMode::Or, ClickMode::And]
}

fn default_ctrl_click_mode() -> ClickMode {
    ClickMode::Or
}

fn default_alt_click_mode() -> ClickMode {
    ClickMode::And
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClickModePrefs {
    #[serde(default = "default_click_cycle")]
    pub cycle: Vec<ClickMode>,
    #[serde(default = "default_ctrl_click_mode")]
    pub ctrl: ClickMode,
    #[serde(default = "default_alt_click_mode")]
    pub alt: ClickMode,
}

impl Default for ClickModePrefs {
    fn default() -> Self {
        Self {
            cycle: default_click_cycle(),
            ctrl: default_ctrl_click_mode(),
            alt: default_alt_click_mode(),
        }
    }
}

impl ClickModePrefs {
    pub fn normalized(mut self) -> Self {
        self.cycle = ClickMode::ALL
            .into_iter()
            .filter(|mode| self.cycle.contains(mode))
            .collect();
        if self.cycle.is_empty() {
            self.cycle.push(ClickMode::Replace);
        }
        self
    }
}

fn default_show_headers() -> bool {
    true
}

fn default_focus_text_font_size() -> u16 {
    TEXT_FONT_SIZE_DEFAULT
}

fn default_thumb_text_font_size() -> u16 {
    THUMB_TEXT_FONT_SIZE_DEFAULT
}

pub fn normalize_side_type_overrides(
    expanded: &[String],
    collapsed: &[String],
) -> (Vec<String>, Vec<String>) {
    let clean = |src: &[String]| -> Vec<String> {
        let mut out = Vec::new();
        for raw in src {
            let trimmed = raw.trim();
            if !trimmed.is_empty() && !out.iter().any(|x| x == trimmed) {
                out.push(trimmed.to_string());
            }
        }
        out
    };
    let mut exp = clean(expanded);
    let col = clean(collapsed);
    exp.retain(|name| !col.contains(name));
    (exp, col)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiPrefsData {
    #[serde(default = "default_show_headers")]
    pub show_headers: bool,
    #[serde(default)]
    pub active_pin_set: usize,
    #[serde(default)]
    pub keep_zero_rank_stage: bool,
    #[serde(flatten, default)]
    pub split: PaneSplit,
    #[serde(default)]
    pub focus_preview_enabled: BTreeMap<String, bool>,
    #[serde(default = "default_focus_text_font_size")]
    pub focus_text_font_size: u16,
    #[serde(default)]
    pub click_mode: ClickModePrefs,
    #[serde(default)]
    pub list_view: bool,
    #[serde(default)]
    pub view_menu_collapsed: bool,
    #[serde(default)]
    pub grid_card_size: CardSize,
    #[serde(default)]
    pub list_card_size: CardSize,
    #[serde(default)]
    pub item_icon_mode: ItemIconMode,
    #[serde(default = "default_list_columns")]
    pub list_columns: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub list_column_widths: BTreeMap<String, i32>,
    #[serde(default)]
    pub default_item_icons: BTreeMap<String, DefaultItemIcon>,
    #[serde(default)]
    pub thumb_display_modes: BTreeMap<String, ThumbDisplayMode>,
    #[serde(default = "default_thumb_text_font_size")]
    pub thumb_text_font_size: u16,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub open_apps: BTreeMap<String, OpenAppPref>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub side_expanded_types: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub side_collapsed_types: Vec<String>,
    #[serde(default)]
    pub focus_tag_view_mode: FocusTagViewMode,
    #[serde(default)]
    pub focus_tag_collapsed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus_tag_width: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus_stowed_height: Option<i32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub focus_stowed_added: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub focus_stowed_removed: Vec<String>,
}

impl Default for UiPrefsData {
    fn default() -> Self {
        Self {
            show_headers: true,
            active_pin_set: 0,
            keep_zero_rank_stage: false,
            split: PaneSplit::default(),
            focus_preview_enabled: BTreeMap::new(),
            focus_text_font_size: TEXT_FONT_SIZE_DEFAULT,
            click_mode: ClickModePrefs::default(),
            list_view: false,
            view_menu_collapsed: false,
            grid_card_size: CardSize::default(),
            list_card_size: CardSize::default(),
            item_icon_mode: ItemIconMode::default(),
            list_columns: default_list_columns(),
            list_column_widths: BTreeMap::new(),
            default_item_icons: BTreeMap::new(),
            thumb_display_modes: BTreeMap::new(),
            thumb_text_font_size: THUMB_TEXT_FONT_SIZE_DEFAULT,
            open_apps: BTreeMap::new(),
            side_expanded_types: Vec::new(),
            side_collapsed_types: Vec::new(),
            focus_tag_view_mode: FocusTagViewMode::default(),
            focus_tag_collapsed: false,
            focus_tag_width: None,
            focus_stowed_height: None,
            focus_stowed_added: Vec::new(),
            focus_stowed_removed: Vec::new(),
        }
    }
}

pub fn focus_preview_enabled_in(
    enabled: &BTreeMap<String, bool>,
    kind: PreviewKind,
) -> bool {
    enabled.get(kind.key()).copied().unwrap_or(true)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UiPrefsStore {
    dir: Option<PathBuf>,
    pub data: UiPrefsData,
}

fn unreadable(error: io::Error) -> String {
    format!("画面設定を読めません: {error}")
}

fn malformed(error: toml::de::Error) -> String {
    format!("画面設定の形式が不正です: {error}")
}

fn unwritable(error: toml::ser::Error) -> String {
    format!("画面設定を書き出せません: {error}")
}

fn unsaved(error: io::Error) -> String {
    format!("画面設定を保存できません: {error}")
}

fn read_data(path: &Path) -> Result<UiPrefsData, String> {
    let text = match fs::read_to_string(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return Ok(UiPrefsData::default());
        }
        read => read.map_err(unreadable)?,
    };
    let mut data: UiPrefsData = toml::from_str(&text).map_err(malformed)?;
    data.focus_text_font_size = clamp_text_font_size(data.focus_text_font_size);
    data.thumb_text_font_size =
        clamp_thumb_text_font_size(data.thumb_text_font_size);
    data.click_mode = data.click_mode.normalized();
    data.list_card_size = data.list_card_size.clamp_for_list();
    data.item_icon_mode = data.item_icon_mode.normalized();
    data.list_columns = normalize_list_columns(&data.list_columns);
    data.list_column_widths =
        normalize_list_column_widths(&data.list_column_widths);
    data.default_item_icons
        .retain(|k, _| DefaultItemKind::from_key(k).is_some());
    let (exp, col) = normalize_side_type_overrides(
        &data.side_expanded_types,
        &data.side_collapsed_types,
    );
    data.side_expanded_types = exp;
    data.side_collapsed_types = col;
    data.focus_tag_width = data.focus_tag_width.map(clamp_tag_panel_width);
    data.focus_stowed_height =
        data.focus_stowed_height.map(clamp_stowed_drawer_height);
    let stowed = StowedOverrides::normalized(
        &data.focus_stowed_added,
        &data.focus_stowed_removed,
    );
    data.focus_stowed_added = stowed.added;
    data.focus_stowed_removed = stowed.removed;
    Ok(data)
}

impl UiPrefsStore {
    pub fn load(dir: PathBuf) -> Result<Self, String> {
        let data = read_data(&dir.join(UI_PREFS_FILE))?;
        Ok(Self {
            dir: Some(dir),
            data,
        })
    }

    pub fn detached() -> Self {
        Self::default()
    }

    pub fn save(&self) -> Result<(), String> {
        match &self.dir {
            Some(dir) => self.write_into(dir),
            None => Ok(()),
        }
    }

    fn write_into(&self, dir: &Path) -> Result<(), String> {
        let text = toml::to_string(&self.data).map_err(unwritable)?;
        fs::create_dir_all(dir).map_err(unsaved)?;
        let saving = dir.join(SAVING_FILE);
        fs::write(&saving, text).map_err(unsaved)?;
        if let Err(error) = fs::rename(&saving, dir.join(UI_PREFS_FILE)) {
            // Best-effort cleanup of temp file; atomic rename error propagates.
            let _ = fs::remove_file(&saving);
            return Err(unsaved(error));
        }
        Ok(())
    }

    fn try_save(&mut self, next: UiPrefsData) -> Result<(), String> {
        let prev = self.data.clone();
        self.data = next;
        if let Err(error) = self.save() {
            self.data = prev;
            return Err(error);
        }
        Ok(())
    }

    pub fn set_show_headers(&mut self, show: bool) -> Result<(), String> {
        let mut next = self.data.clone();
        next.show_headers = show;
        self.try_save(next)
    }

    pub fn set_active_pin_set(&mut self, index: usize) -> Result<(), String> {
        let mut next = self.data.clone();
        next.active_pin_set = index;
        self.try_save(next)
    }

    pub fn set_keep_zero_rank_stage(
        &mut self,
        keep: bool,
    ) -> Result<(), String> {
        let mut next = self.data.clone();
        next.keep_zero_rank_stage = keep;
        self.try_save(next)
    }

    pub fn set_split(&mut self, split: PaneSplit) -> Result<(), String> {
        let mut next = self.data.clone();
        next.split = split;
        self.try_save(next)
    }

    pub fn set_focus_preview_enabled(
        &mut self,
        enabled: BTreeMap<String, bool>,
    ) -> Result<(), String> {
        let mut next = self.data.clone();
        next.focus_preview_enabled = enabled;
        self.try_save(next)
    }

    pub fn set_focus_text_font_size(
        &mut self,
        size: u16,
    ) -> Result<(), String> {
        let mut next = self.data.clone();
        next.focus_text_font_size = clamp_text_font_size(size);
        self.try_save(next)
    }

    pub fn reset_split(&mut self) -> Result<(), String> {
        self.set_split(PaneSplit::default())
    }

    pub fn set_click_mode(
        &mut self,
        prefs: ClickModePrefs,
    ) -> Result<(), String> {
        let mut next = self.data.clone();
        next.click_mode = prefs.normalized();
        self.try_save(next)
    }

    pub fn set_list_view(&mut self, list_view: bool) -> Result<(), String> {
        let mut next = self.data.clone();
        next.list_view = list_view;
        self.try_save(next)
    }

    pub fn set_view_menu_collapsed(
        &mut self,
        collapsed: bool,
    ) -> Result<(), String> {
        let mut next = self.data.clone();
        next.view_menu_collapsed = collapsed;
        self.try_save(next)
    }

    pub fn set_grid_card_size(&mut self, size: CardSize) -> Result<(), String> {
        let mut next = self.data.clone();
        next.grid_card_size = size;
        self.try_save(next)
    }

    pub fn set_list_card_size(&mut self, size: CardSize) -> Result<(), String> {
        let mut next = self.data.clone();
        next.list_card_size = size.clamp_for_list();
        self.try_save(next)
    }

    pub fn set_item_icon_mode(
        &mut self,
        mode: ItemIconMode,
    ) -> Result<(), String> {
        let mut next = self.data.clone();
        next.item_icon_mode = mode.normalized();
        self.try_save(next)
    }

    pub fn set_list_columns(
        &mut self,
        columns: Vec<String>,
    ) -> Result<(), String> {
        let mut next = self.data.clone();
        next.list_columns = normalize_list_columns(&columns);
        self.try_save(next)
    }

    pub fn set_list_column_width(
        &mut self,
        col_id: &str,
        width: Option<i32>,
    ) -> Result<(), String> {
        let key = col_id.trim().to_ascii_lowercase();
        if key.is_empty() {
            return Ok(());
        }
        let mut next = self.data.clone();
        match width.and_then(normalize_list_column_width) {
            Some(clamped) => {
                next.list_column_widths.insert(key, clamped);
            }
            None => {
                next.list_column_widths.remove(&key);
            }
        }
        self.try_save(next)
    }

    pub fn reset_list_column_widths(&mut self) -> Result<(), String> {
        if self.data.list_column_widths.is_empty() {
            return Ok(());
        }
        let mut next = self.data.clone();
        next.list_column_widths.clear();
        self.try_save(next)
    }

    pub fn set_default_item_theme_icon(
        &mut self,
        kind: DefaultItemKind,
        icon: Option<String>,
    ) -> Result<(), String> {
        let mut next = self.data.clone();
        match icon.and_then(|name| {
            let trimmed = name.trim().to_string();
            (!trimmed.is_empty()).then_some(trimmed)
        }) {
            Some(name) => {
                next.default_item_icons.insert(
                    kind.key().to_string(),
                    DefaultItemIcon::Theme(name),
                );
            }
            None => {
                next.default_item_icons.remove(kind.key());
            }
        }
        self.try_save(next)
    }

    pub fn set_default_item_symbol(
        &mut self,
        kind: DefaultItemKind,
        raw: &str,
    ) -> Result<(), String> {
        let Some(symbol) = first_icon_grapheme(raw) else {
            return Err("アイコンにする文字を入力してください".into());
        };
        let mut next = self.data.clone();
        next.default_item_icons
            .insert(kind.key().to_string(), DefaultItemIcon::Symbol(symbol));
        self.try_save(next)
    }

    pub fn set_thumb_display_mode(
        &mut self,
        kind: ThumbItemKind,
        mode: ThumbDisplayMode,
    ) -> Result<(), String> {
        let mut next = self.data.clone();
        if mode == ThumbDisplayMode::Thumbnail {
            next.thumb_display_modes.remove(kind.key());
        } else {
            next.thumb_display_modes
                .insert(kind.key().to_string(), mode);
        }
        self.try_save(next)
    }

    pub fn set_thumb_text_font_size(
        &mut self,
        size: u16,
    ) -> Result<(), String> {
        let mut next = self.data.clone();
        next.thumb_text_font_size = clamp_thumb_text_font_size(size);
        self.try_save(next)
    }

    pub fn set_open_app_override(
        &mut self,
        key: String,
        pref: Option<OpenAppPref>,
    ) -> Result<(), String> {
        let mut next = self.data.clone();
        let normalized = key.trim().to_ascii_lowercase();
        if normalized.is_empty() {
            return Ok(());
        }
        match pref {
            Some(pref) => {
                next.open_apps.insert(normalized, pref);
            }
            None => {
                next.open_apps.remove(&normalized);
            }
        }
        self.try_save(next)
    }

    pub fn set_side_type_overrides(
        &mut self,
        expanded: Vec<String>,
        collapsed: Vec<String>,
    ) -> Result<(), String> {
        let (exp, col) = normalize_side_type_overrides(&expanded, &collapsed);
        let mut next = self.data.clone();
        next.side_expanded_types = exp;
        next.side_collapsed_types = col;
        self.try_save(next)
    }

    pub fn set_focus_tag_view_mode(
        &mut self,
        mode: FocusTagViewMode,
    ) -> Result<(), String> {
        let mut next = self.data.clone();
        next.focus_tag_view_mode = mode;
        self.try_save(next)
    }

    pub fn set_focus_tag_collapsed(
        &mut self,
        collapsed: bool,
    ) -> Result<(), String> {
        let mut next = self.data.clone();
        next.focus_tag_collapsed = collapsed;
        self.try_save(next)
    }

    pub fn set_focus_tag_width(
        &mut self,
        width: Option<i32>,
    ) -> Result<(), String> {
        let mut next = self.data.clone();
        next.focus_tag_width = width.map(clamp_tag_panel_width);
        self.try_save(next)
    }

    pub fn set_focus_stowed_height(
        &mut self,
        height: Option<i32>,
    ) -> Result<(), String> {
        let mut next = self.data.clone();
        next.focus_stowed_height = height.map(clamp_stowed_drawer_height);
        self.try_save(next)
    }

    pub fn set_focus_stowed_overrides(
        &mut self,
        added: Vec<String>,
        removed: Vec<String>,
    ) -> Result<(), String> {
        let mut next = self.data.clone();
        let norm = StowedOverrides::normalized(&added, &removed);
        next.focus_stowed_added = norm.added;
        next.focus_stowed_removed = norm.removed;
        self.try_save(next)
    }
}

#[cfg(test)]
mod tests;
