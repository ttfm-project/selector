use std::path::PathBuf;

use relm4::gtk::prelude::Cast;
use ttfm::config::ConfirmMode;
use ttfm::edit::{QueryType, WriteOptions};
use ttfm::types::{ItemId, SType};
use ttfm::{Item, TypedTag};

use crate::app::{App, Outcome, StageClickOutcome, StageId, Staged};
use crate::model::decal::{
    collect_decal_entries, parse_type_query, DecalEntry, DecalEntryKind,
};
use crate::model::dir_drop::{
    analyze_dir_drop, build_copy_new_target, build_parentdir_edit,
    build_restore_path_edit, copy_type_query, item_copy_filename,
    DirDropAnalysis,
};
use crate::model::dnd::{
    resolve_drop, AttachTarget, DefDragItem, DropAction, DropItemTarget,
};
#[cfg(test)]
pub(crate) use crate::model::dnd::{
    should_auto_demote_stage_drop, side_filter_drop_target,
    side_tag_drop_action, staged_payload_id, SideTagAction,
};
use crate::model::drop_plan::{drop_branches, merged};
use crate::model::query::apply_func_to_block;
use crate::model::rank_adjust::{apply_edit_rank_boost, now_unix_secs};
use crate::model::tags::{id_query, is_editable, item_title, tag_text};
use crate::ui::decal_dialog::{
    build_decal_modal_form, build_dir_drop_modal_form, DecalSide, DirDropChoice,
};
use crate::ui::dialogs::Prompt;
use crate::ui::dnd::{Payload, Zone};
use crate::ui::identicon::item_card_tab_content;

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

    pub(crate) fn stage_add_to_selection(&mut self, id: StageId) -> Outcome {
        let Some(Staged::Items(items)) = self.staged.get(id).cloned() else {
            return Ok(());
        };
        let ids: Vec<ItemId> = items.into_iter().map(|(id, _)| id).collect();
        let missing = missing_item_ids(&self.items, &ids);
        if missing.is_empty() {
            let added = self.list.select_ids_add(&ids);
            if added == 0 {
                self.note("現在の一覧に該当するアイテムがありません");
            }
            return Ok(());
        }
        if self.query.error.is_some() {
            return Err("構文エラー中はクエリへ追加できません".into());
        }
        let prev = self.list.selected();
        let operands: Vec<String> =
            missing.iter().map(|mid| id_query(&[*mid])).collect();
        let next = self.query.appended_chain_with("|", &operands);
        self.set_query(&next)?;
        let combined = merge_selection_ids(&prev, &ids);
        let selected = self.list.select_ids_add(&combined);
        if selected == 0 {
            self.note("現在の一覧に該当するアイテムがありません");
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

    fn resolve_def_item(&self, def: &DefDragItem) -> Option<Item> {
        match def {
            DefDragItem::Tag { tag, .. } => self.db.find_tag_item(tag),
            DefDragItem::Type { tag_type, .. } => {
                self.db.find_type_item(tag_type)
            }
        }
    }

    fn resolve_target_def_item(&self, target: &DropItemTarget) -> Option<Item> {
        match target {
            DropItemTarget::TagDef { tag, .. } => self.db.find_tag_item(tag),
            DropItemTarget::TypeDef { tag_type, .. } => {
                self.db.find_type_item(tag_type)
            }
            DropItemTarget::Normal(_) => None,
        }
    }

    fn build_decal_side(&self, items: &[Item]) -> DecalSide {
        match items {
            [only] => DecalSide::Single {
                title: item_title(only),
                icon: self.list.item_main_icon_widget(only, 32),
                kind_icon: Some(item_card_tab_content(only, 13).upcast()),
            },
            many => DecalSide::Stack {
                titles: many.iter().map(item_title).collect(),
            },
        }
    }

    fn query_touches_rank(type_query: &str) -> bool {
        let Ok(parsed) = parse_type_query(type_query) else {
            return false;
        };
        let rank_entry = DecalEntry {
            kind: DecalEntryKind::Tag(TypedTag::new(SType::Rank, 0_i64)),
            display: String::new(),
            explicit_only: false,
            is_special: false,
        };
        parsed.matches_entry(&rank_entry)
    }

    fn apply_decal_query(
        &mut self,
        from_query: &str,
        type_query: &str,
        to_query: &str,
        to_ids: &[ItemId],
        boost_normal_targets: bool,
    ) -> Outcome {
        let mut prompt = Prompt(&self.modal);
        let opts = WriteOptions::interactive().on_confirm(ConfirmMode::Never);
        let res = self
            .db
            .decal_with_options(
                from_query,
                type_query,
                to_query,
                opts,
                &mut prompt,
            )
            .map_err(|e| format!("タグのコピーに失敗しました: {e}"))?;
        if res.updated == 0 {
            self.note("コピーは適用されませんでした");
            return Ok(());
        }
        if boost_normal_targets
            && !to_ids.is_empty()
            && !Self::query_touches_rank(type_query)
        {
            if let Err(err) =
                apply_edit_rank_boost(&self.db, to_ids, now_unix_secs())
            {
                self.note(format!(
                    "タグをコピーしました ({} 件更新 / ランク更新失敗: {err})",
                    res.updated
                ));
                self.reload()?;
                return Ok(());
            }
        }
        self.clear_selection_if_unfocused();
        self.reload()?;
        self.note(format!("タグをコピーしました ({} 件更新)", res.updated));
        Ok(())
    }

    fn execute_dir_move(&mut self, analysis: &DirDropAnalysis) -> Outcome {
        let mut updated = 0usize;
        let opts =
            || WriteOptions::interactive().on_confirm(ConfirmMode::Never);
        let mut prompt = Prompt(&self.modal);
        if !analysis.move_relocate_ids.is_empty() {
            let search = id_query(&analysis.move_relocate_ids);
            let edit = build_parentdir_edit(&analysis.dest_dir);
            let res = self
                .db
                .edit_with_options(
                    &search,
                    Some(&edit),
                    QueryType::Tag,
                    opts(),
                    &mut prompt,
                )
                .map_err(|e| format!("移動に失敗しました: {e}"))?;
            updated += res.updated;
        }
        for (id, dest_path) in &analysis.move_itemfile_targets {
            let search = id_query(&[*id]);
            let edit = build_restore_path_edit(dest_path);
            let res = self
                .db
                .edit_with_options(
                    &search,
                    Some(&edit),
                    QueryType::Tag,
                    opts(),
                    &mut prompt,
                )
                .map_err(|e| format!("移動に失敗しました: {e}"))?;
            updated += res.updated;
        }
        if updated == 0 {
            self.note("移動は適用されませんでした");
            return Ok(());
        }
        self.clear_selection_if_unfocused();
        self.reload()?;
        self.note(format!("ファイルを移動しました ({updated} 件)"));
        Ok(())
    }

    fn execute_dir_copy(
        &mut self,
        from_items: &[Item],
        analysis: &DirDropAnalysis,
        inherit_tags: bool,
    ) -> Outcome {
        let tq = copy_type_query(inherit_tags);
        let opts =
            || WriteOptions::interactive().on_confirm(ConfirmMode::Never);
        let mut prompt = Prompt(&self.modal);
        let mut updated = 0usize;
        for id in &analysis.copy_source_ids {
            let Some(item) = from_items.iter().find(|it| it.id == *id) else {
                continue;
            };
            let Some(filename) = item_copy_filename(item) else {
                continue;
            };
            let from_q = id_query(&[*id]);
            let to_q = build_copy_new_target(&analysis.dest_dir, &filename);
            let res = self
                .db
                .decal_with_options(&from_q, tq, &to_q, opts(), &mut prompt)
                .map_err(|e| format!("コピーに失敗しました: {e}"))?;
            updated += res.updated;
        }
        if updated == 0 {
            self.note("コピーは適用されませんでした");
            return Ok(());
        }
        self.clear_selection_if_unfocused();
        self.reload()?;
        self.note(format!("ファイルをコピーしました ({updated} 件)"));
        Ok(())
    }

    fn run_dir_drop_modal(
        &mut self,
        from_items: &[Item],
        to_items: &[Item],
        analysis: DirDropAnalysis,
    ) -> Outcome {
        let to_ids: Vec<ItemId> = to_items.iter().map(|i| i.id).collect();
        let decal_entries = collect_decal_entries(from_items, &to_ids);
        let form = build_dir_drop_modal_form(
            || {
                (
                    self.build_decal_side(from_items),
                    self.build_decal_side(to_items),
                )
            },
            &analysis,
            &decal_entries,
            &self.modal,
        );
        if self.modal.run_custom_card(&form.root, true, None).is_none() {
            return Ok(());
        }
        match form.resolve_choice()? {
            None => Ok(()),
            Some(DirDropChoice::Move) => self.execute_dir_move(&analysis),
            Some(DirDropChoice::Copy { inherit_tags }) => {
                self.execute_dir_copy(from_items, &analysis, inherit_tags)
            }
            Some(DirDropChoice::Decal(type_query)) => {
                let from_ids: Vec<ItemId> =
                    from_items.iter().map(|i| i.id).collect();
                self.apply_decal_query(
                    &id_query(&from_ids),
                    &type_query,
                    &id_query(&to_ids),
                    &to_ids,
                    true,
                )
            }
        }
    }

    fn handle_items_to_items_drop(
        &mut self,
        from: Vec<ItemId>,
        to_ids: Vec<ItemId>,
    ) -> Outcome {
        let to_ids: Vec<ItemId> =
            to_ids.into_iter().filter(|id| !from.contains(id)).collect();
        if from.is_empty() || to_ids.is_empty() {
            return Ok(());
        }
        let from_items = self.found(&from);
        let to_items = self.found(&to_ids);
        if let Some(analysis) = analyze_dir_drop(&from_items, &to_items) {
            if analysis.has_file_action() {
                return self.run_dir_drop_modal(
                    &from_items,
                    &to_items,
                    analysis,
                );
            }
        }
        self.run_decal_modal(
            &from_items,
            &id_query(&from),
            &to_items,
            &id_query(&to_ids),
            &to_ids,
            true,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn run_decal_modal(
        &mut self,
        from_items: &[Item],
        from_query: &str,
        to_items: &[Item],
        to_query: &str,
        to_ids: &[ItemId],
        boost_normal_targets: bool,
    ) -> Outcome {
        let entries = collect_decal_entries(from_items, to_ids);
        if entries.is_empty() {
            self.note("コピー可能なタグがありません");
            return Ok(());
        }
        let from_side = self.build_decal_side(from_items);
        let to_side = self.build_decal_side(to_items);
        let form =
            build_decal_modal_form(&from_side, &to_side, &entries, &self.modal);
        let answer = self.modal.ask_inline_actions(
            "タグのコピー",
            &form.root,
            "コピー",
            "キャンセル",
            false,
            true,
        );
        if answer.is_none() {
            return Ok(());
        }
        let type_query = form.effective_query()?;
        self.apply_decal_query(
            from_query,
            &type_query,
            to_query,
            to_ids,
            boost_normal_targets,
        )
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
            DropAction::AttachTagsToDef { target, tags } => {
                if tags.iter().any(|t| !is_editable(&t.tag_type())) {
                    return Err("システム管理タグは付与できません".into());
                }
                let Some(query) = target.def_query() else {
                    return Err("定義アイテムが見つかりません".into());
                };
                let edit =
                    tags.iter().map(tag_text).collect::<Vec<_>>().join(" ");
                let mut prompt = Prompt(&self.modal);
                let res = self
                    .db
                    .edit(&query, Some(&edit), QueryType::Tag, &mut prompt)
                    .map_err(|e| format!("編集に失敗しました: {e}"))?;
                if res.updated == 0 {
                    self.note("編集は適用されませんでした");
                    return Ok(());
                }
                self.reload()?;
                self.note(format!(
                    "タグを付与しました ({} 件更新)",
                    res.updated
                ));
                Ok(())
            }
            DropAction::DecalItems { from, to } => {
                let to_ids = self.drag_targets(to);
                self.handle_items_to_items_drop(from, to_ids)
            }
            DropAction::DecalItemList { from, to } => {
                self.handle_items_to_items_drop(from, to)
            }
            DropAction::DecalDefs { from, to } => {
                let from_items: Vec<Item> = from
                    .iter()
                    .filter_map(|d| self.resolve_def_item(d))
                    .collect();
                let Some(to_item) = self.resolve_target_def_item(&to) else {
                    return Err("コピー先の定義アイテムが見つかりません".into());
                };
                let Some(to_query) = to.def_query() else {
                    return Err("コピー先の定義アイテムが見つかりません".into());
                };
                let from_query = from
                    .iter()
                    .map(DefDragItem::def_query)
                    .collect::<Vec<_>>()
                    .join(" | ");
                let to_ids = [to_item.id];
                self.run_decal_modal(
                    &from_items,
                    &from_query,
                    &[to_item],
                    &to_query,
                    &to_ids,
                    false,
                )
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

fn missing_item_ids(loaded: &[Item], wanted: &[ItemId]) -> Vec<ItemId> {
    let mut missing = Vec::new();
    for id in wanted {
        if loaded.iter().any(|item| item.id == *id) || missing.contains(id) {
            continue;
        }
        missing.push(*id);
    }
    missing
}

fn merge_selection_ids(prev: &[ItemId], added: &[ItemId]) -> Vec<ItemId> {
    let mut out = prev.to_vec();
    for id in added {
        if !out.contains(id) {
            out.push(*id);
        }
    }
    out
}

fn gtk_label(text: &str) -> relm4::gtk::Label {
    relm4::gtk::Label::new(Some(text))
}

#[cfg(test)]
mod tests {
    use ttfm::types::ItemId;
    use ttfm::{Item, ItemKind};

    use super::{merge_selection_ids, missing_item_ids};
    use crate::model::query::QueryBar;

    #[test]
    fn missing_and_merge_selection_ids_dedup_and_preserve_order() {
        let loaded = vec![
            Item::new_empty(ItemId::Stored(1), ItemKind::File),
            Item::new_empty(ItemId::Stored(2), ItemKind::File),
        ];
        let wanted = [
            ItemId::Stored(2),
            ItemId::Stored(3),
            ItemId::Stored(3),
            ItemId::Stored(4),
        ];
        assert_eq!(
            missing_item_ids(&loaded, &wanted),
            vec![ItemId::Stored(3), ItemId::Stored(4)]
        );
        assert!(missing_item_ids(&loaded, &[ItemId::Stored(1)]).is_empty());

        let merged = merge_selection_ids(
            &[ItemId::Stored(1), ItemId::Stored(2)],
            &[ItemId::Stored(2), ItemId::Stored(3), ItemId::Stored(4)],
        );
        assert_eq!(
            merged,
            vec![
                ItemId::Stored(1),
                ItemId::Stored(2),
                ItemId::Stored(3),
                ItemId::Stored(4),
            ]
        );

        let bar = QueryBar::new("project:alpha");
        let next = bar.appended_chain_with("|", &["item_id:3".into()]);
        assert_eq!(next, "project:alpha | item_id:3");
    }
}
