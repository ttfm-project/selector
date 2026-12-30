use relm4::gtk::prelude::*;
use ttfm::edit::QueryType;
use ttfm::types::{ItemId, SType};
use ttfm::{Item, ItemKind, TagType, TypedTag};

use super::delete_preview::{
    delete_preview_query, DeletePreview, DeleteTargetKind,
};
use super::{App, Outcome};
use crate::domain::db::{DeleteResult, DeleteSummary, PAGE_SIZE};
use crate::domain::rank_adjust::{
    any_item_needs_boost, apply_edit_rank_boost,
    apply_edit_rank_boost_items_scoped, format_boost_tags,
    items_missing_any_tag, now_unix_secs, plan_single_bucket_boost,
    TAG_RANK_BOOST, TAG_RANK_UPDATED_AT,
};
use crate::domain::tags::{
    build_replace_old_query, can_untag, definition_key, effective_def_kind,
    id_query, is_editable, item_edit_query, parse_tag_title,
    tag_exact_search_query, tag_text, DefItemKind, VolatileDefTarget,
};
use crate::kit::dialogs::Prompt;
use crate::kit::dnd::Origin as DndOrigin;
use crate::operations::path_card::{
    build_path_card_form, count_unrelocatable_items, execute_path_card_plan,
    is_relocate_tag, relocate_initial_focus, source_items_from_items,
    InitialFocus, OpKind, PathCardPlan, PathCardRequest, RealPathEnv,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct EditOutcome {
    pub changed: bool,
    pub may_have_deleted_items: bool,
    pub library_changed: bool,
}

pub(crate) fn should_clear_after_edit(
    any_item_deleted: bool,
    deletes_items: bool,
    has_focus: bool,
) -> bool {
    any_item_deleted || deletes_items || !has_focus
}

pub(super) fn confirm_mode_for_tag_edit(
    add: &[TypedTag],
    remove: &[TypedTag],
) -> ttfm::config::ConfirmMode {
    let custom_only = (!add.is_empty() || !remove.is_empty())
        && add
            .iter()
            .chain(remove.iter())
            .all(|t| matches!(t.tag_type(), TagType::Custom(_)));
    if custom_only {
        ttfm::config::ConfirmMode::Never
    } else {
        ttfm::config::ConfirmMode::Always
    }
}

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
        self.run_edit_with_confirm(
            targets,
            steps,
            ttfm::config::ConfirmMode::Always,
        )
    }

    pub(super) fn resolve_known_target_items(
        &self,
        targets: &[ItemId],
    ) -> Option<Vec<Item>> {
        let mut out = Vec::with_capacity(targets.len());
        for &id in targets {
            let item = self
                .focus_items
                .iter()
                .find(|i| i.id == id)
                .or_else(|| self.items.iter().find(|i| i.id == id))?;
            out.push(item.clone());
        }
        Some(out)
    }

    fn run_edit_with_confirm(
        &mut self,
        targets: &[ItemId],
        steps: &[(QueryType, String)],
        confirm: ttfm::config::ConfirmMode,
    ) -> Outcome {
        self.run_edit_inner(
            targets, steps, confirm, true, None, false, true, None,
        )
        .map(|_| ())
    }

    #[allow(clippy::too_many_arguments)]
    fn run_edit_inner(
        &mut self,
        targets: &[ItemId],
        steps: &[(QueryType, String)],
        confirm: ttfm::config::ConfirmMode,
        reload: bool,
        tag_only_add: Option<&[TypedTag]>,
        library_unchanged_hint: bool,
        may_delete_items: bool,
        known_items: Option<Vec<Item>>,
    ) -> Result<EditOutcome, String> {
        if targets.is_empty() {
            return Err("対象のアイテムを選択してください".into());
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
        let known_items =
            known_items.or_else(|| self.resolve_known_target_items(targets));
        let now = now_unix_secs();
        let mut effective_steps: Vec<(QueryType, String)> = steps.to_vec();
        let mut boost_inlined = false;
        let mut preserve_library = library_unchanged_hint && !deletes_items;
        let will_boost_any = !touches_rank
            && !deletes_items
            && known_items
                .as_ref()
                .is_none_or(|items| any_item_needs_boost(items));
        let mut refresh_boost_partitions = false;
        if preserve_library && will_boost_any {
            let boost_partitions_ready =
                self.db.partition_origins(TAG_RANK_BOOST) > 0
                    && self.db.partition_origins(TAG_RANK_UPDATED_AT) > 0;
            if !boost_partitions_ready {
                refresh_boost_partitions = true;
            }
        }
        if effective_steps.len() == 1
            && effective_steps[0].0 == QueryType::Tag
            && !touches_rank
        {
            if let Some(ref items) = known_items {
                let will_add = tag_only_add
                    .is_none_or(|add| items_missing_any_tag(items, add));
                if will_add {
                    if let Some((had_tags, upd)) =
                        plan_single_bucket_boost(items, now)
                    {
                        if had_tags
                            && self
                                .db
                                .ensure_rank_boost_replace_strategy()
                                .unwrap_or(false)
                        {
                            preserve_library = false;
                        }
                        if !had_tags
                            || self.db.has_rank_boost_replace_strategy()
                        {
                            effective_steps[0].1 = format!(
                                "{} {}",
                                effective_steps[0].1,
                                format_boost_tags(upd)
                            );
                            boost_inlined = true;
                        }
                    }
                }
            }
        }
        let search = self.search_query_for_targets(targets);
        let opts = ttfm::edit::WriteOptions::interactive().on_confirm(confirm);
        let (mut changed, mut deleted) = (0, 0);
        for (query_type, edit) in &effective_steps {
            let mut prompt = Prompt(&self.modal);
            let edit = Some(edit.as_str());
            let response = match self.db.edit_with_options_scoped(
                &search,
                edit,
                *query_type,
                opts.clone(),
                &mut prompt,
                preserve_library,
            ) {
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
            return Ok(EditOutcome::default());
        }
        let item_deletion_possible =
            deletes_items || (may_delete_items && deleted > 0);
        if item_deletion_possible {
            preserve_library = false;
        }
        if deleted == 0 && !touches_rank && !deletes_items && !boost_inlined {
            let boost_res = match &known_items {
                Some(items) if any_item_needs_boost(items) => {
                    apply_edit_rank_boost_items_scoped(
                        &self.db,
                        items,
                        now,
                        preserve_library,
                    )
                }
                Some(_) => Ok(0),
                None => apply_edit_rank_boost(&self.db, targets, now),
            };
            if let Err(err) = boost_res {
                self.note(format!("ランク更新に失敗しました: {err}"));
            }
        }
        let mut any_item_deleted = false;
        if item_deletion_possible {
            let all_deleted_explicitly =
                deletes_items && deleted >= targets.len();
            let alive_ids: Option<std::collections::HashSet<ItemId>> =
                if all_deleted_explicitly {
                    None
                } else {
                    crate::domain::db::fetch_items_by_ids(&self.db, targets)
                        .ok()
                        .map(|v| v.into_iter().map(|i| i.id).collect())
                };
            for &id in targets {
                let is_def = self
                    .focus_items
                    .iter()
                    .chain(self.items.iter())
                    .find(|i| i.id == id)
                    .is_some_and(|i| {
                        matches!(i.item_kind, ItemKind::Tag | ItemKind::Type)
                    });
                let kept = if all_deleted_explicitly {
                    Some(false)
                } else if is_def {
                    Some(!deletes_items)
                } else {
                    alive_ids.as_ref().map(|set| set.contains(&id))
                };
                if !kept.unwrap_or(!deletes_items) {
                    any_item_deleted = true;
                    let _ = self.drafts.remove(id);
                }
            }
        }
        if should_clear_after_edit(
            any_item_deleted,
            deletes_items,
            self.has_focus(),
        ) {
            self.clear_focus();
            self.clear_selection();
        }
        self.note(format!("編集完了: {changed} 件 (うち削除 {deleted} 件)"));
        if refresh_boost_partitions {
            self.db.invalidate_tag_partitions();
        }
        if reload {
            if self.can_reload_focus_only(item_deletion_possible) {
                self.reload_focus_only(!preserve_library)?;
            } else {
                self.reload_inner(!preserve_library)?;
            }
            if item_deletion_possible {
                self.drop_missing_staged_items()?;
            }
        }
        Ok(EditOutcome {
            changed: true,
            may_have_deleted_items: item_deletion_possible,
            library_changed: !preserve_library,
        })
    }

    pub(crate) fn drop_missing_staged_items(&mut self) -> Outcome {
        let ids = self.staged.staged_item_ids();
        if ids.is_empty() {
            return Ok(());
        }
        let found = crate::domain::db::fetch_items_by_ids(&self.db, &ids)
            .map_err(|error| error.to_string())?;
        let present: Vec<ItemId> = found.iter().map(|item| item.id).collect();
        self.staged.retain_existing_items(&present);
        Ok(())
    }

    fn edit_tags_inner(
        &mut self,
        targets: &[ItemId],
        add: &[TypedTag],
        remove: &[TypedTag],
        reload: bool,
    ) -> Result<EditOutcome, String> {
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
        let confirm = confirm_mode_for_tag_edit(add, remove);
        let known_items = self.resolve_known_target_items(targets);
        let targets_are_normal = known_items.as_ref().is_some_and(|items| {
            items
                .iter()
                .all(|i| !matches!(i.item_kind, ItemKind::Tag | ItemKind::Type))
        });
        let library_unchanged = targets_are_normal
            && add.iter().all(|t| self.db.is_known_tag_cached(t))
            && remove.iter().all(|t| self.db.is_stored_tag_def_cached(t));
        let may_delete_items = remove
            .iter()
            .any(|t| !matches!(t.tag_type(), TagType::Custom(_)));
        let tag_only_add =
            (!add.is_empty() && remove.is_empty()).then_some(add);
        self.run_edit_inner(
            targets,
            &steps,
            confirm,
            reload,
            tag_only_add,
            library_unchanged,
            may_delete_items,
            known_items,
        )
    }

    pub(crate) fn edit_tags(
        &mut self,
        targets: &[ItemId],
        add: &[TypedTag],
        remove: &[TypedTag],
    ) -> Outcome {
        self.edit_tags_inner(targets, add, remove, true).map(|_| ())
    }

    pub(crate) fn edit_tags_outcome(
        &mut self,
        targets: &[ItemId],
        add: &[TypedTag],
        remove: &[TypedTag],
    ) -> Result<EditOutcome, String> {
        self.edit_tags_inner(targets, add, remove, true)
    }

    pub(crate) fn attach_many(
        &mut self,
        targets: &[ItemId],
        tags: &[TypedTag],
    ) -> Outcome {
        self.attach_many_inner(targets, tags, true).map(|_| ())
    }

    fn attach_many_inner(
        &mut self,
        targets: &[ItemId],
        tags: &[TypedTag],
        reload: bool,
    ) -> Result<EditOutcome, String> {
        if tags.iter().any(|tag| !is_editable(&tag.tag_type())) {
            return Err("システム管理タグは付与できません".into());
        }
        let (relocate_tags, normal_tags): (Vec<_>, Vec<_>) = tags
            .iter()
            .cloned()
            .partition(|tag| is_relocate_tag(&tag.tag_type()));
        if !relocate_tags.is_empty() {
            self.open_path_card_for_relocate(
                targets,
                &relocate_tags,
                &normal_tags,
                &[],
            )?;
            return Ok(EditOutcome::default());
        }
        self.edit_tags_inner(targets, tags, &[], reload)
    }

    pub(crate) fn attach(
        &mut self,
        targets: &[ItemId],
        tag: TypedTag,
    ) -> Outcome {
        self.attach_many(targets, &[tag])
    }

    pub(crate) fn attach_without_reload(
        &mut self,
        targets: &[ItemId],
        tag: TypedTag,
    ) -> Result<EditOutcome, String> {
        self.attach_many_inner(targets, &[tag], false)
    }

    pub(crate) fn remove_tags(&mut self, tags: &[TypedTag]) -> Outcome {
        if tags.iter().any(|tag| !can_untag(&tag.tag_type())) {
            return Err("編集不可のタグは削除できません".into());
        }
        self.edit_tags(&self.inspector_targets(), &[], tags)
    }

    pub(crate) fn remove_tags_without_reload(
        &mut self,
        tags: &[TypedTag],
    ) -> Result<EditOutcome, String> {
        if tags.iter().any(|tag| !can_untag(&tag.tag_type())) {
            return Err("編集不可のタグは削除できません".into());
        }
        self.edit_tags_inner(&self.inspector_targets(), &[], tags, false)
    }

    pub(crate) fn replace_tag(
        &mut self,
        old: TypedTag,
        new: TypedTag,
        origin: DndOrigin,
    ) -> Outcome {
        if is_relocate_tag(&new.tag_type()) {
            let target_ids: Vec<ItemId> = if origin == DndOrigin::Inspector {
                let ids = self.inspector_targets();
                if ids.is_empty() {
                    return Err("置換対象のアイテムが見つかりません".into());
                }
                ids
            } else {
                self.db
                    .items(&tag_exact_search_query(&old))
                    .map_err(|e| format!("対象アイテムを取得できません: {e}"))?
                    .into_iter()
                    .map(|it| it.id)
                    .collect()
            };
            let remove_old: Vec<TypedTag> = can_untag(&old.tag_type())
                .then_some(old)
                .into_iter()
                .collect();
            return self.open_path_card_for_relocate(
                &target_ids,
                &[new],
                &[],
                &remove_old,
            );
        }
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

    pub(crate) fn replace_type(
        &mut self,
        old: TagType,
        new: TagType,
    ) -> Outcome {
        if old == new {
            return Ok(());
        }
        let old_query = format!("{old}:*");
        let new_query = format!("{new}:{{1}}");
        let mut prompt = Prompt(&self.modal);
        let response = self
            .db
            .replace(&old_query, &new_query, &mut prompt)
            .map_err(|error| format!("Type 置換に失敗しました: {error}"))?;
        let mut changed = response.updated + response.fs_ops + response.deleted;
        if changed == 0 && self.db.find_type_item(&old).is_some() {
            let _ = self
                .db
                .create_type(&new)
                .map_err(|error| format!("Type を作成できません: {error}"))?;
            let del = self.db.delete_library_types(&[old.clone()]).map_err(
                |error| format!("旧 Type を削除できません: {error}"),
            )?;
            changed = del.deleted_defs + del.untagged_items;
        }
        if changed == 0 {
            self.note("Type の置換は適用されませんでした");
            return Ok(());
        }
        self.note(format!("Type を置換しました: {changed} 件"));
        self.reload()?;
        self.drop_missing_staged_items()
    }

    fn run_path_card_modal(
        &self,
        req: PathCardRequest,
        icons: (Option<relm4::gtk::Widget>, Option<relm4::gtk::Widget>),
    ) -> Option<PathCardPlan> {
        let form = build_path_card_form(req, icons.0, icons.1, &self.modal);
        self.modal.set_card_width(form.initial_width());
        let focus_w = form.initial_focus_widget();
        let modal_idle = self.modal.downgrade();
        let confirm_idle = form.confirm_btn().downgrade();
        let focus_idle = focus_w.downgrade();
        relm4::gtk::glib::idle_add_local_once(move || {
            modal_idle.set_primary_button(confirm_idle.upgrade());
            if let Some(w) = focus_idle.upgrade() {
                if let Some(entry) = w.downcast_ref::<relm4::gtk::Entry>() {
                    entry.select_region(0, -1);
                } else if let Some(tv) =
                    w.downcast_ref::<relm4::gtk::TextView>()
                {
                    let buf = tv.buffer();
                    let (start, end) = buf.bounds();
                    buf.select_range(&start, &end);
                }
            }
        });
        self.modal
            .run_custom_card(&form.root, true, Some(&focus_w))?;
        form.resolve_plan()
    }

    fn finish_path_card_note(&self, plan: &PathCardPlan, updated: usize) {
        let all_abstract = !plan.items.is_empty()
            && plan
                .items
                .iter()
                .filter(|i| !i.skip)
                .all(|i| i.is_abstract_item);
        let msg = if all_abstract && plan.op == OpKind::Move {
            format!("ファイル化しました ({updated} 件)")
        } else {
            match plan.op {
                OpKind::Move => {
                    format!("ファイルを移動しました ({updated} 件)")
                }
                OpKind::Copy => {
                    format!("ファイルをコピーしました ({updated} 件)")
                }
            }
        };
        self.note(msg);
    }

    pub(crate) fn execute_path_card(&mut self, plan: &PathCardPlan) -> Outcome {
        let updated = match execute_path_card_plan(&self.db, &self.modal, plan)
        {
            Ok(n) => n,
            Err(err) => {
                // Best-effort refresh so earlier completed ops stay visible.
                let _ = self.reload();
                return Err(err);
            }
        };
        if updated == 0 {
            self.note("変更は適用されませんでした");
            return Ok(());
        }
        self.clear_selection_if_unfocused();
        self.reload()?;
        self.drop_missing_staged_items()?;
        self.finish_path_card_note(plan, updated);
        Ok(())
    }

    pub(crate) fn open_path_card_for_relocate(
        &mut self,
        targets: &[ItemId],
        relocate_tags: &[TypedTag],
        post_add: &[TypedTag],
        post_remove: &[TypedTag],
    ) -> Outcome {
        if targets.is_empty() {
            return Err("対象のアイテムを選択してください".into());
        }
        let mut raw_items = self.found(targets);
        let loaded_ids: std::collections::HashSet<ItemId> =
            raw_items.iter().map(|it| it.id).collect();
        let missing: Vec<ItemId> = targets
            .iter()
            .copied()
            .filter(|id| !loaded_ids.contains(id))
            .collect();
        if !missing.is_empty() {
            let extra =
                crate::domain::db::fetch_items_by_ids(&self.db, &missing)
                    .map_err(|e| {
                        format!("対象アイテムを取得できません: {e}")
                    })?;
            raw_items.extend(extra);
        }
        let sources = source_items_from_items(&raw_items, None);
        let skipped_non_file = count_unrelocatable_items(&raw_items);
        if sources.is_empty() {
            if !post_add.is_empty() || !post_remove.is_empty() {
                return self.edit_tags(targets, post_add, post_remove);
            }
            self.note("パス変更の対象となるファイル／アイテムがありません");
            return Ok(());
        }
        let extra_dest =
            relocate_tags.iter().find_map(|t| match t.tag_type() {
                TagType::Base(SType::Parentdir) => {
                    Some(std::path::PathBuf::from(t.label.as_str()))
                }
                TagType::Base(SType::Path) => {
                    std::path::Path::new(&t.label.as_str())
                        .parent()
                        .map(std::path::Path::to_path_buf)
                }
                _ => None,
            });
        let all_parentdir = relocate_tags
            .iter()
            .all(|t| t.tag_type() == TagType::Base(SType::Parentdir));
        let all_same_parent = extra_dest.as_deref().is_some_and(|dest| {
            sources.iter().all(|s| {
                !s.is_itemfile
                    && !s.is_abstract_item
                    && std::path::Path::new(&s.from_path).parent() == Some(dest)
            })
        });
        let op = if all_parentdir && all_same_parent {
            OpKind::Copy
        } else {
            OpKind::Move
        };
        let has_path = relocate_tags
            .iter()
            .any(|t| t.tag_type() == TagType::Base(SType::Path));
        let has_dir = has_path
            || relocate_tags
                .iter()
                .any(|t| t.tag_type() == TagType::Base(SType::Parentdir));
        let has_name = has_path
            || relocate_tags.iter().any(|t| {
                matches!(
                    t.tag_type(),
                    TagType::Base(SType::Filename | SType::Stem)
                )
            });
        let initial_focus = match sources.as_slice() {
            [only] if only.is_abstract_item && !has_dir => InitialFocus::Dir,
            [only]
                if only.is_abstract_item
                    && only.default_filename.is_none()
                    && !has_name =>
            {
                InitialFocus::Stem
            }
            _ => InitialFocus::Confirm,
        };
        let env =
            RealPathEnv::from_db(&self.db, &raw_items, extra_dest.as_deref());
        let db_refresh = self.db.clone();
        let req = PathCardRequest {
            op,
            show_back: false,
            initial_focus,
            sources,
            dest_dir: None,
            relocate_tags: relocate_tags.to_vec(),
            skipped_non_file,
            env,
            on_refresh: Some(std::rc::Rc::new(move |paths| {
                db_refresh
                    .register(paths)
                    .map(|_| ())
                    .map_err(|e| format!("index の更新に失敗しました: {e}"))
            })),
        };
        let icons = match raw_items.as_slice() {
            [only] => (
                Some(self.list.item_main_icon_widget(only, 32)),
                Some(self.list.item_main_icon_widget(only, 32)),
            ),
            _ => (None, None),
        };
        let Some(plan) = self.run_path_card_modal(req, icons) else {
            return Ok(());
        };
        let updated = match execute_path_card_plan(&self.db, &self.modal, &plan)
        {
            Ok(n) => n,
            Err(err) => {
                // Best-effort refresh so earlier completed ops stay visible.
                let _ = self.reload();
                return Err(err);
            }
        };
        if !post_add.is_empty() || !post_remove.is_empty() {
            let abstract_paths: Vec<std::path::PathBuf> = plan
                .items
                .iter()
                .filter(|op| {
                    !op.skip && op.is_abstract_item && plan.op != OpKind::Copy
                })
                .map(|op| op.to.clone())
                .collect();
            let resolved_abstract =
                self.db.ids_map_of(&abstract_paths).unwrap_or_default();
            let mut post_ids: Vec<ItemId> = Vec::new();
            for op_item in &plan.items {
                if op_item.skip
                    || (plan.op == OpKind::Copy && op_item.is_abstract_item)
                {
                    continue;
                }
                let id = if op_item.is_abstract_item {
                    resolved_abstract
                        .get(&op_item.to)
                        .copied()
                        .unwrap_or(op_item.item_id)
                } else {
                    op_item.item_id
                };
                if !post_ids.contains(&id) {
                    post_ids.push(id);
                }
            }
            if !post_ids.is_empty() {
                return self.edit_tags(&post_ids, post_add, post_remove);
            }
        }
        if updated == 0 {
            self.note("変更は適用されませんでした");
            return Ok(());
        }
        self.clear_selection_if_unfocused();
        self.reload()?;
        self.drop_missing_staged_items()?;
        self.finish_path_card_note(&plan, updated);
        Ok(())
    }

    pub(crate) fn edit_path_tag(
        &mut self,
        tag: &TypedTag,
        origin: DndOrigin,
    ) -> Outcome {
        let raw_items: Vec<Item> = if origin == DndOrigin::Inspector {
            let ids = self.inspector_targets();
            self.found(&ids)
        } else {
            self.db
                .items(&tag_exact_search_query(tag))
                .map_err(|e| format!("対象アイテムを取得できません: {e}"))?
        };
        let targets: Vec<Item> = raw_items
            .into_iter()
            .filter(|it| it.item_kind == ItemKind::File)
            .collect();
        let sources = source_items_from_items(&targets, None);
        if sources.is_empty() {
            self.note("編集対象のファイルがありません");
            return Ok(());
        }
        let env = RealPathEnv::from_db(&self.db, &targets, None);
        let db_refresh = self.db.clone();
        let req = PathCardRequest {
            op: OpKind::Move,
            show_back: false,
            initial_focus: relocate_initial_focus(&tag.tag_type()),
            sources,
            dest_dir: None,
            relocate_tags: Vec::new(),
            skipped_non_file: 0,
            env,
            on_refresh: Some(std::rc::Rc::new(move |paths| {
                db_refresh
                    .register(paths)
                    .map(|_| ())
                    .map_err(|e| format!("index の更新に失敗しました: {e}"))
            })),
        };
        let icons = match targets.as_slice() {
            [only] => (
                Some(self.list.item_main_icon_widget(only, 32)),
                Some(self.list.item_main_icon_widget(only, 32)),
            ),
            _ => (None, None),
        };
        let Some(plan) = self.run_path_card_modal(req, icons) else {
            return Ok(());
        };
        self.execute_path_card(&plan)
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
            .all_items_with_order(self.active_query(), self.list.order())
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
    ) -> Result<Vec<crate::stage::StagedItem>, String> {
        let found = self
            .db
            .all_items_with_order(query, self.list.order())
            .map_err(|error| format!("検索に失敗しました: {error}"))?;
        Ok(found
            .into_iter()
            .filter(|item| !stored_only || item.id.is_stored())
            .map(|item| crate::stage::StagedItem::from_item(&item))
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

    pub(super) fn boost_rank_or_note(&self, ids: &[ItemId], ok_note: &str) {
        if let Err(err) = apply_edit_rank_boost(&self.db, ids, now_unix_secs())
        {
            self.note(format!("{ok_note}（ランク更新に失敗しました: {err}）"));
        } else {
            self.note(ok_note);
        }
    }

    pub(super) fn boost_rank_items_or_note(
        &self,
        items: &[Item],
        ok_note: &str,
    ) {
        self.boost_rank_items_scoped_or_note(items, ok_note, false);
    }

    pub(super) fn boost_rank_items_scoped_or_note(
        &self,
        items: &[Item],
        ok_note: &str,
        preserve_library: bool,
    ) {
        if !any_item_needs_boost(items) {
            self.note(ok_note);
            return;
        }
        if let Err(err) = apply_edit_rank_boost_items_scoped(
            &self.db,
            items,
            now_unix_secs(),
            preserve_library,
        ) {
            self.note(format!("{ok_note}（ランク更新に失敗しました: {err}）"));
        } else {
            self.note(ok_note);
        }
    }

    pub(super) fn create_type(&mut self, tag_type: TagType) -> Outcome {
        let created = self
            .db
            .create_type(&tag_type)
            .map_err(|error| format!("Type を登録できません: {error}"))?;
        if !created {
            self.note(format!("Type は既に存在します: {tag_type}"));
            return Ok(());
        }
        self.note(format!("Type を登録しました: {tag_type}"));
        self.reload()
    }

    pub(super) fn create_tag(&mut self, tag: TypedTag) -> Outcome {
        let created = self
            .db
            .create_tag(&tag)
            .map_err(|error| format!("タグ定義を登録できません: {error}"))?;
        if !created {
            self.note(format!("タグ定義は既に存在します: {tag}"));
            return Ok(());
        }
        self.note(format!("タグ定義を登録しました: {tag}"));
        self.reload()
    }

    pub(super) fn register_volatile_def(
        &mut self,
        target: VolatileDefTarget,
    ) -> Outcome {
        match target {
            VolatileDefTarget::Tag(tag) => {
                self.create_tag(tag.clone())?;
                let focused_match = matches!(
                    self.focused_items().as_slice(),
                    [only] if effective_def_kind(only) == Some(DefItemKind::Tag)
                        && parse_tag_title(&definition_key(only)).as_ref()
                            == Some(&tag)
                );
                if focused_match {
                    self.focus_tag(&tag);
                }
            }
            VolatileDefTarget::Type(tag_type) => {
                self.create_type(tag_type.clone())?;
                let focused_match = matches!(
                    self.focused_items().as_slice(),
                    [only] if effective_def_kind(only) == Some(DefItemKind::Type)
                        && definition_key(only) == tag_type.to_string()
                );
                if focused_match {
                    self.focus_type(&tag_type);
                }
            }
        }
        Ok(())
    }
}
