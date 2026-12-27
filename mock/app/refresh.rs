use super::{delete_preview_banner_icon, delete_preview_banner_texts, App};
use crate::model::preview::focus_nav_for;
use crate::model::query::{analyze_query_chips, QueryBar};

impl App {
    pub(super) fn sync_mode_flags(&self, has_focus: bool, in_preview: bool) {
        self.mode.focus.set(has_focus);
        self.mode.delete_preview.set(in_preview);
        self.side.set_preview_readonly(in_preview);
        crate::ui::dnd::set_focus_active(has_focus);
        crate::ui::dnd::set_drag_blocked(in_preview);
        self.bar.set_locked(has_focus || in_preview);
    }

    pub(crate) fn refresh(&mut self) {
        self.prune_stale_all_selection();
        let has_focus = self.has_focus();
        let in_preview = self.delete_preview.is_some();
        self.sync_mode_flags(has_focus, in_preview);
        let selected_count = self.effective_selected_count();
        let all_sel_count = self
            .all_selection
            .is_valid_for(self.active_query(), self.db.epoch())
            .then_some(selected_count);
        self.list.set_all_selection_count(all_sel_count);
        if let Some(preview) = &self.delete_preview {
            if let Some(query) = &preview.preview_query {
                self.bar.show(&QueryBar::new(query));
            } else {
                self.bar.show(&self.query);
            }
            let icon = delete_preview_banner_icon(&preview.target);
            let (btn_text, detail, can_confirm) = delete_preview_banner_texts(
                &preview.target,
                preview.summary,
                selected_count,
            );
            self.list.show_delete_preview(Some((
                icon,
                &btn_text,
                &detail,
                can_confirm,
            )));
        } else {
            self.bar.show(&self.query);
            self.list.show_delete_preview(None);
        }
        let focused = self.focused_items();
        let stage_pin = self.focused_stage_pin(&focused);
        self.list
            .set_focus_preview_modes(&self.ui_prefs.data.focus_preview_modes);
        self.list.set_focus_preview_enabled(
            &self.ui_prefs.data.focus_preview_enabled,
        );
        self.list
            .set_focus_text_font_size(self.ui_prefs.data.focus_text_font_size);
        self.list
            .set_open_app_overrides(&self.ui_prefs.data.open_apps);
        self.list
            .set_view_menu_collapsed(self.ui_prefs.data.view_menu_collapsed);
        self.list.set_grid_size(self.ui_prefs.data.grid_card_size);
        self.list.set_list_size(self.ui_prefs.data.list_card_size);
        self.list
            .set_icon_mode(self.ui_prefs.data.item_icon_mode.clone());
        self.list
            .set_default_item_icons(&self.ui_prefs.data.default_item_icons);
        self.list
            .set_thumb_display_modes(&self.ui_prefs.data.thumb_display_modes);
        self.list
            .set_thumb_text_font_size(self.ui_prefs.data.thumb_text_font_size);
        self.list.set_list_columns(&self.ui_prefs.data.list_columns);
        self.list
            .set_list_column_widths(&self.ui_prefs.data.list_column_widths);
        self.list.set_favorites(&self.favorites);
        self.list.set_focus_nav(focus_nav_for(
            &self.items,
            &focused,
            self.has_more,
        ));
        self.list.show(
            self.list_view,
            in_preview,
            &focused,
            stage_pin,
            self.missing.clone(),
        );
        let was_focused = self.side.is_focused();
        if has_focus && !was_focused {
            self.selected_tags.clear();
        }
        let query_chips = analyze_query_chips(self.active_query());
        self.side.set_focused(has_focus);
        self.side.set_preview_readonly(in_preview);
        self.side.sync_query_chips(&query_chips);
        if !has_focus && !in_preview {
            self.selected_tags = query_chips.or_tags;
            if was_focused {
                self.sync_staged_or_chips();
            }
        }
        let targets = self.inspector_targets();
        let tags = self.target_tags(&targets);
        self.side
            .show_inspector(targets.len(), tags, self.tags_epoch);
        self.side.show_stage(&self.staged, in_preview);
        self.left_pane.show(&self.favorites, &self.query);
    }
}
