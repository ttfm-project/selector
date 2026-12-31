use std::path::PathBuf;

use ttfm::config::ConfirmMode;
use ttfm::edit::{QueryType, WriteOptions};
use ttfm::types::ItemId;
use ttfm::Item;

use crate::app::{App, Outcome, StageClickOutcome, StageId, Staged};
use crate::domain::dnd::{
    drop_branches, merge_selection_ids, merged, missing_item_ids, resolve_drop,
    AttachTarget, DefDragItem, DropAction, DropItemTarget,
};
#[cfg(test)]
pub(crate) use crate::domain::dnd::{
    should_auto_demote_stage_drop, side_filter_drop_target,
    side_tag_drop_action, staged_payload_id, SideTagAction,
};
use crate::domain::rank_adjust::{
    any_item_needs_boost, apply_edit_rank_boost, apply_edit_rank_boost_items,
    now_unix_secs,
};
use crate::domain::tags::{id_query, is_editable, tag_text};
use crate::kit::dialogs::Prompt;
use crate::kit::dnd::{Payload, Zone};
use crate::operations::decal::{collect_decal_entries, query_touches_rank};
use crate::operations::decal_dialog::{
    build_decal_modal_form, build_decal_side, build_dir_drop_modal_form,
    gtk_label, DirDropChoice,
};
use crate::operations::dir_drop::{analyze_dir_drop, DirDropAnalysis};
use crate::operations::path_card::{
    is_relocate_tag, source_items_from_items, InitialFocus, OpKind,
    PathCardRequest, RealPathEnv,
};
use crate::query_bar::apply_func_to_block;

impl App {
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

    pub(crate) fn stage(&mut self, entry: Staged) {
        self.staged.push_explicit(entry);
    }

    fn unstage(&mut self, id: StageId) {
        if let Some(text) = self.staged.remove_by_id(id) {
            self.note(format!("仮置きから除去しました: {text}"));
        }
    }

    pub(crate) fn item_titles_by_ids(
        &self,
        ids: &[ItemId],
    ) -> Vec<crate::stage::StagedItem> {
        let map: std::collections::HashMap<ItemId, crate::stage::StagedItem> =
            self.found(ids)
                .into_iter()
                .map(|it| (it.id, crate::stage::StagedItem::from_item(&it)))
                .collect();
        ids.iter()
            .map(|id| {
                map.get(id).cloned().unwrap_or_else(|| {
                    crate::stage::StagedItem::new(*id, id.to_string(), false)
                })
            })
            .collect()
    }

    fn apply_query_to(&mut self, ids: &[ItemId]) -> Result<bool, String> {
        if self.query.error.is_some() {
            return Err("構文エラー中はドロップ操作を実行できません".into());
        }
        let branches = drop_branches(&self.query.committed)
            .map_err(|error| format!("クエリを解釈できません: {error}"))?;
        let branch = match branches.as_slice() {
            [] => {
                self.note("付与・削除可能なタグ条件がありません");
                return Ok(false);
            }
            [only] => only.clone(),
            many => {
                let mut labels: Vec<String> =
                    many.iter().map(|branch| branch.label()).collect();
                labels.push("すべての分岐を適用する".to_string());
                let hint = gtk_label("反映する OR 分岐を選択してください");
                let title = "OR 条件タグ付与の選択";
                match self.modal.ask(title, &hint, &labels) {
                    None => return Ok(false),
                    Some(index) if index == many.len() => merged(many),
                    Some(index) => many[index].clone(),
                }
            }
        };
        let (relocate_tags, normal_add): (Vec<_>, Vec<_>) = branch
            .add
            .into_iter()
            .partition(|tag| is_relocate_tag(&tag.tag_type()));
        if !relocate_tags.is_empty() {
            self.open_path_card_for_relocate(
                ids,
                &relocate_tags,
                &normal_add,
                &branch.remove,
            )?;
            return Ok(true);
        }
        let outcome =
            self.edit_tags_outcome(ids, &normal_add, &branch.remove)?;
        Ok(outcome.changed)
    }

