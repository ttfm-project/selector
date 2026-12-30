use relm4::gtk;
use relm4::gtk::prelude::*;
use ttfm::config::ConfirmMode;
use ttfm::edit::{QueryType, WriteOptions};

use super::{App, Outcome};
use crate::domain::tags::{
    escape_ttql_quoted, id_query, tag_definition_query, tag_text,
    type_definition_query,
};
use crate::kit::dialogs::Prompt;
use crate::kit::scrolled;
use crate::operations::create_dialog::{
    build_create_menu_notice, build_create_menu_widget,
    creation_destination_text, creation_tags_text, fill_type_candidate_buttons,
    format_inherited_tags, tag_or_type_status_text,
};
use crate::operations::new_item::{
    branch_supports_choice, build_create_spec, check_dir_writable,
    creation_menu_header, creation_menu_items, def_inherited_tags,
    default_name_for_choice, parse_tag_or_type_input, plan_creation_branches,
    tag_or_type_mode_for, unwritable_file_notice, validate_branch_dirs,
    validate_creation_filename, CreateChoice, CreateExecPlan, CreationBranch,
    ParsedTagOrType, TagOrTypeMode, PROVISIONAL_ITEM_NAME,
};
use crate::operations::templates::discover_os_templates;

impl App {
    pub(super) fn templates_dir(&self) -> Option<&std::path::Path> {
        #[cfg(test)]
        {
            return self.templates_dir_override.as_deref();
        }
        #[cfg(not(test))]
        {
            None
        }
    }

    pub(super) fn can_create_for_current_query(&self) -> bool {
        if self.has_focus()
            || self.delete_preview.is_some()
            || self.query.error.is_some()
        {
            return false;
        }
        let Ok(mut branches) = plan_creation_branches(&self.query.committed)
        else {
            return false;
        };
        validate_branch_dirs(&mut branches, check_dir_writable);
        let templates = discover_os_templates(self.templates_dir());
        !creation_menu_items(&branches, &templates).is_empty()
    }

    pub(super) fn can_create_for_current_query_cached(&mut self) -> bool {
        if self.has_focus()
            || self.delete_preview.is_some()
            || self.query.error.is_some()
        {
            return false;
        }
        let tpl_dir = self.templates_dir().map(std::path::Path::to_path_buf);
        if let Some((ref q, ref cached_tpl, val)) = self.empty_create_cache {
            if q == &self.query.committed && cached_tpl == &tpl_dir {
                return val;
            }
        }
        let val = self.can_create_for_current_query();
        self.empty_create_cache =
            Some((self.query.committed.clone(), tpl_dir, val));
        val
    }

    pub(super) fn click_empty_create_card(
        &mut self,
        x: f64,
        y: f64,
    ) -> Outcome {
        if self.has_focus()
            || self.delete_preview.is_some()
            || self.query.error.is_some()
        {
            return Ok(());
        }
        let mut branches = plan_creation_branches(&self.query.committed)
            .map_err(|error| format!("クエリを解釈できません: {error}"))?;
        validate_branch_dirs(&mut branches, check_dir_writable);
        let templates = discover_os_templates(self.templates_dir());
        let menu_items = creation_menu_items(&branches, &templates);
        if menu_items.len() == 1 {
            return self.create_new_item(menu_items[0].choice.clone());
        }
        self.open_create_menu(x, y)
    }

    pub(super) fn open_create_menu(&mut self, x: f64, y: f64) -> Outcome {
        if self.has_focus()
            || self.delete_preview.is_some()
            || self.query.error.is_some()
        {
            return Ok(());
        }
        let mut branches = plan_creation_branches(&self.query.committed)
            .map_err(|error| format!("クエリを解釈できません: {error}"))?;
        validate_branch_dirs(&mut branches, check_dir_writable);
        let templates = discover_os_templates(self.templates_dir());
        let menu_items = creation_menu_items(&branches, &templates);
        let header = creation_menu_header(&branches);
        let disabled = unwritable_file_notice(&branches);
        if menu_items.is_empty() {
            let widget = if let Some(reason) = disabled.as_deref() {
                build_create_menu_widget(
                    &header,
                    &[],
                    Some(reason),
                    &self.tx,
                    &self.panel,
                )
            } else {
                let reason = branches
                    .iter()
                    .find_map(|b| b.uncreatable_reason.as_deref())
                    .unwrap_or("現在のクエリからは新規作成できません");
                build_create_menu_notice(&header, reason)
            };
            self.panel.open(&self.list.stack, x, y, &widget);
            return Ok(());
        }
        let widget = build_create_menu_widget(
            &header,
            &menu_items,
            None,
            &self.tx,
            &self.panel,
        );
        self.panel.open(&self.list.stack, x, y, &widget);
        Ok(())
    }

