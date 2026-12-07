use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;

use crate::model::pane_layout::PaneSplit;
use crate::model::preview::{FocusPreviewMode, PreviewKind};
use crate::model::ui_prefs::{
    focus_preview_enabled_in, ClickMode, ClickModePrefs, UiPrefsStore,
    UI_PREFS_FILE,
};
use crate::test_support::TempHome;

#[test]
fn loads_defaults_when_missing_and_roundtrips_split_and_headers() {
    let dir = TempHome::new("ui-prefs-roundtrip");
    let mut store = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert!(store.data.show_headers);
    assert_eq!(store.data.active_pin_set, 0);
    assert!(!store.data.keep_zero_rank_stage);
    assert!(!store.data.split.is_custom());
    assert!(!dir.join(UI_PREFS_FILE).exists());

    let split = PaneSplit {
        pinned_rows: Some(4),
        fav_rows: Some(6),
    };
    store.set_split(split).unwrap();
    store.set_show_headers(false).unwrap();
    store.set_active_pin_set(2).unwrap();
    store.set_keep_zero_rank_stage(true).unwrap();
    assert!(dir.join(UI_PREFS_FILE).exists());

    let reloaded = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert!(!reloaded.data.show_headers);
    assert_eq!(reloaded.data.active_pin_set, 2);
    assert!(reloaded.data.keep_zero_rank_stage);
    assert_eq!(reloaded.data.split, split);

    store.reset_split().unwrap();
    let after_reset = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert!(!after_reset.data.show_headers);
    assert_eq!(after_reset.data.active_pin_set, 2);
    assert!(!after_reset.data.split.is_custom());

    fs::write(dir.join(UI_PREFS_FILE), "show_headers = false\n").unwrap();
    let legacy = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert!(!legacy.data.show_headers);
    assert_eq!(legacy.data.active_pin_set, 0);

    fs::write(dir.join(UI_PREFS_FILE), "show_headers = [").unwrap();
    assert!(UiPrefsStore::load(dir.to_path_buf()).is_err());

    let ro = TempHome::new("ui-prefs-ro");
    let mut ro_store = UiPrefsStore::load(ro.to_path_buf()).unwrap();
    fs::set_permissions(&*ro, fs::Permissions::from_mode(0o555)).unwrap();
    let err = ro_store.set_split(split);
    let pin_err = ro_store.set_active_pin_set(3);
    fs::set_permissions(&*ro, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(err.is_err());
    assert!(pin_err.is_err());
    assert!(!ro_store.data.split.is_custom());
    assert_eq!(ro_store.data.active_pin_set, 0);
}

#[test]
fn focus_preview_modes_default_medium_and_persist_per_kind() {
    let dir = TempHome::new("ui-prefs-preview-modes");
    let mut store = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert_eq!(
        store.data.focus_preview_mode(PreviewKind::Image),
        FocusPreviewMode::Medium
    );
    assert_eq!(
        store.data.focus_preview_mode(PreviewKind::Text),
        FocusPreviewMode::Medium
    );
    assert_eq!(
        store.data.focus_preview_mode(PreviewKind::Directory),
        FocusPreviewMode::Medium
    );

    store
        .set_focus_preview_mode(PreviewKind::Image, FocusPreviewMode::Large)
        .unwrap();
    store
        .set_focus_preview_mode(PreviewKind::Text, FocusPreviewMode::Medium)
        .unwrap();
    let mut enabled = BTreeMap::new();
    enabled.insert(PreviewKind::Text.key().to_string(), false);
    store.set_focus_preview_enabled(enabled).unwrap();
    let reloaded = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert_eq!(
        reloaded.data.focus_preview_mode(PreviewKind::Image),
        FocusPreviewMode::Large
    );
    assert_eq!(
        reloaded.data.focus_preview_mode(PreviewKind::Text),
        FocusPreviewMode::Medium
    );
    assert_eq!(
        reloaded.data.focus_preview_mode(PreviewKind::Directory),
        FocusPreviewMode::Medium
    );
    assert!(focus_preview_enabled_in(
        &reloaded.data.focus_preview_enabled,
        PreviewKind::Image
    ));
    assert!(!focus_preview_enabled_in(
        &reloaded.data.focus_preview_enabled,
        PreviewKind::Text
    ));

    fs::write(
        dir.join(UI_PREFS_FILE),
        "[focus_preview_modes]\nimage = \"icon\"\n",
    )
    .unwrap();
    let legacy = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert_eq!(
        legacy.data.focus_preview_mode(PreviewKind::Image),
        FocusPreviewMode::Medium
    );
    assert_eq!(legacy.data.focus_text_font_size, 13);

    let mut font_store = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    font_store.set_focus_text_font_size(2).unwrap();
    assert_eq!(font_store.data.focus_text_font_size, 9);
    font_store.set_focus_text_font_size(99).unwrap();
    assert_eq!(font_store.data.focus_text_font_size, 28);
    font_store.set_focus_text_font_size(18).unwrap();
    let reloaded_font = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert_eq!(reloaded_font.data.focus_text_font_size, 18);

    fs::write(dir.join(UI_PREFS_FILE), "focus_text_font_size = 999\n").unwrap();
    let clamped_font = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert_eq!(clamped_font.data.focus_text_font_size, 28);
}

#[test]
fn click_mode_prefs_normalize_roundtrip_and_preserve_legacy_toml() {
    let dir = TempHome::new("ui-prefs-click-mode");
    let mut store = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert_eq!(
        store.data.click_mode,
        ClickModePrefs {
            cycle: vec![ClickMode::Replace, ClickMode::Or, ClickMode::And],
            ctrl: ClickMode::Or,
            alt: ClickMode::And,
        }
    );
    assert!(!ClickMode::Replace.requires_type());
    assert!(!ClickMode::Or.requires_type());
    assert!(!ClickMode::And.requires_type());
    assert!(!ClickMode::Diff.requires_type());
    assert!(ClickMode::Nest.requires_type());

    let dirty = ClickModePrefs {
        cycle: vec![
            ClickMode::Nest,
            ClickMode::Or,
            ClickMode::Nest,
            ClickMode::Replace,
        ],
        ctrl: ClickMode::Diff,
        alt: ClickMode::Nest,
    };
    assert_eq!(
        dirty.clone().normalized().cycle,
        vec![ClickMode::Replace, ClickMode::Or, ClickMode::Nest]
    );
    let empty = ClickModePrefs {
        cycle: Vec::new(),
        ctrl: ClickMode::Or,
        alt: ClickMode::And,
    };
    assert_eq!(empty.normalized().cycle, vec![ClickMode::Replace]);

    store.set_click_mode(dirty).unwrap();
    let reloaded = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert_eq!(
        reloaded.data.click_mode.cycle,
        vec![ClickMode::Replace, ClickMode::Or, ClickMode::Nest]
    );
    assert_eq!(reloaded.data.click_mode.ctrl, ClickMode::Diff);
    assert_eq!(reloaded.data.click_mode.alt, ClickMode::Nest);

    fs::write(
        dir.join(UI_PREFS_FILE),
        "show_headers = false\n[click_mode]\ncycle = []\n",
    )
    .unwrap();
    let legacy = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert_eq!(legacy.data.click_mode.cycle, vec![ClickMode::Replace]);
    assert_eq!(legacy.data.click_mode.ctrl, ClickMode::Or);
    assert_eq!(legacy.data.click_mode.alt, ClickMode::And);
}
