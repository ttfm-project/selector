use ttfm::types::SType;
use ttfm::{ItemKind, SearchOptions, SearchResponse, TagType, TypedTag};

use super::{
    App, ChipTarget, LoadedQuery, Outcome, QueryApplyMode, SingleChip,
};
use crate::domain::db::refresh_focus_items_from;
use crate::domain::db::PAGE_SIZE;
use crate::domain::prefs::ClickMode;
use crate::domain::tags::{definition_key, is_droppable, parse_tag};
use crate::query_bar::{
    analyze_query_chips, blocks, delete_block, is_operator, normalized,
    remove_and_tag, remove_and_type, remove_diff_tag, remove_diff_type,
    remove_func_tag, remove_func_type, remove_nest_type, remove_or_tag,
    remove_or_type, ChipQueryRole, QueryBar, QueryFunc, STAR_QUERY,
};

pub(super) fn commit_draft_into(bar: &mut QueryBar) -> Option<String> {
    let draft = bar.draft.clone();
    if normalized(&draft) == bar.committed {
        let committed = bar.committed.clone();
        bar.set_draft(&committed);
        return None;
    }
    Some(draft)
}

fn tag_in_query(token: &str) -> Option<TypedTag> {
    let tag = parse_tag(token)?;
    let tag = if tag.tag_type() == TagType::from(SType::TypedTag) {
        parse_tag(&tag.label.as_str())?
    } else {
        tag
    };
    is_droppable(&tag).then_some(tag)
}

impl App {
    pub(crate) fn active_query(&self) -> &str {
        self.delete_preview
            .as_ref()
            .and_then(|p| p.preview_query.as_deref())
            .unwrap_or(&self.query.committed)
    }

    fn page(&self, offset: usize, n: usize) -> Result<SearchResponse, String> {
        let options = SearchOptions {
            n: Some(n),
            offset: Some(offset),
            order: self.list.order(),
            ..Default::default()
        };
        let found = self.db.search(self.active_query(), options);
        found.map_err(|error| format!("検索に失敗しました: {error}"))
    }

    pub(super) fn prune_stale_all_selection(&mut self) {
        if self.all_selection.active
            && !self
                .all_selection
                .is_valid_for(self.active_query(), self.db.epoch())
        {
            self.clear_selection();
        }
    }

    pub(super) fn search(&mut self, n: usize) -> Outcome {
        let query = self.active_query().to_string();
        let order = self.list.order();
        let db_epoch = self.db.epoch();
        let response = self.page(0, n)?;
        self.items = response.results;
        self.items_dirty = false;
        self.empty_create_cache = None;
        self.has_more = response.has_more;
        self.loaded_query = Some(LoadedQuery {
            query,
            order,
            db_epoch,
        });
        self.list.set_items(&self.items, self.has_more);
        self.prune_stale_all_selection();
        self.missing = if self.delete_preview.is_some() {
            None
        } else {
            self.missing_tag()
        };
        Ok(())
    }

    pub(crate) fn can_reload_focus_only(
        &self,
        item_deletion_possible: bool,
    ) -> bool {
        self.has_focus()
            && !item_deletion_possible
            && self.delete_preview.is_none()
            && matches!(self.active_query().trim(), "*" | "*:*")
            && self
                .focus_items
                .iter()
                .all(|i| !matches!(i.item_kind, ItemKind::Tag | ItemKind::Type))
    }

    pub(crate) fn reload_focus_only(
        &mut self,
        bump_tags_epoch: bool,
    ) -> Outcome {
        if bump_tags_epoch {
            self.tags_epoch += 1;
        }
        if !self.focus_items.is_empty() {
            let (ids, items) =
                refresh_focus_items_from(&self.db, &self.focus_items, &[]);
            for refreshed in &items {
                if let Some(slot) =
                    self.items.iter_mut().find(|i| i.id == refreshed.id)
                {
                    *slot = refreshed.clone();
                }
            }
            self.focus = ids;
            self.focus_items = items;
        }
        self.items_dirty = true;
        Ok(())
    }