    fn choose_creation_branch(
        &self,
        branches: Vec<CreationBranch>,
    ) -> Option<CreationBranch> {
        match branches.as_slice() {
            [] => None,
            [only] => Some(only.clone()),
            many => {
                let labels: Vec<String> =
                    many.iter().map(|b| b.label.clone()).collect();
                let hint =
                    gtk::Label::new(Some("作成先の OR 分岐を選択してください"));
                let idx = self.modal.ask("OR 条件の選択", &hint, &labels)?;
                Some(many[idx].clone())
            }
        }
    }

    fn ask_creation_name(
        &self,
        branch: &CreationBranch,
        choice: &CreateChoice,
    ) -> Option<String> {
        let form = gtk::Box::new(gtk::Orientation::Vertical, 6);
        let dest = gtk::Label::new(Some(&creation_destination_text(branch)));
        dest.set_halign(gtk::Align::Start);
        form.append(&dest);
        if let Some(tags_text) = creation_tags_text(branch) {
            let tags_lbl = gtk::Label::new(Some(&tags_text));
            tags_lbl.set_halign(gtk::Align::Start);
            tags_lbl.add_css_class("dim-label");
            form.append(&tags_lbl);
        }
        let entry = gtk::Entry::new();
        entry.set_placeholder_text(Some(PROVISIONAL_ITEM_NAME));
        entry.set_text(&default_name_for_choice(branch, choice));
        let modal_ok = self.modal.downgrade();
        entry.connect_activate(move |_| modal_ok.submit(0));
        form.append(&entry);
        self.modal.ask("新規作成", &form, &["作成".to_string()])?;
        Some(entry.text().to_string())
    }

    fn ask_tag_or_type_name(
        &self,
        branch: &CreationBranch,
        mode: TagOrTypeMode,
    ) -> Option<String> {
        let form = gtk::Box::new(gtk::Orientation::Vertical, 6);
        let dest = gtk::Label::new(Some("作成先: タグ / タイプ定義"));
        dest.set_halign(gtk::Align::Start);
        form.append(&dest);
        let inherited = def_inherited_tags(branch);
        if let Some(tags_text) = format_inherited_tags(&inherited) {
            let tags_lbl = gtk::Label::new(Some(&tags_text));
            tags_lbl.set_halign(gtk::Align::Start);
            tags_lbl.add_css_class("dim-label");
            form.append(&tags_lbl);
        }
        let entry = gtk::Entry::new();
        entry.set_widget_name("create-tag-type-entry");
        let placeholder = match mode {
            TagOrTypeMode::TagOnly => "Type:Label",
            TagOrTypeMode::TypeOnly => "Type 名",
            TagOrTypeMode::Either => "Type 名（:Label でタグ定義）",
        };
        entry.set_placeholder_text(Some(placeholder));
        if let Some(default) = &branch.default_name {
            entry.set_text(default);
        }
        form.append(&entry);

        let status = gtk::Label::new(None);
        status.set_widget_name("create-tag-type-status");
        status.add_css_class("dim-label");
        status.set_halign(gtk::Align::Start);
        status.set_xalign(0.0);
        status.set_wrap(true);
        status.set_text(&tag_or_type_status_text(
            &self.db,
            &entry.text(),
            mode,
        ));
        form.append(&status);

        let cand_list = gtk::Box::new(gtk::Orientation::Vertical, 2);
        let cand_scroll = scrolled(&cand_list, false);
        cand_scroll.set_widget_name("create-type-candidates");
        cand_scroll.set_propagate_natural_height(true);
        cand_scroll.set_max_content_height(180);
        let all_types = self.db.all_type_names();
        fill_type_candidate_buttons(
            &cand_list,
            &cand_scroll,
            &entry,
            &all_types,
        );
        form.append(&cand_scroll);

        let (db_cb, status_cb, list_cb, scroll_cb) = (
            self.db.clone(),
            status.downgrade(),
            cand_list.downgrade(),
            cand_scroll.downgrade(),
        );
        entry.connect_changed(move |e| {
            if let Some(status_cb) = status_cb.upgrade() {
                status_cb.set_text(&tag_or_type_status_text(
                    &db_cb,
                    &e.text(),
                    mode,
                ));
            }
            if let (Some(list_cb), Some(scroll_cb)) =
                (list_cb.upgrade(), scroll_cb.upgrade())
            {
                fill_type_candidate_buttons(
                    &list_cb, &scroll_cb, e, &all_types,
                );
            }
        });
        let modal_ok = self.modal.downgrade();
        entry.connect_activate(move |_| modal_ok.submit(0));

        self.modal
            .ask("タグ / タイプの作成", &form, &["作成".to_string()])?;
        Some(entry.text().to_string())
    }

