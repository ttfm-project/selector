use std::path::Path;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::gio;
use relm4::gtk::prelude::*;
use ttfm::types::ItemId;
use ttfm::{Item, TagType, TypedTag};

use super::{App, Outcome, StageId};
use crate::model::db::Db;
use crate::model::open_apps::{
    launch_external_app, resolve_open_app, ResolvedOpenApp,
};
use crate::model::preview::{
    item_editability, load_preview, Editability, PreviewContent,
};
use crate::model::stage::staged_for_focus;
use crate::model::tags::{
    copy_text_for_selection, definition_key, focus_query_operand, id_query,
    item_all_tags, item_path, parse_tag_title, virtual_tag_item,
    virtual_type_item,
};

/// Configure the footer status label to ellipsize long notes safely.
pub(crate) fn configure_status_label(status: &gtk::Label) {
    status.set_ellipsize(gtk::pango::EllipsizeMode::End);
    status.set_hexpand(true);
    status.set_halign(gtk::Align::Fill);
    status.set_xalign(0.0);
    status.set_margin_start(6);
    status.set_margin_end(6);
}

/// Update both the status bar text and its full hover tooltip.
pub(crate) fn set_status_note(status: &gtk::Label, text: &str) {
    status.set_text(text);
    status.set_tooltip_text(Some(text));
}

/// Copy UTF-8 `text` onto the system clipboard for external applications.
pub(crate) fn copy_text_to_clipboard(display: &gdk::Display, text: &str) {
    display.clipboard().set_text(text);
}

/// Copy an image texture and its file path onto the system clipboard.
pub(crate) fn copy_image_to_clipboard(
    display: &gdk::Display,
    path: &Path,
) -> Result<(), String> {
    let file = gio::File::for_path(path);
    let texture = gdk::Texture::from_file(&file)
        .map_err(|error| format!("画像を読み込めません: {error}"))?;
    let provider = gdk::ContentProvider::new_union(&[
        gdk::ContentProvider::for_value(&texture.to_value()),
        crate::ui::dnd::files(&[path.to_path_buf()]),
    ]);
    display
        .clipboard()
        .set_content(Some(&provider))
        .map_err(|error| format!("画像をコピーできません: {error}"))
}

const ID_QUERY_CHUNK: usize = 50;

pub(super) fn fetch_items_by_ids(
    db: &Db,
    ids: &[ItemId],
) -> anyhow::Result<Vec<Item>> {
    let stored: Vec<ItemId> =
        ids.iter().copied().filter(|id| id.is_stored()).collect();
    let mut out = Vec::with_capacity(stored.len());
    for chunk in stored.chunks(ID_QUERY_CHUNK) {
        out.extend(db.items(&id_query(chunk))?);
    }
    Ok(out)
}

fn find_items(
    db: &Db,
    items: &[Item],
    focus_items: &[Item],
    ids: &[ItemId],
) -> Vec<Item> {
    let known = |id: &ItemId| {
        focus_items
            .iter()
            .find(|item| item.id == *id)
            .or_else(|| items.iter().find(|item| item.id == *id))
    };
    let missing: Vec<ItemId> = ids
        .iter()
        .copied()
        .filter(|id| known(id).is_none())
        .collect();
    let extra = if missing.is_empty() {
        Vec::new()
    } else {
        // 仮置きアイテム等の補完取得のため、失敗時は一覧内のみで継続する。
        fetch_items_by_ids(db, &missing).unwrap_or_default()
    };
    ids.iter()
        .filter_map(|id| {
            known(id).or_else(|| extra.iter().find(|item| item.id == *id))
        })
        .cloned()
        .collect()
}

pub(crate) fn refresh_focus_items_from(
    db: &Db,
    focus_items: &[Item],
) -> (Vec<ItemId>, Vec<Item>) {
    let normal_ids: Vec<ItemId> = focus_items
        .iter()
        .filter(|item| {
            !matches!(
                item.item_kind,
                ttfm::ItemKind::Tag | ttfm::ItemKind::Type
            ) && item.id.is_stored()
        })
        .map(|item| item.id)
        .collect();
    let batch = if normal_ids.is_empty() {
        Ok(Vec::new())
    } else {
        fetch_items_by_ids(db, &normal_ids)
    };
    let refreshed: Vec<Item> = focus_items
        .iter()
        .filter_map(|item| match item.item_kind {
            ttfm::ItemKind::Tag => parse_tag_title(&definition_key(item))
                .and_then(|tag| db.find_tag_item(&tag))
                .or_else(|| Some(item.clone())),
            ttfm::ItemKind::Type => db
                .find_type_item(&TagType::from(definition_key(item)))
                .or_else(|| Some(item.clone())),
            _ if item.id.is_stored() => match &batch {
                Ok(found) => found.iter().find(|f| f.id == item.id).cloned(),
                Err(_) => Some(item.clone()),
            },
            _ => Some(item.clone()),
        })
        .collect();
    let stored_ids = refreshed
        .iter()
        .filter(|item| item.id.is_stored())
        .map(|item| item.id)
        .collect();
    (stored_ids, refreshed)
}

