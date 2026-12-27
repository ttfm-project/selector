use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;
use ttfm::TagType;

use crate::app::Msg;
use crate::browser::prefs::{
    column_title, normalize_list_columns, DEFAULT_LIST_COLUMNS,
};
use crate::domain::TagCatalog;
use crate::kit::{clear, Tx, UiShell};

pub(in crate::browser) fn move_column(
    cols: &[String],
    idx: usize,
    delta: isize,
) -> Vec<String> {
    let next_idx = idx as isize + delta;
    if idx == 0 || next_idx < 1 || next_idx as usize >= cols.len() {
        return cols.to_vec();
    }
    let mut out = cols.to_vec();
    out.swap(idx, next_idx as usize);
    normalize_list_columns(&out)
}

pub(in crate::browser) fn remove_column(
    cols: &[String],
    target: &str,
) -> Vec<String> {
    if target == "name" {
        return cols.to_vec();
    }
    let out: Vec<String> = cols
        .iter()
        .filter(|c| c.as_str() != target)
        .cloned()
        .collect();
    normalize_list_columns(&out)
}

pub(in crate::browser) fn add_column(
    cols: &[String],
    col_id: &str,
) -> Vec<String> {
    let mut out = cols.to_vec();
    out.push(col_id.to_string());
    normalize_list_columns(&out)
}

pub(in crate::browser) fn candidate_columns_from(
    all_type_names: &[String],
    active: &[String],
    filter: &str,
) -> Vec<String> {
    let used: HashSet<&str> = active.iter().map(String::as_str).collect();
    let needle = filter.trim().to_ascii_lowercase();
    let mut seen = HashSet::new();
    let mut defaults = Vec::new();
    for base in &DEFAULT_LIST_COLUMNS[1..] {
        let key = (*base).to_string();
        if seen.insert(key.clone()) {
            defaults.push(key);
        }
    }
    let mut user_types = Vec::new();
    let mut system_types = Vec::new();
    for name in all_type_names {
        let low = name.trim().to_ascii_lowercase();
        if low.is_empty() || low == "name" || !seen.insert(low.clone()) {
            continue;
        }
        if matches!(TagType::from(low.as_str()), TagType::Custom(_)) {
            user_types.push(low);
        } else {
            system_types.push(low);
        }
    }
    user_types.sort();
    system_types.sort();
    defaults
        .into_iter()
        .chain(user_types)
        .chain(system_types)
        .filter(|c| !used.contains(c.as_str()))
        .filter(|c| {
            if needle.is_empty() {
                return true;
            }
            let title = column_title(c).to_ascii_lowercase();
            c.contains(&needle) || title.contains(&needle)
        })
        .collect()
}

fn col_action_btn(
    icon: &str,
    name: &str,
    sensitive: bool,
    on_click: impl Fn() + 'static,
) -> gtk::Button {
    let btn = gtk::Button::from_icon_name(icon);
    btn.add_css_class("flat");
    btn.set_sensitive(sensitive);
    btn.set_widget_name(name);
    btn.connect_clicked(move |_| on_click());
    btn
}

#[derive(Clone)]
struct ColumnsPanelState {
    cols: Rc<RefCell<Vec<String>>>,
    all_types: Rc<Vec<String>>,
    active_box: glib::WeakRef<gtk::Box>,
    candidates_box: glib::WeakRef<gtk::Box>,
    search: glib::WeakRef<gtk::SearchEntry>,
    tx: Tx,
}

impl ColumnsPanelState {
    fn refresh(&self) {
        let current = self.cols.borrow().clone();
        let filter = self
            .search
            .upgrade()
            .map(|e| e.text().to_string())
            .unwrap_or_default();
        self.fill_active(&current);
        self.fill_candidates(&current, &filter);
    }

    fn apply(&self, next: Vec<String>, clear_search: bool) {
        *self.cols.borrow_mut() = next.clone();
        self.tx.emit(Msg::SetListColumns(next));
        if clear_search {
            if let Some(entry) = self.search.upgrade() {
                entry.set_text("");
            }
        }
        self.refresh();
    }