    fn create_tag_or_type(&mut self, branch: &CreationBranch) -> Outcome {
        let mode = tag_or_type_mode_for(std::slice::from_ref(branch));
        let Some(input) = self.ask_tag_or_type_name(branch, mode) else {
            return Ok(());
        };
        let parsed =
            parse_tag_or_type_input(&input, mode).map_err(str::to_string)?;
        let inherited = def_inherited_tags(branch);
        let edit_str = (!inherited.is_empty()).then(|| {
            inherited.iter().map(tag_text).collect::<Vec<_>>().join(" ")
        });
        let mut prompt = Prompt(&self.modal);
        let opts = WriteOptions::interactive().on_confirm(ConfirmMode::Never);
        let (target_query, default_rank, ok_note) = match parsed {
            ParsedTagOrType::Type(tag_type) => {
                let created = if edit_str.is_some() {
                    self.db.create_type_deferred_rank(&tag_type)
                } else {
                    self.db.create_type(&tag_type)
                }
                .map_err(|e| format!("Type を登録できません: {e}"))?;
                if !created {
                    self.note(format!("Type は既に存在します: {tag_type}"));
                    return Ok(());
                }
                (
                    type_definition_query(&tag_type),
                    crate::domain::rank_adjust::CREATED_TYPE_RANK,
                    format!("Type を登録しました: {tag_type}"),
                )
            }
            ParsedTagOrType::Tag(tag) => {
                let created = if edit_str.is_some() {
                    self.db.create_tag_deferred_rank(&tag)
                } else {
                    self.db.create_tag(&tag)
                }
                .map_err(|e| format!("タグ定義を登録できません: {e}"))?;
                if !created {
                    self.note(format!("タグ定義は既に存在します: {tag}"));
                    return Ok(());
                }
                (
                    tag_definition_query(&tag),
                    crate::domain::rank_adjust::CREATED_ITEM_RANK,
                    format!("タグ定義を登録しました: {tag}"),
                )
            }
        };
        if let Some(edit) = edit_str {
            let has_explicit_rank = inherited.iter().any(|t| {
                t.tag_type() == ttfm::TagType::Base(ttfm::types::SType::Rank)
            });
            let combined = if has_explicit_rank {
                edit
            } else {
                format!("{edit} rank:{default_rank}")
            };
            self.db
                .edit_with_options(
                    &target_query,
                    Some(&combined),
                    QueryType::Tag,
                    opts,
                    &mut prompt,
                )
                .map_err(|e| format!("タグを付与できません: {e}"))?;
        }
        self.reload()?;
        self.note(ok_note);
        Ok(())
    }

