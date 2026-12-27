use std::cell::RefCell;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;
use ttfm::TagType;

use super::helpers::{collect, drain, named, pump_once};
use crate::app::{ChipTarget, Msg, QueryApplyMode, SingleChip};
use crate::assert_replace_mode_icon;
use crate::domain::db::Db;
use crate::domain::prefs::{ClickMode, ClickModePrefs, UiPrefsStore};
use crate::domain::tags::parse_tag;
use crate::inspector::{ClickMods, Side, SideTab};
use crate::kit::dnd::{can_accept_drop, Payload, Zone};
use crate::kit::overlay::Panel;
use crate::kit::UiShell;
use crate::query_bar::Bar;
use crate::query_bar::{
    analyze_query_chips, apply_func_to_block, blocks, join_diff, join_nest,
    remove_and_tag, remove_diff_tag, remove_diff_type, remove_func_tag,
    remove_func_type, remove_nest_type, remove_or_tag, ChipQueryRole, QueryBar,
    QueryFunc, STAR_QUERY,
};
use crate::test_support::TempHome;

fn find_chip_by_label(root: &impl IsA<gtk::Widget>, text: &str) -> gtk::Widget {
    let mut stack = vec![root.upcast_ref::<gtk::Widget>().clone()];
    while let Some(w) = stack.pop() {
        let is_chip =
            w.has_css_class("tag-chip") || w.has_css_class("tag-chip-selected");
        let matches_label = w.tooltip_text().as_deref() == Some(text)
            || w.downcast_ref::<gtk::Label>()
                .is_some_and(|l| l.label() == text)
            || w.downcast_ref::<gtk::Button>()
                .and_then(|b| b.label())
                .is_some_and(|l| l == text);
        if is_chip && matches_label {
            return w;
        }
        let mut child = w.first_child();
        while let Some(c) = child {
            child = c.next_sibling();
            stack.push(c);
        }
    }
    panic!("chip {text} not found");
}

#[test]
fn click_mode_prefs_persist_and_reload() {
    let dir = TempHome::new("click-mode-prefs-e2e");
    let mut store = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert_eq!(
        store.data.click_mode,
        ClickModePrefs {
            cycle: vec![ClickMode::Replace, ClickMode::Or, ClickMode::And],
            ctrl: ClickMode::Or,
            alt: ClickMode::And,
        }
    );

    let custom = ClickModePrefs {
        cycle: vec![ClickMode::Replace, ClickMode::Diff, ClickMode::Nest],
        ctrl: ClickMode::Diff,
        alt: ClickMode::Nest,
    };
    store.set_click_mode(custom.clone()).unwrap();

    let reloaded = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert_eq!(reloaded.data.click_mode, custom);
}