    pub(crate) fn reload_inner(&mut self, bump_tags_epoch: bool) -> Outcome {
        if bump_tags_epoch {
            self.tags_epoch += 1;
        }
        self.empty_create_cache = None;
        self.search(self.items.len().max(PAGE_SIZE))?;
        if !self.focus_items.is_empty() {
            let (ids, items) = refresh_focus_items_from(
                &self.db,
                &self.focus_items,
                &self.items,
            );
            self.focus = ids;
            self.focus_items = items;
        }
        Ok(())
    }

    pub(crate) fn reload(&mut self) -> Outcome {
        self.reload_inner(true)
    }

    pub(crate) fn reload_preserving_library(&mut self) -> Outcome {
        self.reload_inner(false)
    }

    pub(super) fn handle_reload(&mut self) -> Outcome {
        self.search(PAGE_SIZE)?;
        if self.all_selection.active {
            self.list.select_all_except(&self.all_selection.excluded);
        } else {
            self.list.clear_selection();
            self.all_selection.clear();
            self.staged.sync_selected_items(Vec::new());
        }
        Ok(())
    }

    pub(super) fn next_page(&mut self) -> Outcome {
        if !self.has_more {
            return Ok(());
        }
        let prev = self.items.len();
        let response = self.page(prev, PAGE_SIZE)?;
        let added = response.results.len();
        self.items.extend(response.results);
        self.has_more = response.has_more;
        self.list.set_items(&self.items, self.has_more);
        if self.all_selection.active {
            self.list.select_range(prev as u32, added as u32);
        }
        Ok(())
    }

    fn can_keep_loaded_query(&self) -> bool {
        if self.delete_preview.is_some() {
            return false;
        }
        let Some(loaded) = &self.loaded_query else {
            return false;
        };
        loaded.matches(self.active_query(), &self.list.order(), self.db.epoch())
    }

    pub(crate) fn set_query(&mut self, text: &str) -> Outcome {
        if !self.query.submit(text)? {
            return Err("TTQL構文エラー: クエリを確認してください".into());
        }
        self.clear_focus();
        self.clear_selection();
        if let Some(warning) = self.query.take_history_warning() {
            self.note(format!(
                "クエリ実行: {} ({warning})",
                self.query.committed
            ));
        } else {
            self.note(format!("クエリ実行: {}", self.query.committed));
        }
        if self.can_keep_loaded_query() {
            return Ok(());
        }
        self.search(PAGE_SIZE)
    }

    pub(super) fn commit_draft(&mut self) -> Outcome {
        match commit_draft_into(&mut self.query) {
            Some(draft) => self.set_query(&draft),
            None => Ok(()),
        }
    }

    pub(super) fn sync_staged_or_chips(&mut self) {
        let states = analyze_query_chips(self.active_query());
        let tags = if states.or_tags.len() > 1 {
            states.or_tags
        } else {
            Vec::new()
        };
        let types = if states.or_types.len() > 1 {
            states.or_types
        } else {
            Vec::new()
        };
        self.staged.sync_selected_tags(tags);
        self.staged.sync_selected_types(types);
    }

    fn apply_tag_edit(&mut self, next: String) -> Outcome {
        let res = self.set_query(&next);
        self.sync_staged_or_chips();
        res
    }

    pub(crate) fn delete_block(&mut self, index: usize) -> Outcome {
        let next = self.query.edited(|tokens| delete_block(tokens, index));
        self.set_query(&next)
    }