    pub(super) fn create_new_item(&mut self, choice: CreateChoice) -> Outcome {
        if self.query.error.is_some() {
            return Err("構文エラー中は新規作成できません".into());
        }
        let mut all_branches = plan_creation_branches(&self.query.committed)
            .map_err(|error| format!("クエリを解釈できません: {error}"))?;
        validate_branch_dirs(&mut all_branches, check_dir_writable);
        let matching: Vec<CreationBranch> = all_branches
            .into_iter()
            .filter(|b| branch_supports_choice(b, &choice))
            .collect();
        let Some(branch) = self.choose_creation_branch(matching) else {
            return Ok(());
        };
        if choice == CreateChoice::TagOrType {
            return self.create_tag_or_type(&branch);
        }
        let Some(name_input) = self.ask_creation_name(&branch, &choice) else {
            return Ok(());
        };
        if matches!(choice, CreateChoice::TextFile | CreateChoice::Template(_))
            && branch.parentdir.is_some()
        {
            validate_creation_filename(&name_input).map_err(str::to_string)?;
        }
        let plan = build_create_spec(&branch, &choice, &name_input);
        let mut prompt = Prompt(&self.modal);
        let opts = WriteOptions::interactive().on_confirm(ConfirmMode::Never);
        let created_count = match plan {
            CreateExecPlan::Single { search, edit } => {
                let resp = self
                    .db
                    .edit_with_options(
                        &search,
                        edit.as_deref(),
                        QueryType::Tag,
                        opts,
                        &mut prompt,
                    )
                    .map_err(|e| format!("新規作成に失敗しました: {e}"))?;
                resp.new_items + resp.fs_ops + resp.updated
            }
            CreateExecPlan::TemplateIntoDir {
                temp_edit,
                target_path,
            } => {
                let created = self
                    .db
                    .edit_with_options(
                        "new:::",
                        Some(&temp_edit),
                        QueryType::Tag,
                        opts.clone(),
                        &mut prompt,
                    )
                    .map_err(|e| format!("新規作成に失敗しました: {e}"))?;
                let Some(id) = created.edited_items.first().copied() else {
                    self.note("新規作成は適用されませんでした");
                    return Ok(());
                };
                let escaped =
                    escape_ttql_quoted(&target_path.to_string_lossy(), false);
                let move_res = self.db.edit_with_options(
                    &id_query(&[id]),
                    Some(&format!("path:\"{escaped}\"")),
                    QueryType::Tag,
                    opts,
                    &mut prompt,
                );
                match move_res {
                    Ok(moved) if moved.fs_ops > 0 || moved.updated > 0 => {
                        moved.fs_ops + moved.updated
                    }
                    Ok(_) => {
                        // Roll back temporary itemfile if move was cancelled/skipped.
                        let _ = self.db.edit_noconfirm(
                            &id_query(&[id]),
                            Some("item_id:"),
                            QueryType::Untag,
                        );
                        self.note("新規作成をキャンセルしました");
                        return Ok(());
                    }
                    Err(e) => {
                        // Roll back temporary itemfile on move failure.
                        let _ = self.db.edit_noconfirm(
                            &id_query(&[id]),
                            Some("item_id:"),
                            QueryType::Untag,
                        );
                        return Err(format!("配置に失敗しました: {e}"));
                    }
                }
            }
        };
        if created_count == 0 {
            self.note("新規作成は適用されませんでした");
            return Ok(());
        }
        self.reload()?;
        self.note("新規アイテムを作成しました");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kit::overlay::Panel;
    use crate::operations::new_item::CreationMenuItem;
    use crate::operations::templates::OsTemplate;

    #[test]
    fn create_menu_buttons_show_plus_header_and_icon_label_rows() {
        crate::on_gtk_thread(|| {
            let (tx, _rx) = relm4::channel::<crate::app::Msg>();
            let overlay = gtk::Overlay::new();
            let panel = Panel::new(&overlay);
            let tpl = OsTemplate {
                display_name: "Memo.md".into(),
                filename: "Memo.md".into(),
                path: std::path::PathBuf::from("/tmp/Memo.md"),
            };
            let items = vec![
                CreationMenuItem {
                    label: "アイテム".into(),
                    choice: CreateChoice::Item,
                    is_template: false,
                },
                CreationMenuItem {
                    label: "テキストファイル".into(),
                    choice: CreateChoice::TextFile,
                    is_template: false,
                },
                CreationMenuItem {
                    label: "タグ / タイプ".into(),
                    choice: CreateChoice::TagOrType,
                    is_template: false,
                },
                CreationMenuItem {
                    label: "Memo.md".into(),
                    choice: CreateChoice::Template(tpl),
                    is_template: true,
                },
            ];
            let scroller = build_create_menu_widget(
                "+新規作成",
                &items,
                None,
                &tx,
                &panel,
            );
            let all = crate::widget_descendants(scroller.upcast_ref());
            let header = all
                .iter()
                .find(|w| w.widget_name() == "create-menu-header")
                .and_then(|w| w.downcast_ref::<gtk::Label>())
                .expect("create menu header must exist");
            assert_eq!(header.text().as_str(), "+新規作成");
            assert!(!all.iter().any(|w| w.widget_name() == "create-menu-plus"));

            let btns: Vec<gtk::Button> = all
                .into_iter()
                .filter_map(|w| w.downcast::<gtk::Button>().ok())
                .collect();
            assert_eq!(btns.len(), 4);
            let expected =
                ["アイテム", "テキストファイル", "タグ / タイプ", "Memo.md"];
            for (btn, want_label) in btns.iter().zip(expected) {
                let row = btn
                    .child()
                    .and_downcast::<gtk::Box>()
                    .expect("create menu button must wrap icon and label");
                let icon = row
                    .first_child()
                    .and_downcast::<gtk::Image>()
                    .expect("row must start with icon");
                let label = icon
                    .next_sibling()
                    .and_downcast::<gtk::Label>()
                    .expect("text label must follow icon");
                assert_eq!(label.text().as_str(), want_label);
            }

            let disabled = build_create_menu_widget(
                "+新規作成 (/ro/dir)",
                &[],
                Some("書き込み権限がありません"),
                &tx,
                &panel,
            );
            let d_all = crate::widget_descendants(disabled.upcast_ref());
            let d_header = d_all
                .iter()
                .find(|w| w.widget_name() == "create-menu-header")
                .and_then(|w| w.downcast_ref::<gtk::Label>())
                .expect("disabled header must render");
            assert_eq!(d_header.text().as_str(), "+新規作成 (/ro/dir)");
            let notice = d_all
                .iter()
                .find(|w| w.widget_name() == "create-menu-disabled")
                .and_then(|w| w.downcast_ref::<gtk::Label>())
                .expect("disabled notice must render");
            assert_eq!(notice.text().as_str(), "(ファイル作成不可)");
            assert_eq!(
                notice.tooltip_text().as_deref(),
                Some("書き込み権限がありません")
            );
        });
    }
}