/// Resolve currently focused items, returning cached Type/Tag items directly
/// instead of re-querying `item_id:` (which only fetches File/Item items).
pub(crate) fn resolve_focused_items(
    db: &Db,
    items: &[Item],
    focus: &[ItemId],
    focus_items: &[Item],
) -> Vec<Item> {
    if !focus_items.is_empty() {
        return focus_items.to_vec();
    }
    find_items(db, items, &[], focus)
}

/// Return inspector targets only while the center pane is in focus mode.
pub(crate) fn inspector_targets_for(
    has_focus: bool,
    focus: &[ItemId],
) -> Vec<ItemId> {
    if has_focus {
        focus.to_vec()
    } else {
        Vec::new()
    }
}

impl App {
    pub(crate) fn note(&self, text: impl AsRef<str>) {
        set_status_note(&self.status, text.as_ref());
    }

    pub(super) fn copy_text(&self, text: &str) {
        let display = gtk::prelude::WidgetExt::display(&self.window);
        copy_text_to_clipboard(&display, text);
        self.note(format!("コピーしました: {text}"));
    }

    pub(super) fn copy_selection(&self) {
        let focused = self.focused_items();
        let selected_ids = self.selected_item_ids_for_ui();
        let selected = self.found(&selected_ids);
        if let Some(text) =
            copy_text_for_selection(&self.selected_tags, &focused, &selected)
        {
            return self.copy_text(&text);
        }
        if !self.selected_tags.is_empty() {
            return;
        }
        let [only] = focused.as_slice() else {
            return;
        };
        let PreviewContent::Image { path } = load_preview(only) else {
            return;
        };
        let display = gtk::prelude::WidgetExt::display(&self.window);
        match copy_image_to_clipboard(&display, &path) {
            Ok(()) => {
                self.note(format!("画像をコピーしました: {}", path.display()))
            }
            Err(error) => self.note(error),
        }
    }

    pub(crate) fn selected_item_ids_for_ui(&self) -> Vec<ItemId> {
        if self
            .all_selection
            .is_valid_for(self.active_query(), self.db.epoch())
        {
            return self
                .resolve_selected_item_ids()
                .unwrap_or_else(|_| self.list.selected());
        }
        self.list.selected()
    }

    pub(crate) fn targets(&self) -> Vec<ItemId> {
        if self.focus.is_empty() {
            self.selected_item_ids_for_ui()
        } else {
            self.focus.clone()
        }
    }

    pub(crate) fn inspector_targets(&self) -> Vec<ItemId> {
        inspector_targets_for(self.has_focus(), &self.focus)
    }

    pub(crate) fn drag_targets(&self, item: ItemId) -> Vec<ItemId> {
        let selected = self.selected_item_ids_for_ui();
        if selected.contains(&item) {
            selected
        } else {
            vec![item]
        }
    }

    pub(crate) fn found(&self, ids: &[ItemId]) -> Vec<Item> {
        find_items(&self.db, &self.items, &self.focus_items, ids)
    }

    pub(super) fn target_tags(
        &self,
        targets: &[ItemId],
    ) -> Vec<(TypedTag, usize)> {
        let mut counted: Vec<(TypedTag, usize)> = Vec::new();
        for item in self.found(targets) {
            for tag in item_all_tags(&item) {
                match counted.iter_mut().find(|(known, _)| *known == tag) {
                    Some((_, count)) => *count += 1,
                    None => counted.push((tag, 1)),
                }
            }
        }
        counted
    }

    pub(crate) fn has_focus(&self) -> bool {
        !self.focus.is_empty() || !self.focus_items.is_empty()
    }

    pub(crate) fn clear_selection(&mut self) {
        self.all_selection.clear();
        self.list.clear_selection();
        self.staged.sync_selected_items(Vec::new());
    }

    pub(crate) fn clear_selection_if_unfocused(&mut self) {
        if !self.has_focus() {
            self.clear_selection();
        }
    }

    pub(crate) fn clear_focus(&mut self) {
        self.flush_active_draft_note();
        self.list.end_inline_edit();
        self.focus.clear();
        self.focus_items.clear();
    }

    pub(super) fn focused_items(&self) -> Vec<Item> {
        resolve_focused_items(
            &self.db,
            &self.items,
            &self.focus,
            &self.focus_items,
        )
    }

    pub(super) fn focused_stage_pin(&self, focused: &[Item]) -> Option<bool> {
        let staged = staged_for_focus(focused)?;
        Some(self.staged.is_staged_explicit(&staged))
    }

