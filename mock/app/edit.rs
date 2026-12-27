mod preview;

use ttfm::edit::QueryType;
use ttfm::types::{ItemId, SType};
use ttfm::{ItemKind, Origin, TagType, TypedTag};

pub(crate) use self::preview::{
    delete_preview_banner_icon, delete_preview_banner_texts,
    delete_preview_query, DeletePreview, DeleteTargetKind,
};
use super::{App, Outcome};
use crate::model::db::{DeleteResult, DeleteSummary, PAGE_SIZE};
use crate::model::rank_adjust::{apply_edit_rank_boost, now_unix_secs};
use crate::model::tags::{
    build_replace_old_query, can_untag, escape_ttql_quoted, id_query,
    is_editable, item_edit_query, item_title, tag_exact_search_query, tag_text,
};
use crate::ui::dialogs::Prompt;
use crate::ui::dnd::Origin as DndOrigin;

impl App {
    pub(super) fn search_query_for_targets(
        &self,
        targets: &[ItemId],
    ) -> String {
        let mut parts = Vec::new();
        let mut normal = Vec::new();
        for id in targets {
            let def_query = self
                .focus_items
                .iter()
                .chain(self.items.iter())
                .find(|i| i.id == *id)
                .filter(|i| {
                    matches!(i.item_kind, ItemKind::Tag | ItemKind::Type)
                })
                .and_then(item_edit_query);
            if let Some(q) = def_query {
                parts.push(q);
            } else {
                normal.push(*id);
            }
        }
        if !normal.is_empty() {
            parts.push(id_query(&normal));
        }
        parts.join(" | ")
    }

    fn run_edit(
        &mut self,
        targets: &[ItemId],
        steps: &[(QueryType, String)],
    ) -> Outcome {
        if targets.is_empty() {
            return Err("対象のアイテムを選択してください".into());
        }
        let search = self.search_query_for_targets(targets);
        let (mut changed, mut deleted) = (0, 0);
        for (query_type, edit) in steps {
            let mut prompt = Prompt(&self.modal);
            let edit = Some(edit.as_str());
            let response =
                match self.db.edit(&search, edit, *query_type, &mut prompt) {
                    Ok(res) => res,
                    Err(error) => {
                        if changed > 0 {
                            // Reload so earlier completed steps stay reflected.
                            let _ = self.reload();
                        }
                        return Err(format!("編集に失敗しました: {error}"));
                    }
                };
            changed += response.updated + response.fs_ops + response.deleted;
            deleted += response.deleted;
        }
        if changed == 0 {
            self.note("編集は適用されませんでした");
            return Ok(());
        }
        let touches_rank = steps.iter().any(|(_, edit)| {
            edit.split_whitespace().any(|tok| {
                tok.trim_start_matches('(')
                    .to_ascii_lowercase()
                    .starts_with("rank:")
            })
        });
        let deletes_items = steps.iter().any(|(qt, edit)| {
            *qt == QueryType::Untag && edit.trim() == "item_id:"
        });
        if deleted == 0 && !touches_rank && !deletes_items {
            if let Err(err) =
                apply_edit_rank_boost(&self.db, targets, now_unix_secs())
            {
                self.note(format!("ランク更新に失敗しました: {err}"));
            }
        }
        if deleted > 0 {
            let alive =
                super::focus::fetch_items_by_ids(&self.db, targets).ok();
            for &id in targets {
                let kept = alive.as_ref().map(|v| v.iter().any(|i| i.id == id));
                if !kept.unwrap_or(!deletes_items) {
                    let _ = self.drafts.remove(id);
                }
            }
        }
        if deleted > 0 || !self.has_focus() {
            self.clear_focus();
            self.clear_selection();
        }
        self.note(format!("編集完了: {changed} 件 (うち削除 {deleted} 件)"));
        self.reload()?;
        self.drop_missing_staged_items()
    }

    fn drop_missing_staged_items(&mut self) -> Outcome {
        let ids = self.staged.staged_item_ids();
        if ids.is_empty() {
            return Ok(());
        }
        let found = super::focus::fetch_items_by_ids(&self.db, &ids)
            .map_err(|error| error.to_string())?;
        let present: Vec<ItemId> = found.iter().map(|item| item.id).collect();
        self.staged.retain_existing_items(&present);
        Ok(())
    }

