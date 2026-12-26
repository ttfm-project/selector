use std::path::PathBuf;

use ttfm::types::ItemId;

use crate::app::{App, Outcome, StageClickOutcome, StageId, Staged};
use crate::model::dnd::{resolve_drop, AttachTarget, DropAction};
#[cfg(test)]
pub(crate) use crate::model::dnd::{
    should_auto_demote_stage_drop, side_filter_drop_target,
    side_tag_drop_action, staged_payload_id, SideTagAction,
};
use crate::model::drop_plan::{drop_branches, merged};
use crate::model::query::apply_func_to_block;
use crate::model::tags::{id_query, item_title};
use crate::ui::dnd::{Payload, Zone};

impl App {
    pub(crate) fn stage(&mut self, entry: Staged) {
        self.staged.push_explicit(entry);
    }

    fn unstage(&mut self, id: StageId) {
        if let Some(text) = self.staged.remove_by_id(id) {
            self.note(format!("仮置きから除去しました: {text}"));
        }
    }

    pub(crate) fn item_title_by_id(&self, id: ItemId) -> String {
        if let Some(item) = self.items.iter().find(|item| item.id == id) {
            return item_title(item);
        }
        // DB 補完取得に失敗した場合は識別子文字列へフォールバックする。
        let fetched = self.db.items(&id_query(&[id])).ok();
        fetched
            .and_then(|list| list.first().map(item_title))
            .unwrap_or_else(|| id.to_string())
    }

    fn apply_query_to(&mut self, ids: &[ItemId]) -> Outcome {
        if self.query.error.is_some() {
            return Err("構文エラー中はドロップ操作を実行できません".into());
        }
        let branches = drop_branches(&self.query.committed)
            .map_err(|error| format!("クエリを解釈できません: {error}"))?;
        let branch = match branches.as_slice() {
            [] => {
                self.note("付与・削除可能なタグ条件がありません");
                return Ok(());
            }
            [only] => only.clone(),
            many => {
                let mut labels: Vec<String> =
                    many.iter().map(|branch| branch.label()).collect();
                labels.push("すべての分岐を適用する".to_string());
                let hint = gtk_label("反映する OR 分岐を選択してください");
                let title = "OR 条件タグ付与の選択";
                match self.modal.ask(title, &hint, &labels) {
                    None => return Ok(()),
                    Some(index) if index == many.len() => merged(many),
                    Some(index) => many[index].clone(),
                }
            }
        };
        self.edit_tags(ids, &branch.add, &branch.remove)
    }

    pub(crate) fn files_dropped(&mut self, paths: Vec<PathBuf>) -> Outcome {
        let lookup =
            |error: anyhow::Error| format!("登録状況を確認できません: {error}");
        let mut ids = self.db.ids_of(&paths).map_err(lookup)?;
        if ids.len() < paths.len() {
            let names: Vec<String> =
                paths.iter().map(|p| p.display().to_string()).collect();
            let text =
                format!("{}\nを indexing して登録しますか？", names.join("\n"));
            let title = "未登録ファイルの追加";
            if self.modal.ask_text(title, &text, &["登録"]).is_none() {
                return Ok(());
            }
            let registered = self.db.register(&paths);
            ids = registered
                .map_err(|error| format!("登録に失敗しました: {error}"))?;
            self.reload()?;
        }
        self.apply_query_to(&ids)
    }

    pub(crate) fn staged_clicked(&mut self, id: StageId) -> Outcome {
        match self.staged.click_stage(id) {
            StageClickOutcome::Missing
            | StageClickOutcome::BoostedOnly { .. } => return Ok(()),
            StageClickOutcome::OpenPinned
            | StageClickOutcome::BoostedAndOpen { .. } => {}
        }
        let Some(entry) = self.staged.get(id).cloned() else {
            return Ok(());
        };
        match entry {
            Staged::Items(items) => {
                let ids: Vec<ItemId> =
                    items.into_iter().map(|(id, _)| id).collect();
                self.focus_on(ids);
            }
            Staged::Tags(tags) => match tags.as_slice() {
                [tag] => self.focus_tag(tag),
                many if !many.is_empty() => self.focus_tags(many),
                _ => {}
            },
            Staged::Types(types) => match types.as_slice() {
                [tag_type] => self.focus_type(tag_type),
                many if !many.is_empty() => self.focus_types(many),
                _ => {}
            },
        }
        Ok(())
    }

    fn favorite_query(&self, index: usize) -> Option<String> {
        self.favorites
            .entries
            .get(index)
            .map(|entry| entry.query.clone())
    }

    fn resolve_attach_target(&self, target: AttachTarget) -> Vec<ItemId> {
        match target {
            AttachTarget::Explicit(ids) => ids,
            AttachTarget::Center => self.targets(),
            AttachTarget::Drag(id) => self.drag_targets(id),
            AttachTarget::Inspector => self.inspector_targets(),
        }
    }

