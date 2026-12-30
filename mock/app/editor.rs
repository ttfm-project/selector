use std::fs;
use std::io::Read;
use std::path::Path;

use anyhow::{bail, Result};
use ttfm::config::ConfirmMode;
use ttfm::edit::{DataInput, QueryType, WriteOptions};
use ttfm::types::{ItemId, SType};
use ttfm::{Item, ItemKind};

use super::{App, Outcome};
use crate::domain::tags::{
    escape_ttql_quoted, id_query, item_edit_query, item_path, item_title,
    tag_value,
};
use crate::focus::drafts::{
    content_hash, draft_matches_item, item_draft_fingerprint,
};
use crate::focus::model::focus_query_operand;
use crate::focus::open_apps::{
    launch_external_app, resolve_open_app, OpenAppPref, ResolvedOpenApp,
};
use crate::focus::preview::{
    item_editability, load_full_editable_text, Editability,
};
use crate::kit::dialogs::Prompt;
use ttfm::{Origin, TagType};

struct InlineSaveInput {
    bytes: Vec<u8>,
}

impl DataInput for InlineSaveInput {
    fn stdin(&mut self) -> Result<Box<dyn Read + '_>> {
        bail!("stdin is unused for inline saves")
    }

    fn check_terminal(&self) -> Result<()> {
        Ok(())
    }

    fn open_editor(&mut self, _command: &str, file: &Path) -> Result<bool> {
        fs::write(file, &self.bytes)?;
        Ok(true)
    }
}

fn is_ttfm_managed_text(item: &Item) -> bool {
    item.item_kind == ItemKind::Item
        || tag_value(item, SType::Itemfile).is_some()
}

fn resolve_saved_id(old_id: ItemId, resp: &ttfm::edit::EditResponse) -> ItemId {
    resp.renumbered
        .iter()
        .find(|(from, _)| *from == old_id)
        .map(|(_, to)| *to)
        .or_else(|| resp.edited_items.first().copied())
        .unwrap_or(old_id)
}

impl App {
    pub(super) fn flush_active_draft_note(&self) {
        if let Err(err) = self.list.flush_active_draft() {
            self.note(err);
        }
    }

    pub(super) fn maybe_restore_draft_for_focus(&mut self) {
        if self.delete_preview.is_some() {
            self.list.end_inline_edit();
            return;
        }
        let focused = self.focused_items();
        let [only] = focused.as_slice() else {
            self.list.end_inline_edit();
            return;
        };
        if !only.id.is_stored() {
            self.list.end_inline_edit();
            return;
        }
        let draft = match self.drafts.load(only.id) {
            Ok(Some(draft)) => draft,
            Ok(None) => {
                self.list.end_inline_edit();
                return;
            }
            Err(err) => {
                self.note(err);
                self.list.end_inline_edit();
                return;
            }
        };
        if item_editability(only) != Editability::Editable {
            self.list.end_inline_edit();
            return;
        }
        let saved = match load_full_editable_text(only) {
            Ok(text) => text,
            Err(err) => {
                self.note(err);
                self.list.end_inline_edit();
                return;
            }
        };
        let fp = item_draft_fingerprint(only);
        if !draft_matches_item(&draft, &fp, &saved) {
            self.list.end_inline_edit();
            return;
        }
        if draft.text == saved {
            // Remove stale draft matching the saved content.
            let _ = self.drafts.remove(only.id);
            self.list.end_inline_edit();
            return;
        }
        self.list.begin_inline_edit(
            only.id,
            saved,
            draft.base_hash,
            Some(fp),
            Some(draft.text),
            self.drafts.clone(),
        );
    }

    pub(super) fn preserve_draft_across_mode_switch(&mut self) {
        // Live editor text, base_text, and base_hash are preserved by
        // `Items::show_focus` across card rebuilds; flush to disk as safety.
        self.flush_active_draft_note();
    }

    pub(super) fn start_inline_edit(&mut self) -> Outcome {
        if self.delete_preview.is_some() {
            return Ok(());
        }
        let focused = self.focused_items();
        let [only] = focused.as_slice() else {
            return Ok(());
        };
        match item_editability(only) {
            Editability::Editable => {}
            Editability::ReadOnly(reason) => return Err(reason),
            Editability::NotApplicable => {
                return Err("このアイテムは内蔵エディタで編集できません".into());
            }
        }
        let saved = load_full_editable_text(only)?;
        let fp = item_draft_fingerprint(only);
        let loaded = self
            .drafts
            .load(only.id)?
            .filter(|d| draft_matches_item(d, &fp, &saved) && d.text != saved);
        let (base_hash, restored) = match loaded {
            Some(draft) => (draft.base_hash, Some(draft.text)),
            None => (content_hash(&saved), None),
        };
        self.list.begin_inline_edit(
            only.id,
            saved,
            base_hash,
            Some(fp),
            restored,
            self.drafts.clone(),
        );
        Ok(())
    }