    pub(crate) fn edit_tags(
        &mut self,
        targets: &[ItemId],
        add: &[TypedTag],
        remove: &[TypedTag],
    ) -> Outcome {
        let joined = |tags: &[TypedTag]| {
            tags.iter()
                .map(tag_exact_search_query)
                .collect::<Vec<_>>()
                .join(" ")
        };
        let steps = [(QueryType::Tag, add), (QueryType::Untag, remove)];
        let steps: Vec<(QueryType, String)> = steps
            .into_iter()
            .filter(|(_, tags)| !tags.is_empty())
            .map(|(query_type, tags)| (query_type, joined(tags)))
            .collect();
        self.run_edit(targets, &steps)
    }

    pub(crate) fn attach_many(
        &mut self,
        targets: &[ItemId],
        tags: &[TypedTag],
    ) -> Outcome {
        if tags.iter().any(|tag| !is_editable(&tag.tag_type())) {
            return Err("システム管理タグは付与できません".into());
        }
        self.edit_tags(targets, tags, &[])
    }

    pub(crate) fn attach(
        &mut self,
        targets: &[ItemId],
        tag: TypedTag,
    ) -> Outcome {
        self.attach_many(targets, &[tag])
    }

    pub(crate) fn remove_tags(&mut self, tags: &[TypedTag]) -> Outcome {
        if tags.iter().any(|tag| !can_untag(&tag.tag_type())) {
            return Err("編集不可のタグは削除できません".into());
        }
        self.edit_tags(&self.inspector_targets(), &[], tags)
    }

    pub(crate) fn replace_tag(
        &mut self,
        old: TypedTag,
        new: TypedTag,
        origin: DndOrigin,
    ) -> Outcome {
        let targets = if origin == DndOrigin::Inspector {
            let ids = self.inspector_targets();
            if ids.is_empty() {
                return Err("置換対象のアイテムが見つかりません".into());
            }
            Some(ids)
        } else {
            None
        };
        let old_query = build_replace_old_query(&old, targets.as_deref());
        let new_query = tag_text(&new);
        let mut prompt = Prompt(&self.modal);
        let response = self
            .db
            .replace(&old_query, &new_query, &mut prompt)
            .map_err(|error| format!("タグ置換に失敗しました: {error}"))?;
        let changed = response.updated + response.fs_ops + response.deleted;
        if changed == 0 {
            self.note("タグの置換は適用されませんでした");
            return Ok(());
        }
        if response.deleted == 0
            && !response.edited_items.is_empty()
            && new.tag_type() != TagType::Base(SType::Rank)
        {
            if let Err(err) = apply_edit_rank_boost(
                &self.db,
                &response.edited_items,
                now_unix_secs(),
            ) {
                self.note(format!("ランク更新に失敗しました: {err}"));
            }
        }
        self.note(format!("タグを置換しました: {changed} 件"));
        self.reload()?;
        self.drop_missing_staged_items()
    }

    pub(crate) fn delete(&mut self, targets: &[ItemId]) -> Outcome {
        let deleted_focus = self
            .focus_items
            .iter()
            .any(|item| targets.contains(&item.id));
        self.run_edit(targets, &[(QueryType::Untag, "item_id:".into())])?;
        if deleted_focus {
            self.clear_focus();
        }
        Ok(())
    }

    pub(crate) fn start_delete_library_tags(
        &mut self,
        tags: &[TypedTag],
    ) -> Outcome {
        let summary = self
            .db
            .plan_delete_tags(tags)
            .map_err(|error| error.to_string())?;
        self.enter_delete_preview(
            DeleteTargetKind::Tags(tags.to_vec()),
            summary,
        )
    }

    pub(crate) fn start_delete_library_types(
        &mut self,
        types: &[TagType],
    ) -> Outcome {
        let summary = self
            .db
            .plan_delete_types(types)
            .map_err(|error| error.to_string())?;
        self.enter_delete_preview(
            DeleteTargetKind::Types(types.to_vec()),
            summary,
        )
    }

    pub(super) fn effective_selected_count(&self) -> usize {
        self.all_selection
            .effective_count(self.list.selected().len())
    }

    pub(crate) fn resolve_selected_item_ids(
        &self,
    ) -> Result<Vec<ItemId>, String> {
        if !self.all_selection.active {
            return Ok(self.list.selected());
        }
        if !self
            .all_selection
            .is_valid_for(self.active_query(), self.db.epoch())
        {
            return Ok(Vec::new());
        }
        if let Some(ids) = self.all_selection.resolved_ids() {
            return Ok(ids);
        }
        let found = self
            .db
            .items(self.active_query())
            .map_err(|error| format!("検索に失敗しました: {error}"))?;
        Ok(found
            .into_iter()
            .map(|item| item.id)
            .filter(|id| !self.all_selection.excluded.contains(id))
            .collect())
    }