    pub(super) fn apply_chip_query(
        &mut self,
        mode: QueryApplyMode,
        target: ChipTarget,
    ) -> Outcome {
        let next = match mode {
            QueryApplyMode::Replace => {
                let query = match target {
                    ChipTarget::Tags(tags) => {
                        let q = crate::stage::tags_or_query(&tags);
                        let stack =
                            if tags.len() > 1 { tags } else { Vec::new() };
                        self.staged.sync_selected_tags(stack);
                        q
                    }
                    ChipTarget::Types(types) => {
                        let q = crate::stage::types_or_query(&types);
                        let stack =
                            if types.len() > 1 { types } else { Vec::new() };
                        self.staged.sync_selected_types(stack);
                        q
                    }
                };
                return self.set_query(&query);
            }
            _ if target.is_empty() => return Ok(()),
            QueryApplyMode::And => self.query.appended_all(&target.operands()),
            QueryApplyMode::Or => self.query.appended_or(&target.operands()),
            QueryApplyMode::Diff => {
                self.query.appended_diff(&target.operands())
            }
            QueryApplyMode::Nest => {
                self.query.prepended_nest(&target.operands())
            }
        };
        self.apply_tag_edit(next)
    }

    pub(super) fn apply_func_query(
        &mut self,
        mode: ClickMode,
        operands: &[String],
    ) -> Outcome {
        if operands.is_empty() {
            return Ok(());
        }
        let next = match mode {
            ClickMode::Replace => operands.join(" | "),
            ClickMode::Or => self.query.appended_or(operands),
            ClickMode::And => self.query.appended_all(operands),
            ClickMode::Diff => self.query.appended_diff(operands),
            ClickMode::Nest => self.query.prepended_nest(operands),
        };
        self.apply_tag_edit(next)
    }

    pub(super) fn remove_chip_query(
        &mut self,
        role: ChipQueryRole,
        func: Option<QueryFunc>,
        chip: SingleChip,
    ) -> Outcome {
        let active = self.active_query();
        let next = match (func, role, chip) {
            (Some(func), _, SingleChip::Tag(tag)) => {
                remove_func_tag(active, role, func, &tag)
            }
            (Some(func), _, SingleChip::Type(ty)) => {
                remove_func_type(active, role, func, &ty)
            }
            (None, ChipQueryRole::Or, SingleChip::Tag(tag)) => {
                remove_or_tag(active, &tag)
            }
            (None, ChipQueryRole::Or, SingleChip::Type(ty)) => {
                remove_or_type(active, &ty)
            }
            (None, ChipQueryRole::And, SingleChip::Tag(tag)) => {
                remove_and_tag(active, &tag)
            }
            (None, ChipQueryRole::And, SingleChip::Type(ty)) => {
                remove_and_type(active, &ty)
            }
            (None, ChipQueryRole::Not, SingleChip::Tag(tag)) => {
                remove_diff_tag(active, &tag)
            }
            (None, ChipQueryRole::Not, SingleChip::Type(ty)) => {
                remove_diff_type(active, &ty)
            }
            (None, ChipQueryRole::Nest, SingleChip::Tag(tag)) => {
                remove_and_tag(active, &tag)
            }
            (None, ChipQueryRole::Nest, SingleChip::Type(ty)) => {
                remove_nest_type(active, &ty)
            }
        };
        self.apply_tag_edit(next)
    }

    pub(super) fn clear_side_query(&mut self) -> Outcome {
        self.selected_tags.clear();
        self.staged.sync_selected_tags(Vec::new());
        self.staged.sync_selected_types(Vec::new());
        self.demote_focused_stage_if_pinned();
        self.set_query(STAR_QUERY)
    }

    fn missing_tag(&self) -> Option<TypedTag> {
        let is_known = |tag: &TypedTag| {
            let text = tag.to_string();
            let listed = self.items.iter().any(|item| {
                item.item_kind == ItemKind::Tag && definition_key(item) == text
            });
            listed || self.db.is_known_tag_cached(tag) || self.db.knows_tag(tag)
        };
        blocks(&self.query.committed)
            .iter()
            .filter(|token| !is_operator(token))
            .filter_map(|token| tag_in_query(token))
            .find(|tag| !is_known(tag))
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

    pub(super) fn select_history(&mut self, age: usize) -> Outcome {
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

    pub(super) fn scroll_history(
        &mut self,
        delta: isize,
        visible_rows: usize,
    ) -> Outcome {
        self.query.scroll_history(delta, visible_rows)
    }
}