    fn fill_active(&self, current: &[String]) {
        let Some(active_box) = self.active_box.upgrade() else {
            return;
        };
        clear(&active_box);
        let total = current.len();
        for (idx, col_id) in current.iter().enumerate() {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
            let label = gtk::Label::new(Some(&column_title(col_id)));
            label.set_halign(gtk::Align::Start);
            label.set_hexpand(true);
            row.append(&label);
            if col_id == "name" {
                active_box.append(&row);
                continue;
            }
            let st = self.clone();
            row.append(&col_action_btn(
                "go-up-symbolic",
                &format!("col-up-{col_id}"),
                idx > 1,
                move || {
                    let next = move_column(&st.cols.borrow(), idx, -1);
                    st.apply(next, false);
                },
            ));
            let st = self.clone();
            row.append(&col_action_btn(
                "go-down-symbolic",
                &format!("col-down-{col_id}"),
                idx + 1 < total,
                move || {
                    let next = move_column(&st.cols.borrow(), idx, 1);
                    st.apply(next, false);
                },
            ));
            let (st, id_own) = (self.clone(), col_id.clone());
            row.append(&col_action_btn(
                "window-close-symbolic",
                &format!("col-remove-{col_id}"),
                true,
                move || {
                    let next = remove_column(&st.cols.borrow(), &id_own);
                    st.apply(next, false);
                },
            ));
            active_box.append(&row);
        }
    }

    fn fill_candidates(&self, current: &[String], filter: &str) {
        let Some(candidates_box) = self.candidates_box.upgrade() else {
            return;
        };
        clear(&candidates_box);
        let cands = candidate_columns_from(&self.all_types, current, filter);
        let mut shown = 0usize;
        for cand in &cands {
            let btn =
                gtk::Button::with_label(&format!("＋ {}", column_title(cand)));
            btn.add_css_class("flat");
            btn.set_halign(gtk::Align::Fill);
            btn.set_widget_name(&format!("col-add-{cand}"));
            if let Some(lbl) = btn.child().and_downcast::<gtk::Label>() {
                lbl.set_halign(gtk::Align::Start);
                lbl.set_xalign(0.0);
            }
            let (st, id_own) = (self.clone(), cand.clone());
            btn.connect_clicked(move |_| {
                let next = add_column(&st.cols.borrow(), &id_own);
                st.apply(next, false);
            });
            candidates_box.append(&btn);
            shown += 1;
        }
        let trimmed = filter.trim().to_ascii_lowercase();
        if !trimmed.is_empty()
            && !current.contains(&trimmed)
            && !cands.contains(&trimmed)
        {
            let custom =
                gtk::Button::with_label(&format!("＋ {trimmed} を追加"));
            custom.add_css_class("flat");
            custom.set_halign(gtk::Align::Fill);
            custom.set_widget_name("col-add-custom");
            if let Some(lbl) = custom.child().and_downcast::<gtk::Label>() {
                lbl.set_halign(gtk::Align::Start);
                lbl.set_xalign(0.0);
            }
            let (st, id_own) = (self.clone(), trimmed);
            custom.connect_clicked(move |_| {
                let next = add_column(&st.cols.borrow(), &id_own);
                st.apply(next, true);
            });
            candidates_box.append(&custom);
            shown += 1;
        }
        if shown == 0 {
            let empty = gtk::Label::new(Some("候補なし"));
            empty.add_css_class("dim-label");
            empty.set_halign(gtk::Align::Start);
            candidates_box.append(&empty);
        }
    }
}

pub(in crate::browser) fn build_columns_panel(
    cols: &[String],
    has_custom_widths: bool,
    shell: &UiShell,
    catalog: &dyn TagCatalog,
) -> gtk::Box {
    let panel_box = gtk::Box::new(gtk::Orientation::Vertical, 6);
    panel_box.add_css_class("list-columns-panel");
    panel_box.set_size_request(240, -1);

    let heading = gtk::Label::new(Some("表示列（詳細リスト）"));
    heading.add_css_class("dim-label");
    heading.set_halign(gtk::Align::Start);
    panel_box.append(&heading);

    let active_box = gtk::Box::new(gtk::Orientation::Vertical, 2);
    panel_box.append(&active_box);

    panel_box.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    let add_label = gtk::Label::new(Some("列を追加"));
    add_label.add_css_class("dim-label");
    add_label.set_halign(gtk::Align::Start);
    panel_box.append(&add_label);

    let search = gtk::SearchEntry::new();
    search.set_widget_name("list-columns-search");
    search.set_placeholder_text(Some("Type 名で絞り込み / 追加"));
    panel_box.append(&search);

    let candidates_box = gtk::Box::new(gtk::Orientation::Vertical, 2);
    let scroller = gtk::ScrolledWindow::new();
    scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    scroller.set_min_content_height(140);
    scroller.set_max_content_height(220);
    scroller.set_child(Some(&candidates_box));
    panel_box.append(&scroller);

    panel_box.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    let reset_all = gtk::Button::with_label("全ての列幅をリセット");
    reset_all.set_widget_name("col-reset-all-widths-btn");
    reset_all.add_css_class("flat");
    reset_all.set_halign(gtk::Align::Fill);
    reset_all.set_sensitive(has_custom_widths);
    let (panel, tx) = (shell.panel.clone(), shell.tx.clone());
    reset_all.connect_clicked(move |_| {
        panel.close();
        tx.emit(Msg::ResetListColumnWidths);
    });
    panel_box.append(&reset_all);

    let state = ColumnsPanelState {
        cols: Rc::new(RefCell::new(cols.to_vec())),
        all_types: Rc::new(catalog.all_type_names()),
        active_box: active_box.downgrade(),
        candidates_box: candidates_box.downgrade(),
        search: search.downgrade(),
        tx: shell.tx.clone(),
    };
    state.refresh();
    let st_chg = state.clone();
    search.connect_changed(move |entry| {
        let current = st_chg.cols.borrow().clone();
        st_chg.fill_candidates(&current, &entry.text());
    });
    panel_box
}