    fn load_all_items_for_query(
        &self,
        query: &str,
        stored_only: bool,
    ) -> Result<Vec<(ItemId, String)>, String> {
        let found = self
            .db
            .items(query)
            .map_err(|error| format!("検索に失敗しました: {error}"))?;
        Ok(found
            .into_iter()
            .filter(|item| !stored_only || item.id.is_stored())
            .map(|item| (item.id, item_title(&item)))
            .collect())
    }

    pub(super) fn select_all_items(&mut self) -> Outcome {
        if self.has_focus() {
            return Ok(());
        }
        let query = self.active_query().to_string();
        let epoch = self.db.epoch();
        let (total, all_items) = match &self.delete_preview {
            Some(preview)
                if !matches!(preview.target, DeleteTargetKind::Items) =>
            {
                let items = self.load_all_items_for_query(&query, true)?;
                (preview.summary.affected_items, Some(items))
            }
            _ => {
                let items = self.load_all_items_for_query(&query, false)?;
                let count = items.len();
                (count, Some(items))
            }
        };
        self.all_selection
            .activate_for(query, epoch, total, all_items);
        self.list.select_all();
        if let Some(pairs) = self.all_selection.resolved_items() {
            self.staged.sync_selected_items(pairs);
        }
        Ok(())
    }

    pub(super) fn enter_item_delete_mode(&mut self) -> Outcome {
        self.clear_focus();
        self.side.clear_tag_selection();
        self.side.clear_type_selection();
        self.delete_preview = Some(DeletePreview {
            target: DeleteTargetKind::Items,
            summary: DeleteSummary::default(),
            preview_query: None,
        });
        let count = self.effective_selected_count();
        self.note(format!(
            "削除モード: 選択中 {count} 件 (確認バーまたはキャンセルで終了)"
        ));
        Ok(())
    }

    fn enter_delete_preview(
        &mut self,
        target: DeleteTargetKind,
        summary: DeleteSummary,
    ) -> Outcome {
        if summary.is_empty() {
            self.note("削除対象がありませんでした");
            return Ok(());
        }
        self.clear_focus();
        self.clear_selection();
        self.side.clear_tag_selection();
        self.side.clear_type_selection();
        let preview_query = delete_preview_query(&target);
        self.delete_preview = Some(DeletePreview {
            target,
            summary,
            preview_query,
        });
        self.note(format!(
            "削除プレビュー: 対象 {} 件 (確認バーまたはゴミ箱外でキャンセル)",
            summary.affected_items
        ));
        self.search(PAGE_SIZE)?;
        let query = self.active_query().to_string();
        let items = self.load_all_items_for_query(&query, true)?;
        self.all_selection.activate_for(
            query,
            self.db.epoch(),
            summary.affected_items,
            Some(items),
        );
        self.list.select_all();
        Ok(())
    }

    pub(super) fn confirm_delete_preview(&mut self) -> Outcome {
        let Some(preview) = self.delete_preview.clone() else {
            return Ok(());
        };
        let selected_count = self.effective_selected_count();
        let empty_items = matches!(preview.target, DeleteTargetKind::Items)
            && selected_count == 0;
        let empty_partial =
            preview.summary.affected_items > 0 && selected_count == 0;
        if empty_items || empty_partial {
            return Ok(());
        }
        let ids = if matches!(preview.target, DeleteTargetKind::Items)
            || selected_count < preview.summary.affected_items
        {
            self.resolve_selected_item_ids()?
        } else {
            Vec::new()
        };
        let is_items_delete = matches!(preview.target, DeleteTargetKind::Items);
        let before_epoch = self.db.epoch();
        self.delete_preview = None;
        self.sync_mode_flags(self.has_focus(), false);
        if !is_items_delete {
            self.all_selection.clear();
        }
        let res = (|| match preview.target {
            DeleteTargetKind::Items => self.delete(&ids),
            DeleteTargetKind::Tags(tags) => {
                if selected_count >= preview.summary.affected_items {
                    let result = self
                        .db
                        .delete_library_tags(&tags)
                        .map_err(|error| error.to_string())?;
                    self.finish_library_delete("タグ", result)
                } else {
                    let n = self
                        .db
                        .untag_items_tags(&ids, &tags)
                        .map_err(|error| error.to_string())?;
                    self.finish_partial_untag("タグ", n)
                }
            }
            DeleteTargetKind::Types(types) => {
                if selected_count >= preview.summary.affected_items {
                    let result = self
                        .db
                        .delete_library_types(&types)
                        .map_err(|error| error.to_string())?;
                    self.finish_library_delete("Type", result)
                } else {
                    let n = self
                        .db
                        .untag_items_types(&ids, &types)
                        .map_err(|error| error.to_string())?;
                    self.finish_partial_untag("Type", n)
                }
            }
        })();
        if is_items_delete {
            self.clear_selection();
        }
        if res.is_err() {
            self.clear_focus();
            self.clear_selection();
            self.side.clear_tag_selection();
            self.side.clear_type_selection();
            if preview.preview_query.is_some()
                || self.db.epoch() != before_epoch
            {
                let _ = self.reload();
                let _ = self.drop_missing_staged_items();
            }
        }
        res
    }