    pub(super) fn save_inline_edit(&mut self) -> Outcome {
        let Some((item_id, base_hash, text)) = self.list.active_editor_text()
        else {
            return Ok(());
        };
        let focused = self.focused_items();
        let Some(item) = focused.iter().find(|i| i.id == item_id).cloned()
        else {
            return Err("編集対象のアイテムが見つかりません".into());
        };
        let current_saved = load_full_editable_text(&item)?;
        if text == current_saved {
            self.drafts.remove(item_id)?;
            self.list.end_inline_edit();
            self.note("保存する変更はありませんでした");
            return Ok(());
        }
        if content_hash(&current_saved) != base_hash {
            let answer = self.modal.ask_text(
                "外部変更の検知",
                "編集開始後に本体が変更されています。上書き保存しますか？",
                &["上書き保存"],
            );
            if answer.is_none() {
                return Ok(());
            }
        }
        let preserve_library =
            !matches!(item.item_kind, ItemKind::Tag | ItemKind::Type)
                && self.db.partition_origins(
                    crate::domain::rank_adjust::TAG_RANK_BOOST,
                ) > 0
                && self.db.partition_origins(
                    crate::domain::rank_adjust::TAG_RANK_UPDATED_AT,
                ) > 0;
        let target_id = if is_ttfm_managed_text(&item) {
            let mut prompt = Prompt(&self.modal);
            let mut input = InlineSaveInput {
                bytes: text.into_bytes(),
            };
            let opts = WriteOptions {
                confirm: ConfirmMode::Never,
                text_editor: Some("selector-inline".to_string()),
                ..WriteOptions::noconfirm()
            };
            let resp = self
                .db
                .edit_with_data_input_scoped(
                    &id_query(&[item_id]),
                    Some("itemdata:"),
                    QueryType::Tag,
                    opts,
                    &mut prompt,
                    &mut input,
                    preserve_library,
                )
                .map_err(|e| format!("保存に失敗しました: {e}"))?;
            resolve_saved_id(item_id, &resp)
        } else {
            let path = item_path(&item)
                .ok_or_else(|| "保存先のパスが見つかりません".to_string())?;
            // Write in place so inode and hardlinks remain unchanged.
            fs::write(&path, text.as_bytes())
                .map_err(|e| format!("ファイルの保存に失敗しました: {e}"))?;
            item_id
        };
        self.drafts.remove(item_id)?;
        if target_id != item_id {
            self.drafts.remove(target_id)?;
        }
        self.list.end_inline_edit();
        let can_preserve = preserve_library && target_id == item_id;
        if target_id == item_id {
            self.boost_rank_items_scoped_or_note(
                &[item],
                "保存しました",
                can_preserve,
            );
        } else {
            self.boost_rank_or_note(&[target_id], "保存しました");
        }
        if can_preserve && self.can_reload_focus_only(false) {
            self.reload_focus_only(false)?;
        } else if can_preserve {
            self.reload_preserving_library()?;
        } else {
            self.reload()?;
        }
        let mut changed_ids = vec![item_id];
        if target_id != item_id {
            changed_ids.push(target_id);
        }
        self.list.invalidate_thumbnails(&changed_ids);
        if self.focus != [target_id] {
            self.focus_on(vec![target_id]);
        }
        Ok(())
    }

    pub(super) fn open_focused_with(
        &mut self,
        target: ResolvedOpenApp,
    ) -> Outcome {
        if target == ResolvedOpenApp::BuiltinEditor {
            if self.delete_preview.is_some() {
                return Ok(());
            }
            return self.start_inline_edit();
        }
        let focused = self.focused_items();
        let [only] = focused.as_slice() else {
            return Ok(());
        };
        let path = item_path(only)
            .ok_or_else(|| "開く対象のパスが見つかりません".to_string())?;
        let note = launch_external_app(&path, &target)?;
        self.flush_active_draft_note();
        self.note(note);
        Ok(())
    }

    pub(super) fn set_open_app_override(
        &mut self,
        key: String,
        pref: Option<OpenAppPref>,
    ) -> Outcome {
        let is_clear = pref.is_none();
        self.ui_prefs.set_open_app_override(key.clone(), pref)?;
        if is_clear {
            self.note(format!("{key} の既定関連付けを解除しました"));
        } else {
            self.note(format!("{key} の既定関連付けを更新しました"));
        }
        Ok(())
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
        let mut boost_inlined = false;
        let query = if qtype == QueryType::Tag {
            let now = crate::domain::rank_adjust::now_unix_secs();
            if let Some((had_tags, upd)) =
                crate::domain::rank_adjust::plan_single_bucket_boost(
                    std::slice::from_ref(only),
                    now,
                )
            {
                if had_tags {
                    let _ = self.db.ensure_rank_boost_replace_strategy();
                }
                if !had_tags || self.db.has_rank_boost_replace_strategy() {
                    boost_inlined = true;
                    format!(
                        "{query} {}",
                        crate::domain::rank_adjust::format_boost_tags(upd)
                    )
                } else {
                    query
                }
            } else {
                query
            }
        } else {
            query
        };
        let resp = self
            .db
            .edit_noconfirm(&search_q, Some(&query), qtype)
            .map_err(|err| format!("名前を変更できません: {err}"))?;
        if resp.updated + resp.fs_ops + resp.deleted == 0 {
            return Err("名前を変更できませんでした".into());
        }
        if boost_inlined {
            self.note(&ok_note);
        } else {
            self.boost_rank_items_or_note(std::slice::from_ref(only), &ok_note);
        }
        self.reload()?;
        if !is_def && self.focus != [target_id] {
            self.focus_on(vec![target_id]);
        }
        Ok(())
    }
}
