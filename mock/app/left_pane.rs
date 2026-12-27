use super::{App, LeftPaneMsg, Outcome};
use crate::model::db::PAGE_SIZE;
use crate::model::pane_layout::PaneSplit;
use crate::model::query::normalized;

impl App {
    fn registered(&self, index: usize) {
        let query = &self.favorites.entries[index].query;
        self.note(format!("お気に入りに登録: {query}"));
        self.left_pane.reveal_favorite(index);
        self.left_pane.flash_favorite(index);
    }

    fn add_favorite(&mut self, query: &str, slot: Option<usize>) -> Outcome {
        let index = self.favorites.add(query, slot)?;
        self.registered(index);
        Ok(())
    }

    pub(crate) fn register_favorite(
        &mut self,
        query: &str,
        slot: Option<usize>,
    ) -> Outcome {
        let existing = self.favorites.registration_index(query);
        match existing.zip(slot) {
            Some((index, _)) => self.favorites.pin_at(index, slot),
            None => self.add_favorite(query, slot),
        }
    }

    fn toggle_favorite(&mut self, query: &str) -> Outcome {
        let query = normalized(query);
        let removed = format!("お気に入りから削除: {query}");
        match self.favorites.toggle_current(query)? {
            Some(index) => self.registered(index),
            None => self.note(removed),
        }
        Ok(())
    }

    pub(crate) fn set_home(&mut self, query: &str) -> Outcome {
        self.favorites.set_home(query)?;
        let home = self.favorites.home_query();
        self.note(format!("ホームを設定: {home}"));
        Ok(())
    }

    fn finish_history_step(&mut self, changed: bool) -> Outcome {
        if !changed {
            return Ok(());
        }
        self.leave();
        self.clear_selection();
        self.note(format!("クエリ実行: {}", self.query.committed));
        self.search(PAGE_SIZE)
    }

    fn select_history(&mut self, age: usize) -> Outcome {
        let changed = self.query.select_history(age)?;
        if !changed {
            self.clear_focus();
            return Ok(());
        }
        self.finish_history_step(true)
    }

    pub(super) fn undo_history(&mut self) -> Outcome {
        let changed = self.query.undo_history()?;
        self.finish_history_step(changed)
    }

    pub(super) fn redo_history(&mut self) -> Outcome {
        let changed = self.query.redo_history()?;
        self.finish_history_step(changed)
    }

    fn scroll_history(&mut self, delta: isize, visible_rows: usize) -> Outcome {
        self.query.scroll_history(delta, visible_rows)
    }

    fn start_rename(&self, index: usize) -> Outcome {
        self.left_pane.begin_rename(index);
        Ok(())
    }

    fn open_icon_picker(&self, index: usize) -> Outcome {
        self.left_pane.open_icon_picker(index);
        Ok(())
    }

    fn open_history_icon_picker(&self, query: &str) -> Outcome {
        self.left_pane.open_history_icon_picker(query);
        Ok(())
    }

    fn set_icon(&mut self, query: &str, icon: Option<String>) -> Outcome {
        match icon {
            Some(icon) => self.favorites.set_query_theme_icon(query, &icon),
            None => self.favorites.clear_query_icon(query),
        }
    }

    fn select_pin_set(&mut self, index: usize) -> Outcome {
        let prev = self.favorites.active_pin_set();
        let next = self.favorites.select_pin_set(index)?;
        if let Err(error) = self.ui_prefs.set_active_pin_set(next) {
            self.favorites.clamp_active_pin_set(prev);
            return Err(error);
        }
        self.left_pane.reset_pinned_scroll();
        Ok(())
    }

    fn step_pin_set(&mut self, delta: isize) -> Outcome {
        let prev = self.favorites.active_pin_set();
        let Some(next) = self.favorites.step_pin_set(delta) else {
            return Ok(());
        };
        if let Err(error) = self.ui_prefs.set_active_pin_set(next) {
            self.favorites.clamp_active_pin_set(prev);
            return Err(error);
        }
        self.left_pane.reset_pinned_scroll();
        Ok(())
    }