    pub(super) fn cancel_delete_preview(&mut self) -> Outcome {
        let Some(preview) = self.delete_preview.take() else {
            return Ok(());
        };
        self.sync_mode_flags(self.has_focus(), false);
        self.clear_focus();
        self.clear_selection();
        self.note("削除をキャンセルしました");
        if preview.preview_query.is_some() {
            self.search(PAGE_SIZE)
        } else {
            Ok(())
        }
    }

    fn finish_partial_untag(&mut self, kind: &str, untagged: usize) -> Outcome {
        self.clear_focus();
        self.clear_selection();
        self.side.clear_tag_selection();
        self.side.clear_type_selection();
        self.note(format!("{kind}を除去しました ({untagged} 件 / 定義は保持)"));
        self.reload()?;
        self.drop_missing_staged_items()
    }

    fn finish_library_delete(
        &mut self,
        kind: &str,
        result: DeleteResult,
    ) -> Outcome {
        self.clear_selection();
        self.side.clear_tag_selection();
        self.side.clear_type_selection();
        if result.deleted_defs > 0 || !self.has_focus() {
            self.clear_focus();
        }
        self.note(format!(
            "{kind}を削除しました (解除 {} 件 / 定義削除 {} 件)",
            result.untagged_items, result.deleted_defs
        ));
        self.reload()?;
        self.drop_missing_staged_items()
    }

    pub(super) fn rename_focused_item(
        &mut self,
        target_id: ItemId,
        raw: String,
    ) -> Outcome {
        let focused = self.focused_items();
        let [only] = focused.as_slice() else {
            return Ok(());
        };
        if !only.id.is_stored() || only.id != target_id {
            return Ok(());
        }
        let Some(search_q) = item_edit_query(only) else {
            return Ok(());
        };
        let is_def = matches!(only.item_kind, ItemKind::Tag | ItemKind::Type);
        let trimmed = raw.trim();
        let (query, qtype, ok_note) = if trimmed.is_empty() {
            if only.item_kind == ItemKind::Item {
                return Ok(());
            }
            let has_user_name = only.tags.entries.iter().any(|e| {
                e.origin == Origin::User
                    && e.typed_tag.tag_type() == TagType::Base(SType::Name)
            });
            if !has_user_name {
                return Ok(());
            }
            (
                "name:".to_string(),
                QueryType::Untag,
                "名前を既定へ戻しました".to_string(),
            )
        } else {
            if trimmed == item_title(only) {
                return Ok(());
            }
            let escaped = escape_ttql_quoted(trimmed, false);
            (
                format!("name:\"{escaped}\""),
                QueryType::Tag,
                format!("名前を変更しました: {trimmed}"),
            )
        };
        let resp = self
            .db
            .edit_noconfirm(&search_q, Some(&query), qtype)
            .map_err(|err| format!("名前を変更できません: {err}"))?;
        if resp.updated + resp.fs_ops + resp.deleted == 0 {
            return Err("名前を変更できませんでした".into());
        }
        if let Err(err) =
            apply_edit_rank_boost(&self.db, &[target_id], now_unix_secs())
        {
            self.note(format!("{ok_note}（ランク更新に失敗しました: {err}）"));
        } else {
            self.note(ok_note);
        }
        self.reload()?;
        if !is_def {
            self.focus_on(vec![target_id]);
        }
        Ok(())
    }
}