#[test]
fn right_pane_click_modes_diff_and_nest_work_end_to_end() {
    crate::on_gtk_thread(|| {
        let db = Db::shared_samples();
        let (tx, rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let shell = UiShell {
            tx,
            panel: Panel::new(&overlay),
        };
        let seen = Rc::new(RefCell::new(Vec::new()));
        glib::MainContext::default().spawn_local(collect(rx, seen.clone()));

        let side = Side::new(&shell, db.clone(), db.clone());
        overlay.set_child(Some(&side.inspector));
        let _win = crate::test_window(420, 620, &overlay);
        side.apply_click_mode_prefs(ClickModePrefs {
            cycle: vec![ClickMode::Replace, ClickMode::Diff, ClickMode::Nest],
            ctrl: ClickMode::Diff,
            alt: ClickMode::Nest,
        });
        side.show_inspector(0, Vec::new(), 1);
        pump_once();

        let mode_btn = named(&side.inspector, "side-click-mode")
            .downcast::<gtk::Button>()
            .unwrap();
        assert_replace_mode_icon(&mode_btn);

        let tag = parse_tag("status:todo").unwrap();
        side.simulate_tag_click_mods(
            &tag,
            ClickMods {
                ctrl: true,
                ..Default::default()
            },
        );
        let msgs = drain(&seen);
        assert!(msgs.iter().any(|m| matches!(
            m,
            Msg::ApplyChipQuery {
                mode: QueryApplyMode::Diff,
                target: ChipTarget::Tags(t),
            } if t == &[tag.clone()]
        )));

        mode_btn.emit_clicked();
        assert_eq!(mode_btn.label().as_deref(), Some("-"));
        mode_btn.emit_clicked();
        assert_eq!(mode_btn.label().as_deref(), Some("&:"));
        assert_eq!(side.tab(), SideTab::Types);

        let proj = TagType::from("project");
        drain(&seen);
        side.simulate_type_click_mods(&proj, ClickMods::default());
        let msgs = drain(&seen);
        assert!(msgs.iter().any(|m| matches!(
            m,
            Msg::ApplyChipQuery {
                mode: QueryApplyMode::Nest,
                target: ChipTarget::Types(t),
            } if t == &[proj.clone()]
        )));

        assert_eq!(join_diff("project:", "status:"), "project: -: status:");
        assert_eq!(
            join_diff("project:", "status:todo"),
            "project: - status:todo"
        );
        assert_eq!(
            join_nest("sum(size:)", "project:"),
            "project: &: sum(size:)"
        );
        assert_eq!(
            join_nest("project: &: sum(size:)", "extension:"),
            "project: &: extension: &: sum(size:)"
        );
    });
}

#[test]
fn type_mode_auto_syncs_and_resets_on_manual_turn_off() {
    crate::on_gtk_thread(|| {
        let db = Db::shared_samples();
        let (tx, _rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let shell = UiShell {
            tx,
            panel: Panel::new(&overlay),
        };
        let side = Side::new(&shell, db.clone(), db.clone());
        overlay.set_child(Some(&side.inspector));
        let _win = crate::test_window(420, 620, &overlay);
        side.apply_click_mode_prefs(ClickModePrefs {
            cycle: vec![ClickMode::Replace, ClickMode::Nest],
            ctrl: ClickMode::Or,
            alt: ClickMode::Nest,
        });
        side.show_inspector(0, Vec::new(), 1);
        pump_once();

        let type_toggle = named(&side.inspector, "side-type-toggle")
            .downcast::<gtk::Button>()
            .unwrap();
        let mode_btn = named(&side.inspector, "side-click-mode")
            .downcast::<gtk::Button>()
            .unwrap();
        let func_btn = named(&side.inspector, "side-func-mode")
            .downcast::<gtk::Button>()
            .unwrap();

        assert_eq!(side.tab(), SideTab::Grouped);
        mode_btn.emit_clicked();
        assert_eq!(mode_btn.label().as_deref(), Some("&:"));
        assert_eq!(side.tab(), SideTab::Types);
        assert!(type_toggle.has_css_class("side-type-active"));

        mode_btn.emit_clicked();
        assert_replace_mode_icon(&mode_btn);
        assert_eq!(side.tab(), SideTab::Grouped);

        mode_btn.emit_clicked();
        assert_eq!(mode_btn.label().as_deref(), Some("&:"));
        assert_eq!(side.tab(), SideTab::Types);
        type_toggle.emit_clicked(); // Types -> Tags resets forced Nest
        assert_eq!(side.tab(), SideTab::Tags);
        assert_replace_mode_icon(&mode_btn);

        // Id -> n (count) -> sum (auto Types) -> avg -> ... -> Id (restores)
        func_btn.emit_clicked();
        assert_eq!(func_btn.label().as_deref(), Some("n"));
        assert_eq!(side.tab(), SideTab::Tags);
        func_btn.emit_clicked();
        assert_eq!(func_btn.label().as_deref(), Some("Σ"));
        assert_eq!(side.tab(), SideTab::Types);

        type_toggle.emit_clicked(); // Types -> Tags resets forced Sum
        assert_eq!(side.tab(), SideTab::Tags);
        assert_eq!(func_btn.label().as_deref(), Some("id"));

        // Manual Types is remembered across sum -> id.
        type_toggle.emit_clicked(); // Tags -> Grouped
        assert_eq!(side.tab(), SideTab::Grouped);
        type_toggle.emit_clicked(); // Grouped -> Types
        assert_eq!(side.tab(), SideTab::Types);
        func_btn.emit_clicked();
        func_btn.emit_clicked();
        assert_eq!(func_btn.label().as_deref(), Some("Σ"));
        for _ in 0..6 {
            func_btn.emit_clicked();
        }
        assert_eq!(func_btn.label().as_deref(), Some("id"));
        assert_eq!(side.tab(), SideTab::Types);
    });
}

#[test]
fn func_mode_oneshot_and_query_block_wrap_work() {
    crate::on_gtk_thread(|| {
        let db = Db::shared_samples();
        let (tx, rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let shell = UiShell {
            tx,
            panel: Panel::new(&overlay),
        };
        let seen = Rc::new(RefCell::new(Vec::new()));
        glib::MainContext::default().spawn_local(collect(rx, seen.clone()));

        let side = Side::new(&shell, db.clone(), db.clone());
        let _bar = Bar::new(&shell, db.clone());
        overlay.set_child(Some(&side.inspector));
        let _win = crate::test_window(420, 620, &overlay);
        side.show_tags_tab();
        side.show_inspector(0, Vec::new(), 1);
        pump_once();

        let func_btn = named(&side.inspector, "side-func-mode")
            .downcast::<gtk::Button>()
            .unwrap();
        assert_eq!(func_btn.label().as_deref(), Some("id"));

        // Select Sum (index 2: Id -> count -> Σ)
        func_btn.emit_clicked();
        func_btn.emit_clicked();
        assert_eq!(func_btn.label().as_deref(), Some("Σ"));
        assert_eq!(side.tab(), SideTab::Types);

        let size = TagType::from("size");
        drain(&seen);
        side.simulate_type_click_mods(&size, ClickMods::default());
        let msgs = drain(&seen);
        assert!(msgs.iter().any(|m| matches!(
            m,
            Msg::ApplyFuncQuery {
                mode: ClickMode::Replace,
                operands
            } if operands == &["sum(size:)".to_string()]
        )));
        // Oneshot resets back to Id and restores manual Tags tab.
        assert_eq!(func_btn.label().as_deref(), Some("id"));
        assert_eq!(side.tab(), SideTab::Tags);

        assert!(can_accept_drop(
            &Payload::Func(QueryFunc::Avg),
            &Zone::QueryBlock(0),
            false
        ));
        assert!(!can_accept_drop(
            &Payload::Func(QueryFunc::Avg),
            &Zone::Query,
            false
        ));
        assert_eq!(
            apply_func_to_block(&blocks("(A:B | A:C)"), 0, QueryFunc::Avg)
                .as_deref(),
            Some("avg(A:B | A:C)")
        );
        assert_eq!(
            apply_func_to_block(&blocks("sum(A:B)"), 0, QueryFunc::Avg)
                .as_deref(),
            Some("avg(sum(A:B))")
        );
    });
}

#[test]
fn click_deselect_works_for_and_diff_and_nest() {
    crate::on_gtk_thread(|| {
        let db = Db::shared_samples();
        let (tx, rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let shell = UiShell {
            tx,
            panel: Panel::new(&overlay),
        };
        let seen = Rc::new(RefCell::new(Vec::new()));
        glib::MainContext::default().spawn_local(collect(rx, seen.clone()));

        let side = Side::new(&shell, db.clone(), db.clone());
        overlay.set_child(Some(&side.inspector));
        let _win = crate::test_window(420, 620, &overlay);
        side.apply_click_mode_prefs(ClickModePrefs {
            cycle: vec![
                ClickMode::Replace,
                ClickMode::And,
                ClickMode::Diff,
                ClickMode::Nest,
            ],
            ctrl: ClickMode::Or,
            alt: ClickMode::And,
        });
        side.show_inspector(0, Vec::new(), 1);
        pump_once();

        let todo = parse_tag("status:todo").unwrap();
        let done = parse_tag("status:done").unwrap();
        let proj = TagType::from("project");
        let ext = TagType::from("extension");
        let status_ty = TagType::from("status");

        // Nest role visual and click deselect
        let nest_query = "project: &: extension: &: sum(size:)";
        let nest_states = analyze_query_chips(nest_query);
        assert_eq!(nest_states.type_role(&proj), Some(ChipQueryRole::Nest));
        assert_eq!(nest_states.type_role(&ext), Some(ChipQueryRole::Nest));
        side.show_types_tab();
        side.show_inspector(0, Vec::new(), 1);
        side.sync_query_chips(&nest_states);
        let proj_chip = find_chip_by_label(&side.inspector, "project:");
        assert!(proj_chip.has_css_class("tag-chip-query-nest"));

        let mode_btn = named(&side.inspector, "side-click-mode")
            .downcast::<gtk::Button>()
            .unwrap();
        // Replace -> And -> Diff -> Nest
        mode_btn.emit_clicked();
        mode_btn.emit_clicked();
        mode_btn.emit_clicked();
        assert_eq!(mode_btn.label().as_deref(), Some("&:"));

        drain(&seen);
        side.simulate_type_click_mods(&ext, ClickMods::default());
        let msgs = drain(&seen);
        assert!(msgs.iter().any(|m| matches!(
            m,
            Msg::RemoveChipQuery {
                role: ChipQueryRole::Nest,
                func: None,
                chip: SingleChip::Type(t),
            } if *t == ext
        )));
        assert_eq!(
            remove_nest_type(nest_query, &ext),
            "project: &: sum(size:)"
        );
        assert_eq!(
            remove_nest_type("project: &: status:todo", &proj),
            "status:todo"
        );

        // And mode click deselect (And role and sole Or role)
        side.show_tags_tab();
        assert_replace_mode_icon(&mode_btn);
        mode_btn.emit_clicked(); // Replace -> And
        assert_eq!(mode_btn.label().as_deref(), Some("&"));
        side.sync_query_chips(&analyze_query_chips(
            "status:todo & status:done",
        ));
        drain(&seen);
        side.simulate_tag_click_mods(&todo, ClickMods::default());
        let msgs = drain(&seen);
        assert!(msgs.iter().any(|m| matches!(
            m,
            Msg::RemoveChipQuery {
                role: ChipQueryRole::And,
                func: None,
                chip: SingleChip::Tag(t),
            } if *t == todo
        )));
        assert_eq!(
            remove_and_tag("status:todo & status:done", &todo),
            "status:done"
        );

        side.sync_query_chips(&analyze_query_chips("status:todo"));
        drain(&seen);
        side.simulate_tag_click_mods(&todo, ClickMods::default());
        let msgs = drain(&seen);
        assert!(msgs.iter().any(|m| matches!(
            m,
            Msg::ApplyChipQuery {
                mode: QueryApplyMode::Replace,
                target: ChipTarget::Tags(t),
            } if t.is_empty()
        )));
        assert_eq!(remove_or_tag("status:todo", &todo), STAR_QUERY);

        // Diff mode click deselect (Tag and Type)
        mode_btn.emit_clicked(); // And -> Diff
        assert_eq!(mode_btn.label().as_deref(), Some("-"));
        side.sync_query_chips(&analyze_query_chips(
            "status:todo - status:done",
        ));
        drain(&seen);
        side.simulate_tag_click_mods(&done, ClickMods::default());
        let msgs = drain(&seen);
        assert!(msgs.iter().any(|m| matches!(
            m,
            Msg::RemoveChipQuery {
                role: ChipQueryRole::Not,
                func: None,
                chip: SingleChip::Tag(t),
            } if *t == done
        )));
        assert_eq!(
            remove_diff_tag("status:todo - status:done", &done),
            "status:todo"
        );

        side.sync_query_chips(&analyze_query_chips("project: -: status:"));
        side.show_types_tab();
        drain(&seen);
        side.simulate_type_click_mods(&status_ty, ClickMods::default());
        let msgs = drain(&seen);
        assert!(msgs.iter().any(|m| matches!(
            m,
            Msg::RemoveChipQuery {
                role: ChipQueryRole::Not,
                func: None,
                chip: SingleChip::Type(t),
            } if *t == status_ty
        )));
        assert_eq!(
            remove_diff_type("project: -: status:", &status_ty),
            "project:"
        );
    });
}

#[test]
fn func_chips_sync_query_highlights_and_click_deselect() {
    crate::on_gtk_thread(|| {
        let db = Db::shared_samples();
        let (tx, rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let shell = UiShell {
            tx,
            panel: Panel::new(&overlay),
        };
        let seen = Rc::new(RefCell::new(Vec::new()));
        glib::MainContext::default().spawn_local(collect(rx, seen.clone()));

        let side = Side::new(&shell, db.clone(), db.clone());
        overlay.set_child(Some(&side.inspector));
        let _win = crate::test_window(420, 620, &overlay);
        side.show_inspector(0, Vec::new(), 1);
        pump_once();

        let func_btn = named(&side.inspector, "side-func-mode")
            .downcast::<gtk::Button>()
            .unwrap();
        let todo = parse_tag("status:todo").unwrap();
        let done = parse_tag("status:done").unwrap();
        let size = TagType::from("size");

        let mixed_q = "status:todo | count(status:done)";
        side.sync_query_chips(&analyze_query_chips(mixed_q));
        let todo_chip = find_chip_by_label(&side.inspector, "status:todo");
        let done_chip = find_chip_by_label(&side.inspector, "status:done");
        assert!(todo_chip.has_css_class("tag-chip-selected"));
        assert!(!done_chip.has_css_class("tag-chip-selected"));

        func_btn.emit_clicked(); // Id -> n (Count)
        assert_eq!(func_btn.label().as_deref(), Some("n"));
        let n_todo = find_chip_by_label(&side.inspector, "n(status:todo)");
        let n_done = find_chip_by_label(&side.inspector, "n(status:done)");
        assert!(!n_todo.has_css_class("tag-chip-selected"));
        assert!(n_done.has_css_class("tag-chip-selected"));

        drain(&seen);
        side.simulate_tag_click_mods(&done, ClickMods::default());
        let msgs = drain(&seen);
        assert!(msgs.iter().any(|m| matches!(
            m,
            Msg::RemoveChipQuery {
                role: ChipQueryRole::Or,
                func: Some(QueryFunc::Count),
                chip: SingleChip::Tag(tag),
            } if *tag == done
        )));
        assert_eq!(func_btn.label().as_deref(), Some("id"));
        assert_eq!(
            remove_func_tag(
                "status:todo | count(status:todo)",
                ChipQueryRole::Or,
                QueryFunc::Count,
                &todo,
            ),
            "status:todo"
        );

        // Id click on same-name bare tag removes bare tag, not count(...)
        let both_q = "status:todo | count(status:todo)";
        side.sync_query_chips(&analyze_query_chips(both_q));
        drain(&seen);
        side.simulate_tag_click_mods(&todo, ClickMods::default());
        let msgs = drain(&seen);
        assert!(msgs.iter().any(|m| matches!(
            m,
            Msg::RemoveChipQuery {
                role: ChipQueryRole::Or,
                func: None,
                chip: SingleChip::Tag(t),
            } if *t == todo
        )));
        assert_eq!(remove_or_tag(both_q, &todo), "count(status:todo)");

        // Func on Types: project: &: sum(size:) with Sum selected
        side.apply_finder_filter("size");
        side.show_types_tab();
        side.show_inspector(0, Vec::new(), 1);
        let sum_q = "project: &: sum(size:)";
        side.sync_query_chips(&analyze_query_chips(sum_q));
        func_btn.emit_clicked(); // -> Count
        func_btn.emit_clicked(); // -> Sum
        assert_eq!(func_btn.label().as_deref(), Some("Σ"));
        let sum_size = find_chip_by_label(&side.inspector, "Σ(size:)");
        assert!(sum_size.has_css_class("tag-chip-selected"));

        drain(&seen);
        side.simulate_type_click_mods(&size, ClickMods::default());
        let msgs = drain(&seen);
        assert!(msgs.iter().any(|m| matches!(
            m,
            Msg::RemoveChipQuery {
                role: ChipQueryRole::Or,
                func: Some(QueryFunc::Sum),
                chip: SingleChip::Type(tag_type),
            } if *tag_type == size
        )));
        assert_eq!(
            remove_func_type(sum_q, ChipQueryRole::Or, QueryFunc::Sum, &size,),
            "project:"
        );

        // Replace mode still deselects highlighted & chips (func & id)
        side.apply_finder_filter("");
        side.show_tags_tab();
        side.show_inspector(0, Vec::new(), 1);
        let mode_btn = named(&side.inspector, "side-click-mode")
            .downcast::<gtk::Button>()
            .unwrap();
        assert_replace_mode_icon(&mode_btn);
        let holiday = parse_tag("album:holiday").unwrap();
        let and_func_q = "project:selector & count(album:holiday)";
        side.sync_query_chips(&analyze_query_chips(and_func_q));
        func_btn.emit_clicked(); // -> Count
        drain(&seen);
        side.simulate_tag_click_mods(&holiday, ClickMods::default());
        let msgs = drain(&seen);
        assert!(msgs.iter().any(|m| matches!(
            m,
            Msg::RemoveChipQuery {
                role: ChipQueryRole::And,
                func: Some(QueryFunc::Count),
                chip: SingleChip::Tag(tag),
            } if *tag == holiday
        )));
        assert_eq!(
            remove_func_tag(
                and_func_q,
                ChipQueryRole::And,
                QueryFunc::Count,
                &holiday,
            ),
            "project:selector"
        );

        side.sync_query_chips(&analyze_query_chips(
            "project:selector & status:todo",
        ));
        drain(&seen);
        side.simulate_tag_click_mods(&todo, ClickMods::default());
        let msgs = drain(&seen);
        assert!(msgs.iter().any(|m| matches!(
            m,
            Msg::RemoveChipQuery {
                role: ChipQueryRole::And,
                func: None,
                chip: SingleChip::Tag(t),
            } if *t == todo
        )));
    });
}

#[test]
fn query_bar_func_block_uses_symbol_and_menus_show_full_names() {
    crate::on_gtk_thread(|| {
        let db = Db::shared_samples();
        let (tx, rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let panel = Panel::new(&overlay);
        let shell = UiShell {
            tx,
            panel: panel.clone(),
        };
        let seen = Rc::new(RefCell::new(Vec::new()));
        glib::MainContext::default().spawn_local(collect(rx, seen.clone()));

        let bar = Bar::new(&shell, db.clone());
        overlay.set_child(Some(&bar.header));
        let _win = crate::test_window(640, 120, &overlay);

        let mut qbar = QueryBar::new(STAR_QUERY);
        assert!(qbar.submit("sum(size:)").unwrap());
        bar.show(&qbar);
        pump_once();

        let mut stack = vec![bar.header.clone().upcast::<gtk::Widget>()];
        let mut func_root = None;
        while let Some(w) = stack.pop() {
            if w.has_css_class("func-chip") {
                func_root = Some(w);
                break;
            }
            let mut child = w.first_child();
            while let Some(c) = child {
                child = c.next_sibling();
                stack.push(c);
            }
        }
        let func_root = func_root.expect("func-chip must exist in bar");
        assert!(func_root.tooltip_text().is_some_and(|t| t.contains("sum(")));
        let func_btn = func_root
            .first_child()
            .and_downcast::<gtk::Button>()
            .expect("func-chip part button");
        let func_lbl = func_btn
            .child()
            .and_downcast::<gtk::Label>()
            .expect("func-chip part label");
        assert_eq!(func_lbl.label(), "Σ(");

        func_btn.emit_clicked();
        assert!(panel.is_open());

        let mut buttons = Vec::new();
        let mut widget_buttons = Vec::new();
        let mut pstack = vec![overlay.clone().upcast::<gtk::Widget>()];
        while let Some(w) = pstack.pop() {
            if let Ok(btn) = w.clone().downcast::<gtk::Button>() {
                if let Some(lbl) = btn.label() {
                    buttons.push((lbl.to_string(), btn.clone()));
                } else {
                    widget_buttons.push(btn);
                }
            }
            let mut child = w.first_child();
            while let Some(c) = child {
                child = c.next_sibling();
                pstack.push(c);
            }
        }
        for expected in [
            "n (count)",
            "Σ (sum)",
            "μ (avg)",
            "q (Eval)",
            "() (括弧)",
            "✖ 削除",
        ] {
            assert!(
                buttons.iter().any(|(l, _)| l == expected),
                "missing {expected} in {buttons:?}"
            );
        }
        for (icon_name, rotated, text) in [
            ("func-max-icon", true, "(max)"),
            ("func-min-icon", false, "(min)"),
        ] {
            let found = widget_buttons.iter().any(|b| {
                let parts = crate::widget_descendants(b.upcast_ref());
                let has_icon = parts.iter().any(|w| {
                    w.is::<gtk::Image>()
                        && w.widget_name() == icon_name
                        && w.has_css_class("icon-rotate-max") == rotated
                });
                let has_lbl = parts.iter().any(|w| {
                    w.downcast_ref::<gtk::Label>()
                        .is_some_and(|l| l.label() == text)
                });
                has_icon && has_lbl
            });
            assert!(found, "missing {icon_name} {text}");
        }
        let sum_btn = buttons
            .iter()
            .find(|(l, _)| l == "Σ (sum)")
            .map(|(_, b)| b)
            .unwrap();
        assert!(sum_btn.has_css_class("tag-chip-selected"));

        let avg_btn = buttons
            .iter()
            .find(|(l, _)| l == "μ (avg)")
            .map(|(_, b)| b)
            .unwrap();
        drain(&seen);
        avg_btn.emit_clicked();
        let msgs = drain(&seen);
        assert!(msgs.iter().any(|m| matches!(
            m,
            Msg::ReplaceBlock(0, tok) if tok == "avg("
        )));
    });
}