    fn create_pin_set(&mut self) -> Outcome {
        let next = self.favorites.create_pin_set()?;
        self.left_pane.reset_pinned_scroll();
        self.ui_prefs.set_active_pin_set(next)
    }

    fn start_rename_pin_set(&self) -> Outcome {
        self.left_pane.begin_rename_pin_set();
        Ok(())
    }

    fn open_pin_set_icon_picker(&self) -> Outcome {
        self.left_pane.open_pin_set_icon_picker();
        Ok(())
    }

    fn set_pin_set_icon(
        &mut self,
        index: usize,
        icon: Option<String>,
    ) -> Outcome {
        match icon {
            Some(icon) => self.favorites.set_pin_set_theme_icon(index, &icon),
            None => self.favorites.clear_pin_set_icon(index),
        }
    }

    fn delete_pin_set(&mut self, index: usize) -> Outcome {
        let next = self.favorites.delete_pin_set(index)?;
        self.left_pane.reset_pinned_scroll();
        self.ui_prefs.set_active_pin_set(next)
    }

    fn set_left_pane_split(&mut self, split: PaneSplit) -> Outcome {
        match split.is_custom() {
            true => self.ui_prefs.set_split(split)?,
            false => self.ui_prefs.reset_split()?,
        }
        self.left_pane.set_split(split);
        Ok(())
    }

    pub(super) fn handle_left_pane(&mut self, msg: LeftPaneMsg) -> Outcome {
        match msg {
            LeftPaneMsg::SelectHistory(age) => self.select_history(age),
            LeftPaneMsg::ScrollHistory(d, n) => self.scroll_history(d, n),
            LeftPaneMsg::ToggleFavorite(query) => self.toggle_favorite(&query),
            LeftPaneMsg::RegisterFavorite(q, slot) => {
                self.register_favorite(&q, slot)
            }
            LeftPaneMsg::RemoveFavorite(i) => self.favorites.remove(i),
            LeftPaneMsg::PinFavorite(i, slot) => self.favorites.pin_at(i, slot),
            LeftPaneMsg::UnpinFavorite(i) => self.favorites.unpin(i),
            LeftPaneMsg::RenameFavorite(i, name) => {
                self.favorites.set_name(i, &name)
            }
            LeftPaneMsg::StartRenameFavorite(i) => self.start_rename(i),
            LeftPaneMsg::SetQueryIcon(q, icon) => self.set_icon(&q, icon),
            LeftPaneMsg::SetQuerySymbol(q, raw) => {
                self.favorites.set_query_symbol(&q, &raw)
            }
            LeftPaneMsg::OpenIconPicker(i) => self.open_icon_picker(i),
            LeftPaneMsg::OpenHistoryIconPicker(q) => {
                self.open_history_icon_picker(&q)
            }
            LeftPaneMsg::SelectPinSet(i) => self.select_pin_set(i),
            LeftPaneMsg::StepPinSet(d) => self.step_pin_set(d),
            LeftPaneMsg::CreatePinSet => self.create_pin_set(),
            LeftPaneMsg::StartRenamePinSet => self.start_rename_pin_set(),
            LeftPaneMsg::RenamePinSet(i, name) => {
                self.favorites.rename_pin_set(i, &name)
            }
            LeftPaneMsg::OpenPinSetIconPicker => {
                self.open_pin_set_icon_picker()
            }
            LeftPaneMsg::SetPinSetIcon(i, icon) => {
                self.set_pin_set_icon(i, icon)
            }
            LeftPaneMsg::SetPinSetSymbol(i, raw) => {
                self.favorites.set_pin_set_symbol(i, &raw)
            }
            LeftPaneMsg::DeletePinSet(i) => self.delete_pin_set(i),
            LeftPaneMsg::StartEditHome => {
                self.left_pane.start_home_edit();
                Ok(())
            }
            LeftPaneMsg::SetHome(query) => self.set_home(&query),
            LeftPaneMsg::TogglePaneFocus(area) => {
                self.left_pane.toggle_focus(area);
                Ok(())
            }
            LeftPaneMsg::SetLeftPaneSplit(split) => {
                self.set_left_pane_split(split)
            }
        }
    }
}