    fn execute_drop_action(&mut self, action: DropAction) -> Outcome {
        match action {
            DropAction::DeleteItems(ids) => self.delete(&ids),
            DropAction::Unstage(id) => {
                self.unstage(id);
                Ok(())
            }
            DropAction::DeleteBlock(index) => self.delete_block(index),
            DropAction::RemoveCut(id) => {
                self.side.remove_cut_type(id);
                Ok(())
            }
            DropAction::RemoveInspectorTags(tags) => self.remove_tags(&tags),
            DropAction::DeleteLibraryTags(tags) => {
                self.start_delete_library_tags(&tags)
            }
            DropAction::DeleteLibraryTypes(types) => {
                self.start_delete_library_types(&types)
            }
            DropAction::StageItems(ids) => {
                let count = ids.len();
                let entries: Vec<(ItemId, String)> = ids
                    .into_iter()
                    .map(|id| (id, self.item_title_by_id(id)))
                    .collect();
                self.stage(Staged::Items(entries));
                self.list.clear_selection();
                self.clear_focus();
                self.note(format!("下ペインへ仮置きしました ({count} 件)"));
                Ok(())
            }
            DropAction::PromoteStage(id) => {
                if self.staged.promote_by_id(id) {
                    self.note("仮置きへ昇格しました");
                }
                Ok(())
            }
            DropAction::StageTags { tags, from_stack } => {
                let count = tags.len();
                self.stage(Staged::Tags(tags));
                if from_stack {
                    self.side.clear_tag_selection();
                    self.note(format!("下ペインへ仮置きしました ({count} 件)"));
                }
                Ok(())
            }
            DropAction::StageTypes { types, from_stack } => {
                let count = types.len();
                self.stage(Staged::Types(types));
                if from_stack {
                    self.side.clear_type_selection();
                    self.note(format!("下ペインへ仮置きしました ({count} 件)"));
                }
                Ok(())
            }
            DropAction::SetHome(query) => self.set_home(&query),
            DropAction::PinFavorite { index, slot } => {
                self.favorites.pin_at(index, slot)
            }
            DropAction::RegisterFavorite { query, slot } => {
                self.register_favorite(&query, slot)
            }
            DropAction::UnpinFavorite(index) => self.favorites.unpin(index),
            DropAction::SetQuery(query) => self.set_query(&query),
            DropAction::AppendQueryOperands {
                operands,
                consume_func,
            } => {
                let op = self.bar.drop_join_operator();
                let next = self.query.appended_with(op, &operands);
                self.set_query(&next)?;
                self.bar.reset_join_operator();
                if consume_func {
                    self.side.consume_func_oneshot();
                }
                Ok(())
            }
            DropAction::AppendQueryIds(ids) => {
                let op = self.bar.drop_join_operator();
                let operands: Vec<String> =
                    ids.iter().map(|id| id_query(&[*id])).collect();
                let next = self.query.appended_chain_with(op, &operands);
                self.set_query(&next)?;
                self.bar.reset_join_operator();
                Ok(())
            }
            DropAction::ApplyFuncToBlock { index, func } => {
                let tokens = self.query.blocks();
                if let Some(next) = apply_func_to_block(&tokens, index, func) {
                    self.set_query(&next)?;
                    self.side.consume_func_oneshot();
                }
                Ok(())
            }
            DropAction::ApplyQueryToItems(ids) => self.apply_query_to(&ids),
            DropAction::AttachTags { target, tags } => {
                let onto = self.resolve_attach_target(target);
                self.attach_many(&onto, &tags)
            }
            DropAction::AddCutTypes(types) => {
                self.side.add_cut_types(types);
                Ok(())
            }
            DropAction::AddCutOperand { expr } => {
                self.side.add_cut_operand(expr);
                self.side.consume_func_oneshot();
                Ok(())
            }
            DropAction::ApplyFinderFilter(query) => {
                self.side.apply_finder_filter(&query);
                Ok(())
            }
            DropAction::Noop => Ok(()),
        }
    }

    pub(crate) fn dropped(&mut self, payload: Payload, zone: Zone) -> Outcome {
        let func = self.side.current_func();
        let resolution =
            resolve_drop(payload, &zone, func, |i| self.favorite_query(i))
                .map_err(String::from)?;
        self.execute_drop_action(resolution.action)?;
        if let Some(id) = resolution.demote_stage {
            self.staged.demote_by_id(id);
        }
        if let Some(id) = resolution.remove_cut {
            self.side.remove_cut_type(id);
        }
        if resolution.clear_finder {
            self.side.clear_finder_if_unpinned();
        }
        Ok(())
    }
}

fn gtk_label(text: &str) -> relm4::gtk::Label {
    relm4::gtk::Label::new(Some(text))
}