#[cfg(test)]
mod tests {
    use relm4::gtk;
    use relm4::gtk::prelude::*;

    use super::{build_columns_panel, candidate_columns_from};
    use crate::app::Msg;
    use crate::domain::db::Db;
    use crate::kit::overlay::Panel;
    use crate::kit::UiShell;

    #[test]
    fn candidate_columns_sorts_defaults_user_system_matches_jp_and_uncapped() {
        let mut names: Vec<String> =
            (0..20).map(|i| format!("z_sys_{i:02}")).collect();
        names.push("extension".into());
        names.push("alpha_user".into());
        names.push("beta_user".into());
        names.push("size".into());
        names.push("rank".into());

        let active = vec!["name".into(), "size".into()];
        let all = candidate_columns_from(&names, &active, "");
        assert!(all.len() > 20, "must not cap at 12: {}", all.len());
        assert!(!all.contains(&"name".into()));
        assert!(!all.contains(&"size".into()));
        assert_eq!(all[0], "mtime");
        assert_eq!(all[1], "parentdir");
        let alpha_pos = all.iter().position(|c| c == "alpha_user").unwrap();
        let beta_pos = all.iter().position(|c| c == "beta_user").unwrap();
        let ext_pos = all.iter().position(|c| c == "extension").unwrap();
        assert!(alpha_pos < beta_pos);
        assert!(beta_pos < ext_pos);

        let ext = candidate_columns_from(&names, &active, "extension");
        assert_eq!(ext, vec!["extension"]);
        let jp = candidate_columns_from(&names, &active, "場所");
        assert_eq!(jp, vec!["parentdir"]);
    }

    #[test]
    fn columns_panel_search_keeps_entry_alive_and_finds_extension_and_user() {
        crate::on_gtk_thread(|| {
            let db = Db::shared_samples();
            let (tx, _rx) = relm4::channel::<Msg>();
            let overlay = gtk::Overlay::new();
            let shell = UiShell {
                tx,
                panel: Panel::new(&overlay),
            };
            let panel = build_columns_panel(
                &["name".into(), "parentdir".into()],
                false,
                &shell,
                db.as_ref(),
            );
            let search = crate::widget_descendants(panel.upcast_ref())
                .into_iter()
                .find(|w| w.widget_name() == "list-columns-search")
                .and_then(|w| w.downcast::<gtk::SearchEntry>().ok())
                .expect("persistent search entry must exist");

            search.set_text("extension");
            let after_ext = crate::widget_descendants(panel.upcast_ref());
            let still_same = after_ext
                .iter()
                .find(|w| w.widget_name() == "list-columns-search")
                .expect("search entry must not be destroyed");
            assert_eq!(still_same, search.upcast_ref::<gtk::Widget>());
            assert!(after_ext
                .iter()
                .any(|w| w.widget_name() == "col-add-extension"));

            search.set_text("project");
            let after_proj = crate::widget_descendants(panel.upcast_ref());
            assert!(after_proj
                .iter()
                .any(|w| w.widget_name() == "col-add-project"));

            search.set_text("zzz_nonexistent_col");
            let after_custom = crate::widget_descendants(panel.upcast_ref());
            assert!(after_custom
                .iter()
                .any(|w| w.widget_name() == "col-add-custom"));

            search.set_text("parentdir");
            let after_none = crate::widget_descendants(panel.upcast_ref());
            assert!(after_none.iter().any(|w| {
                w.downcast_ref::<gtk::Label>()
                    .is_some_and(|l| l.text() == "候補なし")
            }));
        });
    }
}