    pub(crate) fn files_dropped(&mut self, paths: Vec<PathBuf>) -> Outcome {
        let lookup =
            |error: anyhow::Error| format!("登録状況を確認できません: {error}");
        let mut ids = self.db.ids_of(&paths).map_err(lookup)?;
        let mut registered_new = false;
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
            registered_new = true;
        }
        let reloaded = self.apply_query_to(&ids)?;
        if registered_new && !reloaded {
            self.reload()?;
        }
        Ok(())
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
                    items.into_iter().map(|item| item.id).collect();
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
        let ids: Vec<ItemId> = items.into_iter().map(|item| item.id).collect();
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
            .map_err(|e| format!("タグの複写に失敗しました: {e}"))?;
        if res.updated == 0 {
            self.note("複写は適用されませんでした");
            return Ok(());
        }
        if boost_normal_targets
            && !to_ids.is_empty()
            && !query_touches_rank(type_query)
        {
            let now = now_unix_secs();
            let may_copy_boost = type_query.contains('*')
                || type_query.to_ascii_lowercase().contains("selector_rank");
            let boost_res = if may_copy_boost {
                apply_edit_rank_boost(&self.db, to_ids, now)
            } else {
                match self.resolve_known_target_items(to_ids) {
                    Some(items) if any_item_needs_boost(&items) => {
                        apply_edit_rank_boost_items(&self.db, &items, now)
                    }
                    Some(_) => Ok(0),
                    None => apply_edit_rank_boost(&self.db, to_ids, now),
                }
            };
            if let Err(err) = boost_res {
                self.note(format!(
                    "タグを複写しました ({} 件更新 / ランク更新失敗: {err})",
                    res.updated
                ));
                self.reload()?;
                return Ok(());
            }
        }
        self.clear_selection_if_unfocused();
        self.reload()?;
        self.note(format!("タグを複写しました ({} 件更新)", res.updated));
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
        let eligible: Vec<Item> = from_items
            .iter()
            .filter(|it| {
                analysis.copy_source_ids.contains(&it.id)
                    || analysis.move_relocate_ids.contains(&it.id)
                    || analysis.move_abstract_item_ids.contains(&it.id)
                    || analysis
                        .move_itemfile_targets
                        .iter()
                        .any(|(id, _)| *id == it.id)
            })
            .cloned()
            .collect();
        let sources =
            source_items_from_items(&eligible, Some(&analysis.dest_dir));
        let env =
            RealPathEnv::from_db(&self.db, &eligible, Some(&analysis.dest_dir));
        let db_refresh = self.db.clone();
        let path_req = PathCardRequest {
            op: if analysis.can_move() {
                OpKind::Move
            } else {
                OpKind::Copy
            },
            show_back: true,
            initial_focus: InitialFocus::Confirm,
            sources,
            dest_dir: Some(analysis.dest_dir.clone()),
            relocate_tags: Vec::new(),
            skipped_non_file: analysis.skipped_non_file_count,
            env,
            on_refresh: Some(std::rc::Rc::new(move |paths| {
                db_refresh
                    .register(paths)
                    .map(|_| ())
                    .map_err(|e| format!("index の更新に失敗しました: {e}"))
            })),
        };
        let path_icons = match (eligible.as_slice(), to_items) {
            ([only_from], [only_to]) => (
                Some(self.list.item_main_icon_widget(only_from, 32)),
                Some(self.list.item_main_icon_widget(only_to, 32)),
            ),
            (_, [only_to]) => {
                (None, Some(self.list.item_main_icon_widget(only_to, 32)))
            }
            _ => (None, None),
        };
        let form = build_dir_drop_modal_form(
            || {
                (
                    build_decal_side(from_items, |it, sz| {
                        self.list.item_main_icon_widget(it, sz)
                    }),
                    build_decal_side(to_items, |it, sz| {
                        self.list.item_main_icon_widget(it, sz)
                    }),
                )
            },
            &analysis,
            &decal_entries,
            path_req,
            path_icons,
            &self.modal,
        );
        if self.modal.run_custom_card(&form.root, true, None).is_none() {
            return Ok(());
        }
        match form.resolve_choice()? {
            None => Ok(()),
            Some(DirDropChoice::Path(plan)) => self.execute_path_card(&plan),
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
            self.note("複写可能なタグがありません");
            return Ok(());
        }
        let from_side = build_decal_side(from_items, |it, sz| {
            self.list.item_main_icon_widget(it, sz)
        });
        let to_side = build_decal_side(to_items, |it, sz| {
            self.list.item_main_icon_widget(it, sz)
        });
        let form =
            build_decal_modal_form(&from_side, &to_side, &entries, &self.modal);
        let answer = self.modal.ask_inline_actions(
            "タグの複写",
            &form.root,
            "複写",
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
            DropAction::UntagAndReorderType {
                tags,
                ordered_types,
                insert_before,
            } => {
                let outcome = self.remove_tags_without_reload(&tags)?;
                if !outcome.changed {
                    return Ok(());
                }
                let updated_types = if let Some(first) = tags.first() {
                    self.apply_type_rank_reorder(
                        &ordered_types,
                        &first.tag_type(),
                        insert_before,
                    )?
                } else {
                    Vec::new()
                };
                let expanded_changed = if let Some(first) = tags.first() {
                    if let Some((exp, col)) =
                        self.side.plan_expand_type_group(&first.tag_type())
                    {
                        self.ui_prefs.set_side_type_overrides(
                            exp.clone(),
                            col.clone(),
                        )?;
                        self.side.set_type_overrides_deferred(&exp, &col);
                        true
                    } else {
                        false
                    }
                } else {
                    false
                };
                let in_place_ok = !expanded_changed
                    && (updated_types.is_empty()
                        || self.side.refresh_type_order(&updated_types));
                let bump_tags = outcome.library_changed || !in_place_ok;
                if self.can_reload_focus_only(outcome.may_have_deleted_items) {
                    self.reload_focus_only(bump_tags)?;
                } else {
                    self.reload_inner(bump_tags)?;
                }
                if outcome.may_have_deleted_items {
                    self.drop_missing_staged_items()?;
                }
                Ok(())
            }
            DropAction::UntagAndReorderTag {
                tags,
                ordered_tags,
                insert_before,
            } => {
                let outcome = self.remove_tags_without_reload(&tags)?;
                if !outcome.changed {
                    return Ok(());
                }
                if let Some(first) = tags.first() {
                    self.apply_tag_rank_reorder(
                        &ordered_tags,
                        first,
                        insert_before,
                    )?;
                }
                if self.can_reload_focus_only(outcome.may_have_deleted_items) {
                    self.reload_focus_only(true)?;
                } else {
                    self.reload()?;
                }
                if outcome.may_have_deleted_items {
                    self.drop_missing_staged_items()?;
                }
                Ok(())
            }
            DropAction::DeleteLibraryTags(tags) => {
                self.start_delete_library_tags(&tags)
            }
            DropAction::DeleteLibraryTypes(types) => {
                self.start_delete_library_types(&types)
            }
            DropAction::StageItems(ids) => {
                let count = ids.len();
                let entries = self.item_titles_by_ids(&ids);
                self.stage(Staged::Items(entries));
                self.clear_selection();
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
            DropAction::InsertQueryOperands {
                index,
                operands,
                consume_func,
            } => {
                let op = self.bar.drop_join_operator();
                let tokens = self.query.blocks();
                let next = crate::query_bar::insert_operands_at(
                    &tokens, index, op, &operands,
                );
                self.set_query(&next)?;
                self.bar.reset_join_operator();
                if consume_func {
                    self.side.consume_func_oneshot();
                }
                Ok(())
            }
            DropAction::InsertQueryIds { index, ids } => {
                let op = self.bar.drop_join_operator();
                let tokens = self.query.blocks();
                let operands: Vec<String> =
                    ids.iter().map(|id| id_query(&[*id])).collect();
                let next = crate::query_bar::insert_operands_at(
                    &tokens, index, op, &operands,
                );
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
            DropAction::ApplyQueryToItems(ids) => {
                self.apply_query_to(&ids).map(|_| ())
            }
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
                let confirm = if tags
                    .iter()
                    .all(|t| matches!(t.tag_type(), ttfm::TagType::Custom(_)))
                {
                    ConfirmMode::Never
                } else {
                    ConfirmMode::Always
                };
                let opts = WriteOptions::interactive().on_confirm(confirm);
                let res = self
                    .db
                    .edit_with_options(
                        &query,
                        Some(&edit),
                        QueryType::Tag,
                        opts,
                        &mut prompt,
                    )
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
                    return Err("複写先の定義アイテムが見つかりません".into());
                };
                let Some(to_query) = to.def_query() else {
                    return Err("複写先の定義アイテムが見つかりません".into());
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
        let drag_uses_all = self.list.take_drag_uses_all_selection();
        let payload = match payload {
            Payload::Items(ids)
                if self
                    .all_selection
                    .is_valid_for(self.active_query(), self.db.epoch())
                    && (drag_uses_all
                        || (!self.has_focus()
                            && ids == self.list.selected())) =>
            {
                Payload::Items(self.resolve_selected_item_ids()?)
            }
            other => other,
        };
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