    pub(super) fn click_item(&mut self, id: ItemId, ctrl: bool, shift: bool) {
        let Some(position) = self.items.iter().position(|item| item.id == id)
        else {
            self.focus_on(vec![id]);
            return;
        };
        if self.has_focus() {
            self.focus_on(vec![id]);
            return;
        }
        if self.delete_preview.is_some() {
            self.list.toggle_selected(position as u32);
            return;
        }
        let has_selection = self.effective_selected_count() > 0;
        if ctrl {
            self.all_selection.clear();
            self.list.toggle_selected(position as u32);
            return;
        }
        if shift && has_selection {
            self.all_selection.clear();
            self.list.select_range_to(position as u32);
            return;
        }
        if has_selection {
            self.all_selection.clear();
            self.list.select_only(position as u32);
        } else {
            self.focus_on(vec![id]);
        }
    }

    pub(crate) fn focus_on(&mut self, ids: Vec<ItemId>) {
        self.flush_active_draft_note();
        self.list.end_inline_edit();
        if !ids.is_empty() {
            let resolved = find_items(&self.db, &self.items, &[], &ids);
            let stored: Vec<ItemId> = resolved
                .iter()
                .filter(|item| item.id.is_stored())
                .map(|item| item.id)
                .collect();
            self.focus = stored;
            self.focus_items = resolved;
            self.maybe_restore_draft_for_focus();
        }
    }

    fn focus_single_item(&mut self, item: Item) {
        self.clear_focus();
        if item.id.is_stored() {
            self.focus = vec![item.id];
        }
        self.focus_items = vec![item];
    }

    fn focus_resolved(&mut self, resolved: Vec<Item>) {
        self.clear_focus();
        let stored: Vec<ItemId> = resolved
            .iter()
            .filter(|item| item.id.is_stored())
            .map(|item| item.id)
            .collect();
        if !stored.is_empty() {
            self.focus = stored;
        }
        self.focus_items = resolved;
    }

    fn focus_chips(&mut self, mut resolved: Vec<Item>) {
        if resolved.len() == 1 {
            if let Some(only) = resolved.pop() {
                self.focus_single_item(only);
            }
        } else if !resolved.is_empty() {
            self.focus_resolved(resolved);
        }
    }

    pub(crate) fn focus_tag(&mut self, tag: &TypedTag) {
        self.focus_tags(std::slice::from_ref(tag));
    }

    pub(crate) fn focus_tags(&mut self, tags: &[TypedTag]) {
        let resolved = tags
            .iter()
            .map(|tag| {
                self.db
                    .find_tag_item(tag)
                    .unwrap_or_else(|| virtual_tag_item(tag))
            })
            .collect();
        self.focus_chips(resolved);
    }

    pub(crate) fn focus_type(&mut self, tag_type: &TagType) {
        self.focus_types(std::slice::from_ref(tag_type));
    }

    pub(crate) fn focus_types(&mut self, types: &[TagType]) {
        let resolved = types
            .iter()
            .map(|tag_type| {
                self.db
                    .find_type_item(tag_type)
                    .unwrap_or_else(|| virtual_type_item(tag_type))
            })
            .collect();
        self.focus_chips(resolved);
    }

    pub(super) fn toggle_stage_pin(&mut self, id: StageId) {
        match self.staged.toggle_pin_by_id(id) {
            Some(true) => self.note("仮置きへ固定しました"),
            Some(false) => self.note("一時配置へ戻しました"),
            None => {}
        }
    }

    pub(super) fn demote_focused_stage_if_pinned(&mut self) {
        if let Some(staged) = staged_for_focus(&self.focused_items()) {
            self.staged.demote_staged(&staged);
        }
    }

    pub(super) fn toggle_focused_stage_pin(&mut self) {
        let Some(staged) = staged_for_focus(&self.focused_items()) else {
            return;
        };
        let pinned = self.staged.toggle_pin_staged(staged);
        let msg = if pinned {
            "仮置きへ固定しました"
        } else {
            "一時配置へ戻しました"
        };
        self.note(msg);
    }

    pub(super) fn leave(&mut self) {
        if self.delete_preview.is_some() {
            self.clear_focus();
            return;
        }
        if !self.has_focus() {
            self.clear_selection();
        }
        self.clear_focus();
    }

    pub(super) fn open_focused(&mut self) -> Outcome {
        let items = self.focused_items();
        if let [item] = items.as_slice() {
            if let Some(query) = focus_query_operand(item) {
                self.clear_focus();
                if self.delete_preview.is_some() {
                    return Ok(());
                }
                return self.set_query(&query);
            }
            let can_inline_edit =
                item_editability(item) == Editability::Editable;
            let resolved = resolve_open_app(
                &self.ui_prefs.data.open_apps,
                item,
                can_inline_edit,
            );
            if resolved == ResolvedOpenApp::BuiltinEditor {
                if self.delete_preview.is_some() {
                    return Ok(());
                }
                return self.start_inline_edit();
            }
            if let Some(path) = item_path(item) {
                let note = launch_external_app(&path, &resolved)?;
                self.note(note);
                return Ok(());
            }
        }
        let paths: Vec<String> = items
            .iter()
            .filter_map(item_path)
            .map(|path| path.display().to_string())
            .collect();
        self.note(format!("外部アプリで開く: {}", paths.join(", ")));
        Ok(())
    }
}
