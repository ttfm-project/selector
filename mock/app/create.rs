use relm4::gtk;
use relm4::gtk::prelude::*;
use ttfm::config::ConfirmMode;
use ttfm::edit::{QueryType, WriteOptions};

use super::{App, Outcome};
use crate::model::new_item::{
    branch_supports_choice, build_create_spec, creation_menu_items,
    default_name_for_choice, plan_creation_branches, CreateChoice,
    CreateExecPlan, CreationBranch, PROVISIONAL_ITEM_NAME,
};
use crate::model::open_apps::{resolve_gicon_image, template_icon};
use crate::model::tags::{escape_ttql_quoted, id_query};
use crate::model::templates::discover_os_templates;
use crate::ui::dialogs::Prompt;
use crate::ui::scrolled;

fn creation_destination_text(branch: &CreationBranch) -> String {
    match &branch.parentdir {
        Some(dir) => format!("作成先: {}", dir.display()),
        None => "作成先: TTFM Itemfile / アイテム".to_string(),
    }
}

fn creation_tags_text(branch: &CreationBranch) -> Option<String> {
    if branch.tags.is_empty() {
        return None;
    }
    let joined = branch
        .tags
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    Some(format!("付与されるタグ: {joined}"))
}

fn build_create_menu_widget(
    items: &[crate::model::new_item::CreationMenuItem],
    tx: &relm4::Sender<super::Msg>,
    panel: &crate::ui::overlay::Panel,
) -> gtk::ScrolledWindow {
    let list = gtk::Box::new(gtk::Orientation::Vertical, 2);
    list.set_margin_top(4);
    list.set_margin_bottom(4);
    list.set_margin_start(4);
    list.set_margin_end(4);
    let mut inserted_sep = false;
    for entry in items {
        if entry.is_template && !inserted_sep {
            list.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
            inserted_sep = true;
        }
        let btn = gtk::Button::new();
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let icon = match &entry.choice {
            CreateChoice::Item => {
                let img = gtk::Image::from_icon_name("avatar-default-symbolic");
                img.set_pixel_size(16);
                img
            }
            CreateChoice::TextFile => {
                let img = gtk::Image::from_icon_name("text-x-generic-symbolic");
                img.set_pixel_size(16);
                img
            }
            CreateChoice::Template(tpl) => resolve_gicon_image(
                template_icon(&tpl.path).as_ref(),
                "text-x-generic-symbolic",
                16,
            ),
        };
        let lbl = gtk::Label::new(Some(&entry.label));
        lbl.set_halign(gtk::Align::Start);
        lbl.set_xalign(0.0);
        row.append(&icon);
        row.append(&lbl);
        btn.set_child(Some(&row));
        btn.add_css_class("flat");
        let (tx, panel, choice) =
            (tx.clone(), panel.clone(), entry.choice.clone());
        btn.connect_clicked(move |_| {
            panel.close();
            tx.emit(super::Msg::CreateNewItem(choice.clone()));
        });
        list.append(&btn);
    }
    let scroller = scrolled(&list, false);
    scroller.set_propagate_natural_height(true);
    scroller.set_max_content_height(320);
    scroller.set_propagate_natural_width(true);
    scroller.set_max_content_width(420);
    scroller
}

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

    pub(super) fn open_create_menu(&mut self, x: f64, y: f64) -> Outcome {
        if self.has_focus()
            || self.delete_preview.is_some()
            || self.query.error.is_some()
        {
            return Ok(());
        }
        let branches = plan_creation_branches(&self.query.committed)
            .map_err(|error| format!("クエリを解釈できません: {error}"))?;
        let templates = discover_os_templates(self.templates_dir());
        let menu_items = creation_menu_items(&branches, &templates);
        if menu_items.is_empty() {
            let reason = branches
                .iter()
                .find_map(|b| b.uncreatable_reason.as_deref())
                .unwrap_or("現在のクエリからは新規作成できません");
            self.note(reason);
            return Ok(());
        }
        let widget =
            build_create_menu_widget(&menu_items, &self.tx, &self.panel);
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
        form.append(&entry);
        self.modal.ask("新規作成", &form, &["作成".to_string()])?;
        Some(entry.text().to_string())
    }

    pub(super) fn create_new_item(&mut self, choice: CreateChoice) -> Outcome {
        if self.query.error.is_some() {
            return Err("構文エラー中は新規作成できません".into());
        }
        let all_branches = plan_creation_branches(&self.query.committed)
            .map_err(|error| format!("クエリを解釈できません: {error}"))?;
        let matching: Vec<CreationBranch> = all_branches
            .into_iter()
            .filter(|b| branch_supports_choice(b, &choice))
            .collect();
        let Some(branch) = self.choose_creation_branch(matching) else {
            return Ok(());
        };
        let Some(name_input) = self.ask_creation_name(&branch, &choice) else {
            return Ok(());
        };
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
    use crate::model::new_item::CreationMenuItem;
    use crate::model::templates::OsTemplate;
    use crate::ui::overlay::Panel;

    #[test]
    fn create_menu_buttons_include_leading_icons_for_all_kinds() {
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
                    label: "新規アイテム".into(),
                    choice: CreateChoice::Item,
                    is_template: false,
                },
                CreationMenuItem {
                    label: "新規テキストファイル".into(),
                    choice: CreateChoice::TextFile,
                    is_template: false,
                },
                CreationMenuItem {
                    label: "Memo.md".into(),
                    choice: CreateChoice::Template(tpl),
                    is_template: true,
                },
            ];
            let scroller = build_create_menu_widget(&items, &tx, &panel);
            let btns: Vec<gtk::Button> =
                crate::widget_descendants(scroller.upcast_ref())
                    .into_iter()
                    .filter_map(|w| w.downcast::<gtk::Button>().ok())
                    .collect();
            assert_eq!(btns.len(), 3);
            for btn in &btns {
                let row = btn
                    .child()
                    .and_downcast::<gtk::Box>()
                    .expect("create menu button must wrap icon and label");
                assert!(row
                    .first_child()
                    .and_downcast::<gtk::Image>()
                    .is_some());
            }
        });
    }
}
