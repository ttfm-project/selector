use ttfm::edit::QueryType;
use ttfm::types::{ItemId, SType};
use ttfm::{ItemKind, Origin, TagType, TypedTag};

use super::{App, Outcome};
use crate::model::db::{DeleteResult, DeleteSummary, PAGE_SIZE};
use crate::model::rank_adjust::{apply_edit_rank_boost, now_unix_secs};
use crate::model::tags::{
    build_replace_old_query, can_untag, escape_ttql_quoted, id_query,
    is_editable, item_title, tag_text,
};
use crate::ui::dialogs::Prompt;
use crate::ui::dnd::Origin as DndOrigin;
use crate::ui::items::DeleteBannerIcon;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum DeleteTargetKind {
    Items,
    Tags(Vec<TypedTag>),
    Types(Vec<TagType>),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DeletePreview {
    pub(super) target: DeleteTargetKind,
    pub(super) summary: DeleteSummary,
    pub(super) preview_query: Option<String>,
}

pub(crate) fn delete_preview_query(
    target: &DeleteTargetKind,
) -> Option<String> {
    match target {
        DeleteTargetKind::Items => None,
        DeleteTargetKind::Tags(tags) => {
            Some(tags.iter().map(tag_text).collect::<Vec<_>>().join(" | "))
        }
        DeleteTargetKind::Types(types) => Some(
            types
                .iter()
                .map(|ty| format!("{ty}:*"))
                .collect::<Vec<_>>()
                .join(" | "),
        ),
    }
}

pub(crate) fn delete_preview_banner_icon(
    target: &DeleteTargetKind,
) -> DeleteBannerIcon {
    match target {
        DeleteTargetKind::Items => DeleteBannerIcon::Items,
        DeleteTargetKind::Tags(_) => DeleteBannerIcon::Tags,
        DeleteTargetKind::Types(_) => DeleteBannerIcon::Types,
    }
}

fn library_banner_texts(
    kind_noun: &str,
    def_counts: String,
    kept_note: &str,
    names: &str,
    summary: DeleteSummary,
    selected: usize,
) -> (String, String, bool) {
    if summary.affected_items == 0 {
        return (
            format!("{kind_noun} {names} を削除する"),
            format!("対象アイテム: 0 件 / {def_counts}"),
            true,
        );
    }
    let btn = format!(
        "選択した {selected} 件のアイテムから{kind_noun} {names} を除去"
    );
    if selected >= summary.affected_items {
        let detail = format!(
            "対象アイテム: {} 件 / {def_counts}\
             （{names} {kind_noun}は完全に消去されます）",
            summary.affected_items
        );
        return (btn, detail, true);
    }
    if selected > 0 {
        let detail = format!(
            "選択中: {selected} / {} 件（{kept_note}）",
            summary.affected_items
        );
        return (btn, detail, true);
    }
    let detail = format!(
        "選択中: 0 / {} 件（対象アイテムを選択してください）",
        summary.affected_items
    );
    (btn, detail, false)
}

pub(crate) fn delete_preview_banner_texts(
    target: &DeleteTargetKind,
    summary: DeleteSummary,
    selected_count: usize,
) -> (String, String, bool) {
    match target {
        DeleteTargetKind::Items => (
            format!("選択した {selected_count} 件のアイテムを削除する"),
            format!("削除対象: {selected_count} 件"),
            selected_count > 0,
        ),
        DeleteTargetKind::Tags(tags) => {
            let names = tags
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            let defs = format!("定義削除: {} 件", summary.stored_tag_defs);
            library_banner_texts(
                "タグ",
                defs,
                "タグ定義は残ります",
                &names,
                summary,
                selected_count,
            )
        }
        DeleteTargetKind::Types(types) => {
            let names = types
                .iter()
                .map(|ty| format!("{ty}:"))
                .collect::<Vec<_>>()
                .join(", ");
            let defs = format!(
                "タグ定義: {} 件 / Type 定義: {} 件",
                summary.stored_tag_defs, summary.stored_type_defs
            );
            library_banner_texts(
                "タイプ",
                defs,
                "Type 定義は残ります",
                &names,
                summary,
                selected_count,
            )
        }
    }
}

impl App {
    fn run_edit(
        &mut self,
        targets: &[ItemId],
        steps: &[(QueryType, String)],
    ) -> Outcome {
        if targets.is_empty() {
            return Err("対象のアイテムを選択してください".into());
        }
        let search = id_query(targets);
        let (mut changed, mut deleted) = (0, 0);
        for (query_type, edit) in steps {
            let mut prompt = Prompt(&self.modal);
            let edit = Some(edit.as_str());
            let response = self
                .db
                .edit(&search, edit, *query_type, &mut prompt)
                .map_err(|error| format!("編集に失敗しました: {error}"))?;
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
        if deleted > 0 || !self.has_focus() {
            self.clear_focus();
            self.all_selection.clear();
            self.list.clear_selection();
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
        let found = self.db.items(&id_query(&ids));
        let found = found.map_err(|error| error.to_string())?;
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
            tags.iter().map(tag_text).collect::<Vec<_>>().join(" ")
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

    fn matching_total_count(&self) -> Result<usize, String> {
        if let Some(preview) = &self.delete_preview {
            if !matches!(preview.target, DeleteTargetKind::Items) {
                return Ok(preview.summary.affected_items);
            }
        }
        let found = self
            .db
            .items(self.active_query())
            .map_err(|error| format!("検索に失敗しました: {error}"))?;
        Ok(found.len())
    }

    pub(super) fn resolve_selected_item_ids(
        &self,
    ) -> Result<Vec<ItemId>, String> {
        if !self.all_selection.active {
            return Ok(self.list.selected());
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

    pub(super) fn select_all_items(&mut self) -> Outcome {
        if self.has_focus() {
            return Ok(());
        }
        let total = self.matching_total_count()?;
        self.all_selection.activate(total);
        self.list.select_all();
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
        self.all_selection.clear();
        self.list.clear_selection();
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
        self.all_selection.activate(summary.affected_items);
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
        self.delete_preview = None;
        self.all_selection.clear();
        match preview.target {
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
        }
    }

    pub(super) fn cancel_delete_preview(&mut self) -> Outcome {
        let Some(preview) = self.delete_preview.take() else {
            return Ok(());
        };
        self.clear_focus();
        self.all_selection.clear();
        self.list.clear_selection();
        self.note("削除をキャンセルしました");
        if preview.preview_query.is_some() {
            self.search(PAGE_SIZE)
        } else {
            Ok(())
        }
    }

    fn finish_partial_untag(&mut self, kind: &str, untagged: usize) -> Outcome {
        self.clear_focus();
        self.all_selection.clear();
        self.list.clear_selection();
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
        self.all_selection.clear();
        self.list.clear_selection();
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

    pub(super) fn rename_focused_item(&mut self, raw: String) -> Outcome {
        let focused = self.focused_items();
        let [only] = focused.as_slice() else {
            return Ok(());
        };
        if !only.id.is_stored() {
            return Ok(());
        }
        let target_id = only.id;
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
        self.db
            .edit_noconfirm(&id_query(&[target_id]), Some(&query), qtype)
            .map_err(|err| format!("名前を変更できません: {err}"))?;
        if let Err(err) =
            apply_edit_rank_boost(&self.db, &[target_id], now_unix_secs())
        {
            self.note(format!("{ok_note}（ランク更新に失敗しました: {err}）"));
        } else {
            self.note(ok_note);
        }
        self.reload()?;
        self.focus_on(vec![target_id]);
        Ok(())
    }
}
