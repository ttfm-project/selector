use std::cell::RefCell;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;
use ttfm::types::ItemId;
use ttfm::{TagType, TypedTag};

use super::finder::{should_clear_finder_focus, GhostEntry};
use super::rubberband::{is_interactive_target, widget_rect};
use super::{tag_chip_classes, ClickMode, ClickMods, Side, SideTab};
use crate::app::{
    ChipTarget, Msg, QueryApplyMode, SingleChip, StageShelf, Staged,
};
use crate::model::db::{Db, TagFilter, TypeEntry, TypeMatch};
use crate::model::query::{
    analyze_query_chips, ChipQueryRole, QueryFunc, STAR_QUERY,
};
use crate::model::side_mode::{
    attached_max_chips_height, attached_toggle_label,
    attached_types_for_filter, can_attach_wanted, chip_range,
    click_mode_visual, cut_type_label, effective_click_mode,
    filter_heading_text, finder_pin_visual, next_click_mode,
    resolve_drag_origin, selected_tags_heading, selected_types_heading,
    sort_attached_tags_for_filter, type_chip_text,
};
use crate::model::tags::parse_tag;
use crate::model::ui_prefs::ClickModePrefs;
use crate::ui::dnd::Origin;
use crate::ui::overlay::Panel;
use crate::ui::Ctx;

use super::modes::modifier_state_after_key;

fn test_ctx_with_rx() -> (Ctx, relm4::Receiver<Msg>) {
    let db = Db::shared_samples();
    let (tx, rx) = relm4::channel::<Msg>();
    let overlay = gtk::Overlay::new();
    let ctx = Ctx {
        tx,
        db,
        panel: Panel::new(&overlay),
    };
    (ctx, rx)
}

fn test_ctx() -> Ctx {
    test_ctx_with_rx().0
}

fn run_show_inspector_keeps_tab_and_toggles_frames() {
    let ctx = test_ctx();
    let side = Side::new(&ctx);
    assert_eq!(side.tab(), SideTab::Tags);
    assert!(!side.selected_tag_box.is_visible());

    let tags = vec![(parse_tag("project:selector").unwrap(), 1)];
    side.show_inspector(1, tags.clone(), 1);
    assert_eq!(side.tab(), SideTab::Tags);
    assert!(side.selected_tag_box.is_visible());

    side.show_types_tab();
    side.show_inspector(1, tags, 1);
    assert_eq!(side.tab(), SideTab::Types);
    assert!(side.selected_tag_box.is_visible());

    side.show_inspector(0, Vec::new(), 1);
    assert_eq!(side.tab(), SideTab::Types);
    assert!(!side.selected_tag_box.is_visible());
}

#[test]
fn show_inspector_keeps_active_tab_and_toggles_selected_frames() {
    crate::on_gtk_thread(run_show_inspector_keeps_tab_and_toggles_frames);
}

async fn collect_msgs(rx: relm4::Receiver<Msg>, seen: Rc<RefCell<Vec<Msg>>>) {
    while let Some(msg) = rx.recv().await {
        seen.borrow_mut().push(msg);
    }
}

fn drain_msgs(seen: &RefCell<Vec<Msg>>) -> Vec<Msg> {
    let main = glib::MainContext::default();
    while main.iteration(false) {}
    seen.take()
}

fn run_set_focused_switches_click_mode() {
    let (ctx, rx) = test_ctx_with_rx();
    let seen = Rc::new(RefCell::new(Vec::new()));
    glib::MainContext::default().spawn_local(collect_msgs(rx, seen.clone()));
    let side = Side::new(&ctx);
    side.show_inspector(0, Vec::new(), 1);
    let tag_a = parse_tag("project:selector").unwrap();
    let tag_b = parse_tag("status:todo").unwrap();
    drain_msgs(&seen);

    side.set_focused(true);
    side.simulate_tag_click(&tag_a, false);
    assert!(side.has_tag_selection());
    assert_eq!(side.tag_ctrl.selection.borrow().items(), &[tag_a.clone()]);
    side.simulate_tag_click(&tag_b, false);
    assert_eq!(side.tag_ctrl.selection.borrow().items(), &[tag_b.clone()]);
    let msgs = drain_msgs(&seen);
    assert!(msgs
        .iter()
        .any(|m| matches!(m, Msg::TagSelectionChanged(_))));
    assert!(!msgs.iter().any(|m| matches!(
        m,
        Msg::ApplyChipQuery {
            mode: QueryApplyMode::Replace,
            target: ChipTarget::Tags(_),
        }
    )));

    side.set_focused(false);
    side.simulate_tag_click(&tag_a, false);
    assert!(side.has_tag_selection());
    let msgs = drain_msgs(&seen);
    let wanted = vec![tag_a.clone()];
    assert!(msgs.iter().any(|m| matches!(
        m,
        Msg::ApplyChipQuery {
            mode: QueryApplyMode::Replace,
            target: ChipTarget::Tags(t),
        } if t == &wanted
    )));

    side.simulate_tag_click(&tag_a, false);
    assert!(!side.has_tag_selection());
    let msgs = drain_msgs(&seen);
    assert!(msgs.iter().any(|m| matches!(
        m,
        Msg::ApplyChipQuery {
            mode: QueryApplyMode::Replace,
            target: ChipTarget::Tags(t),
        } if t.is_empty()
    )));
}

#[test]
fn set_focused_switches_tag_click_between_single_select_and_query() {
    crate::on_gtk_thread(run_set_focused_switches_click_mode);
}

fn run_sync_query_chips_and_restore() {
    let ctx = test_ctx();
    let side = Side::new(&ctx);
    side.show_inspector(0, Vec::new(), 1);
    let tag_a = parse_tag("project:selector").unwrap();
    let tag_b = parse_tag("status:todo").unwrap();

    side.sync_query_chips(&analyze_query_chips(
        "project:selector - status:todo",
    ));
    assert_eq!(side.tag_ctrl.selection.borrow().items(), &[tag_a.clone()]);
    let chip_class = |target: &ttfm::TypedTag, class: &str| {
        side.tag_ctrl
            .chips
            .borrow()
            .iter()
            .find(|entry| entry.tag == *target)
            .expect("tag chip must exist")
            .compact
            .root
            .has_css_class(class)
    };
    assert!(chip_class(&tag_a, "tag-chip-selected"));
    assert!(chip_class(&tag_b, "tag-chip-query-not"));

    side.sync_query_chips(&analyze_query_chips(
        "project:selector & status:todo",
    ));
    assert!(!side.has_tag_selection());
    assert!(chip_class(&tag_a, "tag-chip-query-and"));
    assert!(chip_class(&tag_b, "tag-chip-query-and"));

    side.sync_query_chips(&analyze_query_chips(
        "project:selector - status:todo",
    ));
    side.set_focused(true);
    assert!(!side.has_tag_selection());
    assert!(!chip_class(&tag_a, "tag-chip-selected"));
    assert!(!chip_class(&tag_b, "tag-chip-query-not"));
    side.simulate_tag_click(&tag_b, false);
    assert_eq!(side.tag_ctrl.selection.borrow().items(), &[tag_b.clone()]);

    side.set_focused(false);
    assert_eq!(side.tag_ctrl.selection.borrow().items(), &[tag_a.clone()]);
    assert!(chip_class(&tag_a, "tag-chip-selected"));
    assert!(chip_class(&tag_b, "tag-chip-query-not"));

    side.sync_query_chips(&analyze_query_chips(STAR_QUERY));
    assert!(!side.has_tag_selection());
}

#[test]
fn sync_query_chips_applies_or_and_not_classes_and_restores_after_focus() {
    crate::on_gtk_thread(run_sync_query_chips_and_restore);
}

fn run_stage_and_tag_selection_unit() {
    let ctx = test_ctx();
    let side = Side::new(&ctx);
    let mut shelf = StageShelf::default();
    shelf
        .push_explicit(Staged::Items(vec![
            (ItemId::Stored(1), "one.rs".into()),
            (ItemId::Stored(2), "two.rs".into()),
        ]))
        .unwrap();
    shelf.sync_selected_tags(vec![parse_tag("status:todo").unwrap()]);
    side.show_stage(&shelf, false);

    let first = side
        .stage_pane
        .chips_box()
        .first_child()
        .and_downcast::<gtk::Button>()
        .unwrap();
    let second = first.next_sibling().and_downcast::<gtk::Button>().unwrap();
    assert!(first.has_css_class("stack-chip"));
    assert!(first.has_css_class("stage-pinned"));
    assert!(!first.has_css_class("stage-temp"));
    assert!(second.has_css_class("stage-temp"));
    assert!(!second.has_css_class("stage-pinned"));
    assert!(second.has_css_class("stage-temp-rank-10"));
    assert!(!side.has_tag_selection());

    side.show_inspector(0, Vec::new(), 1);
    let tag = parse_tag("project:selector").unwrap();
    side.simulate_rubberband_select(&[tag]);
    assert!(side.has_tag_selection());
    side.tag_ctrl.clear_selection();
    assert!(!side.has_tag_selection());

    assert!(!side.is_stage_expanded());
    side.stage_pane.toggle_expanded();
    assert!(side.is_stage_expanded());
    side.stage_pane.set_search_text("status");
    side.stage_pane.toggle_expanded();
    assert!(!side.is_stage_expanded());
}

#[test]
fn show_stage_and_clear_tag_selection_unit() {
    crate::on_gtk_thread(run_stage_and_tag_selection_unit);
}

#[test]
fn attached_types_for_filter_deduplicates_and_orders_by_match_tier() {
    let tags = vec![
        (parse_tag("status:todo").unwrap(), 1),
        (parse_tag("project:a").unwrap(), 1),
        (parse_tag("filename:a").unwrap(), 1),
        (parse_tag("name:todo").unwrap(), 1),
        (parse_tag("todo_list:alpha").unwrap(), 1),
        (parse_tag("project:b").unwrap(), 1),
        (parse_tag("null:ignored").unwrap(), 1),
    ];
    assert_eq!(
        attached_types_for_filter(&tags, &TagFilter::default()),
        vec![
            TypeEntry {
                tag_type: TagType::from("status"),
                match_kind: TypeMatch::Direct,
            },
            TypeEntry {
                tag_type: TagType::from("project"),
                match_kind: TypeMatch::Direct,
            },
            TypeEntry {
                tag_type: TagType::from("filename"),
                match_kind: TypeMatch::Direct,
            },
            TypeEntry {
                tag_type: TagType::from("name"),
                match_kind: TypeMatch::Direct,
            },
            TypeEntry {
                tag_type: TagType::from("todo_list"),
                match_kind: TypeMatch::Direct,
            },
        ]
    );
    assert_eq!(
        attached_types_for_filter(&tags, &TagFilter::parse("todo")),
        vec![
            TypeEntry {
                tag_type: TagType::from("todo_list"),
                match_kind: TypeMatch::Direct,
            },
            TypeEntry {
                tag_type: TagType::from("status"),
                match_kind: TypeMatch::Indirect,
            },
            TypeEntry {
                tag_type: TagType::from("name"),
                match_kind: TypeMatch::Indirect,
            },
        ]
    );
    assert_eq!(
        attached_types_for_filter(&tags, &TagFilter::parse("name")),
        vec![
            TypeEntry {
                tag_type: TagType::from("name"),
                match_kind: TypeMatch::Exact,
            },
            TypeEntry {
                tag_type: TagType::from("filename"),
                match_kind: TypeMatch::Direct,
            },
        ]
    );
    assert!(attached_types_for_filter(&[], &TagFilter::default()).is_empty());
}

#[test]
fn type_chip_text_uses_trailing_colon() {
    assert_eq!(type_chip_text(&TagType::from("album")), "album:");
    assert_eq!(type_chip_text(&TagType::from("size")), "size:");
    assert_eq!(type_chip_text(&TagType::from("item_id")), "item_id:");
}

#[test]
fn sort_attached_tags_for_filter_places_exact_first_and_keeps_order() {
    let extra = parse_tag("status:todo_extra").unwrap();
    let proj = parse_tag("project:alpha").unwrap();
    let exact = parse_tag("status:todo").unwrap();
    let mut items =
        vec![(extra.clone(), 1), (proj.clone(), 2), (exact.clone(), 1)];
    sort_attached_tags_for_filter(
        &mut items,
        &TagFilter::new("status", "todo"),
    );
    assert_eq!(items, vec![(exact, 1), (extra, 1), (proj, 2)]);
}

#[test]
fn can_attach_wanted_checks_targets_definability_and_full_coverage() {
    let todo = parse_tag("status:todo").unwrap();
    let attached = vec![(todo.clone(), 1)];
    assert!(!can_attach_wanted("status:todo", &attached, 0));
    assert!(!can_attach_wanted("status:todo", &attached, 1));
    assert!(can_attach_wanted("status:todo", &attached, 2));
    assert!(can_attach_wanted("project:brandnew", &attached, 1));
    assert!(!can_attach_wanted("size:10", &attached, 1));
    assert!(!can_attach_wanted("invalid", &attached, 1));
}

#[test]
fn resolve_drag_origin_uses_inspector_only_when_all_selected_attached() {
    let a = parse_tag("status:todo").unwrap();
    let b = parse_tag("project:selector").unwrap();
    let attached = vec![a.clone()];
    assert_eq!(
        resolve_drag_origin(
            std::slice::from_ref(&a),
            &attached,
            Origin::Library
        ),
        Origin::Library
    );
    assert_eq!(
        resolve_drag_origin(
            std::slice::from_ref(&a),
            &attached,
            Origin::Inspector
        ),
        Origin::Inspector
    );
    assert_eq!(
        resolve_drag_origin(
            &[a.clone(), b.clone()],
            &attached,
            Origin::Inspector
        ),
        Origin::Library
    );
    let both = vec![a.clone(), b.clone()];
    assert_eq!(
        resolve_drag_origin(&[a, b], &both, Origin::Library),
        Origin::Inspector
    );
}

#[test]
fn is_interactive_target_allows_expander_body_gaps() {
    crate::on_gtk_thread(|| {
        let stop = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let expander = gtk::Expander::new(Some("システム"));
        let sys_box = gtk::Box::new(gtk::Orientation::Vertical, 6);
        let flow = gtk::FlowBox::new();
        let chip = gtk::Label::new(Some("size:10"));
        chip.add_css_class("tag-chip");
        let more = gtk::Button::with_label("もっと見る");
        flow.insert(&chip, -1);
        sys_box.append(&flow);
        sys_box.append(&more);
        expander.set_child(Some(&sys_box));
        expander.set_expanded(true);
        stop.append(&expander);

        assert!(is_interactive_target(
            Some(expander.clone().upcast()),
            &stop
        ));
        let title = expander.label_widget().unwrap();
        assert!(is_interactive_target(Some(title), &stop));
        assert!(!is_interactive_target(Some(sys_box.upcast()), &stop));
        assert!(!is_interactive_target(Some(flow.upcast()), &stop));
        assert!(is_interactive_target(Some(chip.upcast()), &stop));
        assert!(is_interactive_target(Some(more.upcast()), &stop));
    });
}

#[test]
fn widget_rect_returns_none_for_unmapped_widget() {
    crate::on_gtk_thread(|| {
        let overlay = gtk::Overlay::new();
        let label = gtk::Label::new(Some("hidden"));
        assert!(widget_rect(&label.upcast(), &overlay).is_none());
    });
}

#[test]
fn selected_section_headings_include_target_and_item_counts() {
    assert_eq!(
        selected_tags_heading(1, 5, 5, false),
        "対象: 1 件・5 タグ (灰色は編集不可)"
    );
    assert_eq!(
        selected_tags_heading(3, 0, 0, false),
        "対象: 3 件・0 タグ (灰色は編集不可)"
    );
    assert_eq!(
        selected_tags_heading(1, 2, 7, true),
        "対象: 1 件・2/7 タグ (絞込中)"
    );
    assert_eq!(selected_types_heading(2, 4, 4, false), "対象: 2 件・4 Type");
    assert_eq!(
        selected_types_heading(2, 1, 5, true),
        "対象: 2 件・1/5 Type (絞込中)"
    );
}

#[test]
fn filter_heading_text_formats_tag_and_type_filters() {
    assert_eq!(filter_heading_text("", &TagFilter::default()), None);
    assert_eq!(
        filter_heading_text("todo", &TagFilter::parse("todo")),
        Some("絞り込み中: todo".to_string())
    );
    assert_eq!(
        filter_heading_text("status:todo", &TagFilter::parse("status:todo")),
        Some("絞り込み中: status:todo".to_string())
    );
    assert_eq!(
        filter_heading_text(":todo", &TagFilter::parse(":todo")),
        Some("絞り込み中: :todo".to_string())
    );
}

#[test]
fn side_expanders_default_expanded_and_reset_on_focus_exit() {
    crate::on_gtk_thread(|| {
        let ctx = test_ctx();
        let side = Side::new(&ctx);
        assert!(side.selected_tag_section.is_expanded());
        assert!(side.system_section.is_expanded());
        assert_eq!(
            side.selected_tag_section.widget_name(),
            "selected-tags-expander"
        );
        assert_eq!(side.system_section.widget_name(), "system-tags-expander");

        side.set_focused(true);
        side.selected_tag_section.set_expanded(false);
        assert!(!side.selected_tag_section.is_expanded());

        side.set_focused(false);
        assert!(side.selected_tag_section.is_expanded());
    });
}

#[test]
fn cut_type_entry_formats_single_and_stack_labels() {
    assert_eq!(cut_type_label(&[]), "");
    assert_eq!(cut_type_label(&[TagType::from("status")]), "status:");
    assert_eq!(
        cut_type_label(&[TagType::from("status"), TagType::from("project")]),
        "status: (+1)"
    );
}

#[test]
fn side_cut_types_add_deduplicates_keeps_finder_and_removes_on_consume() {
    crate::on_gtk_thread(|| {
        let ctx = test_ctx();
        let side = Side::new(&ctx);
        assert!(!side.cut_type_box.is_visible());
        side.finder.input.set_value("existing", false);

        let id1 = side.add_cut_types(vec![TagType::from("status")]).unwrap();
        assert_eq!(side.tab(), SideTab::Tags);
        assert!(side.cut_type_box.is_visible());
        assert_eq!(side.finder.input.entry.text(), "existing");
        assert_eq!(side.cut_types.borrow().len(), 1);

        let id2 = side
            .add_cut_types(vec![
                TagType::from("status"),
                TagType::from("project"),
            ])
            .unwrap();
        assert_eq!(side.cut_types.borrow().len(), 2);

        assert!(side.remove_cut_type(id1));
        assert!(side.cut_type_box.is_visible());
        assert_eq!(side.cut_types.borrow().len(), 1);

        assert!(side.remove_cut_type(id2));
        assert!(!side.cut_type_box.is_visible());
        assert!(!side.remove_cut_type(id2));
    });
}

#[test]
fn ghost_entry_stashes_restores_replaces_and_clears_on_backspace() {
    crate::on_gtk_thread(|| {
        let (ctx, _rx) = test_ctx_with_rx();
        let pending = Rc::new(RefCell::new(None));
        let entry = GhostEntry::new(&ctx.tx, &pending, "Type");

        entry.set_value("status", true);
        assert_eq!(entry.effective_text(), "status");
        assert_eq!(entry.entry.placeholder_text().as_deref(), Some("*"));

        entry.on_focus_in();
        assert_eq!(entry.entry.text(), "");
        assert_eq!(entry.entry.placeholder_text().as_deref(), Some("status"));
        assert_eq!(entry.effective_text(), "status");

        entry.on_focus_out();
        assert_eq!(entry.entry.text(), "status");
        assert_eq!(entry.entry.placeholder_text().as_deref(), Some("*"));

        entry.on_focus_in();
        entry.entry.set_text("proj");
        assert_eq!(entry.effective_text(), "proj");
        assert_eq!(entry.entry.placeholder_text().as_deref(), Some("*"));
        entry.on_focus_out();
        assert_eq!(entry.entry.text(), "proj");

        entry.on_focus_in();
        assert!(entry.clear_ghost_if_empty());
        assert_eq!(entry.effective_text(), "");
        assert_eq!(entry.entry.placeholder_text().as_deref(), Some("*"));
        assert!(!entry.clear_ghost_if_empty());
    });
}

#[test]
fn finder_pin_visual_switches_icon_and_tooltip() {
    assert_eq!(
        finder_pin_visual(false),
        ("view-pin-symbolic", "絞り込みを固定")
    );
    assert_eq!(
        finder_pin_visual(true),
        ("edit-clear-symbolic", "固定を解除してクリア")
    );
}

#[test]
fn finder_pin_off_clears_and_unpinned_auto_clears() {
    crate::on_gtk_thread(|| {
        let ctx = test_ctx();
        let side = Side::new(&ctx);

        assert_eq!(
            side.finder.pin.icon_name().as_deref(),
            Some("view-pin-symbolic")
        );
        side.apply_finder_filter("status:todo");
        assert!(side.has_finder_filter());
        assert!(!side.is_finder_pinned());
        assert!(side.clear_finder_if_unpinned());
        assert!(!side.has_finder_filter());
        assert!(!side.clear_finder_if_unpinned());

        side.apply_finder_filter("status:todo");
        side.set_finder_pinned(true);
        assert!(side.is_finder_pinned());
        assert_eq!(
            side.finder.pin.icon_name().as_deref(),
            Some("edit-clear-symbolic")
        );
        assert!(!side.clear_finder_if_unpinned());
        assert!(side.has_finder_filter());

        side.set_finder_pinned(false);
        assert!(!side.is_finder_pinned());
        assert_eq!(
            side.finder.pin.icon_name().as_deref(),
            Some("view-pin-symbolic")
        );
        assert!(!side.has_finder_filter());
    });
}

#[test]
fn ghost_entry_reacts_to_event_controller_focus() {
    crate::on_gtk_thread(|| {
        let (ctx, _rx) = test_ctx_with_rx();
        let pending = Rc::new(RefCell::new(None));
        let ge = GhostEntry::new(&ctx.tx, &pending, "Type");
        ge.set_value("status", true);

        let ctrls = ge.entry.observe_controllers();
        let focus = (0..ctrls.n_items())
            .filter_map(|i| ctrls.item(i))
            .find_map(|c| c.downcast::<gtk::EventControllerFocus>().ok())
            .expect("GhostEntry must use EventControllerFocus");

        focus.emit_by_name::<()>("enter", &[]);
        assert_eq!(ge.entry.text(), "");
        assert_eq!(ge.entry.placeholder_text().as_deref(), Some("status"));
        assert_eq!(ge.effective_text(), "status");

        focus.emit_by_name::<()>("leave", &[]);
        assert_eq!(ge.entry.text(), "status");
        assert_eq!(ge.entry.placeholder_text().as_deref(), Some("*"));
    });
}

#[test]
fn ghost_entry_set_value_for_edit_keeps_text_until_reentry() {
    crate::on_gtk_thread(|| {
        let (ctx, _rx) = test_ctx_with_rx();
        let pending = Rc::new(RefCell::new(None));
        let ge = GhostEntry::new(&ctx.tx, &pending, "Type");
        ge.set_value_for_edit("status:");
        assert_eq!(ge.entry.text(), "status:");
        assert_eq!(ge.entry.placeholder_text().as_deref(), Some("*"));

        let ctrls = ge.entry.observe_controllers();
        let focus = (0..ctrls.n_items())
            .filter_map(|i| ctrls.item(i))
            .find_map(|c| c.downcast::<gtk::EventControllerFocus>().ok())
            .expect("GhostEntry must use EventControllerFocus");

        focus.emit_by_name::<()>("enter", &[]);
        assert_eq!(ge.entry.text(), "status:");
        assert_eq!(ge.entry.placeholder_text().as_deref(), Some("*"));

        focus.emit_by_name::<()>("leave", &[]);
        focus.emit_by_name::<()>("enter", &[]);
        assert_eq!(ge.entry.text(), "");
        assert_eq!(ge.entry.placeholder_text().as_deref(), Some("status:"));
    });
}

#[test]
fn should_clear_finder_focus_excludes_only_finder_entries() {
    crate::on_gtk_thread(|| {
        let ctx = test_ctx();
        let side = Side::new(&ctx);
        let input = &side.finder.input.entry;
        let text_child = input
            .first_child()
            .expect("gtk::Entry has internal Text child");

        assert!(!should_clear_finder_focus(Some(input.upcast_ref()), input));
        assert!(!should_clear_finder_focus(Some(&text_child), input));
        assert!(should_clear_finder_focus(
            Some(side.finder.root.upcast_ref()),
            input
        ));
        assert!(should_clear_finder_focus(
            Some(side.inspector.upcast_ref()),
            input
        ));
        assert!(should_clear_finder_focus(None, input));
    });
}

#[test]
fn type_toggle_switches_tags_and_types_with_scissors_drag_swap() {
    crate::on_gtk_thread(|| {
        use crate::ui::dnd::{set_active_drag, Payload};

        let ctx = test_ctx();
        let side = Side::new(&ctx);
        let toggle = side.modes.type_toggle();
        let stack = toggle
            .child()
            .and_downcast::<gtk::Stack>()
            .expect("type toggle must contain Stack");
        assert_eq!(stack.visible_child_name().as_deref(), Some("icon-off"));
        assert!(!toggle.has_css_class("side-type-scissors"));
        let off_img = stack
            .child_by_name("icon-off")
            .and_downcast::<gtk::Image>()
            .expect("icon-off must be Image");
        let on_img = stack
            .child_by_name("icon-on")
            .and_downcast::<gtk::Image>()
            .expect("icon-on must be Image");
        assert_eq!(off_img.pixel_size(), 22);
        assert_eq!(on_img.pixel_size(), 22);

        set_active_drag(Some(Payload::Tag(
            parse_tag("status:todo").unwrap(),
            Origin::Library,
        )));
        assert_eq!(stack.visible_child_name().as_deref(), Some("scissors"));
        assert!(toggle.has_css_class("side-type-scissors"));

        set_active_drag(None);
        assert_eq!(stack.visible_child_name().as_deref(), Some("icon-off"));
        assert!(!toggle.has_css_class("side-type-scissors"));

        side.apply_finder_filter("todo");
        side.show_types_tab();
        assert_eq!(stack.visible_child_name().as_deref(), Some("icon-on"));
        side.show_inspector(0, Vec::new(), 1);
        assert_eq!(side.tab(), SideTab::Types);
        assert!(toggle.has_css_class("side-type-active"));
        let status_entry = side
            .type_ctrl
            .chips
            .borrow()
            .iter()
            .find(|c| c.tag_type == TagType::from("status"))
            .cloned()
            .expect("status: must appear via status:todo label match");
        assert_eq!(status_entry.match_kind, TypeMatch::Indirect);
        assert!(status_entry.widget.has_css_class("tag-chip-indirect"));
    });
}

#[test]
fn side_header_places_type_toggle_left_and_trash_right() {
    fn has_trash_btn(root: &gtk::Widget) -> bool {
        let mut stack = vec![root.clone()];
        while let Some(w) = stack.pop() {
            if let Some(b) = w.downcast_ref::<gtk::Button>() {
                if b.widget_name() == "side-trash-button"
                    || b.icon_name().as_deref() == Some("user-trash-symbolic")
                {
                    return true;
                }
            }
            let mut child = w.first_child();
            while let Some(c) = child {
                stack.push(c.clone());
                child = c.next_sibling();
            }
        }
        false
    }

    crate::on_gtk_thread(|| {
        let (ctx, rx) = test_ctx_with_rx();
        let seen = Rc::new(RefCell::new(Vec::new()));
        glib::MainContext::default()
            .spawn_local(collect_msgs(rx, seen.clone()));
        let side = Side::new(&ctx);
        let toggle = side.modes.type_toggle();
        let row = toggle
            .parent()
            .and_downcast::<gtk::Box>()
            .expect("type_toggle must sit in header_row");
        assert_eq!(row.first_child(), Some(toggle.clone().upcast()));
        assert_eq!(row.last_child(), Some(side.trash.clone().upcast()));
        assert_eq!(side.trash.widget_name(), "side-trash-button");
        let overlay = side
            .trash
            .child()
            .and_downcast::<gtk::Overlay>()
            .expect("trash child must be gtk::Overlay");
        let base = overlay
            .child()
            .and_downcast::<gtk::Image>()
            .expect("trash base child must be gtk::Image");
        assert_eq!(base.widget_name(), "trash-base-icon");
        assert_eq!(base.icon_name().as_deref(), Some("user-trash-symbolic"));
        let forbid = base
            .next_sibling()
            .and_downcast::<gtk::Image>()
            .expect("trash overlay must include forbidden gtk::Image");
        assert_eq!(forbid.widget_name(), "trash-forbidden-icon");
        assert_eq!(
            forbid.icon_name().as_deref(),
            Some("action-unavailable-symbolic")
        );
        assert!(!forbid.is_visible());
        assert!(!has_trash_btn(side.stage.upcast_ref()));

        side.show_stage(&StageShelf::default(), true);
        assert!(side.trash.has_css_class("trash-active"));
        side.show_stage(&StageShelf::default(), false);
        assert!(!side.trash.has_css_class("trash-active"));

        side.trash.emit_clicked();
        let msgs = drain_msgs(&seen);
        assert!(matches!(msgs.as_slice(), [Msg::ToggleTrash]), "{msgs:?}");
    });
}

#[test]
fn trash_button_updates_classes_and_forbidden_icon_on_drag() {
    use crate::ui::dnd::{set_active_drag, set_focus_active, Payload};
    use ttfm::types::ItemId;

    crate::on_gtk_thread(|| {
        let ctx = test_ctx();
        let side = Side::new(&ctx);
        let overlay =
            side.trash.child().and_downcast::<gtk::Overlay>().unwrap();
        let forbid = overlay
            .child()
            .unwrap()
            .next_sibling()
            .and_downcast::<gtk::Image>()
            .unwrap();

        assert!(!side.trash.has_css_class("trash-drop-ready"));
        assert!(!side.trash.has_css_class("trash-drop-forbidden"));
        assert!(!forbid.is_visible());

        // Deletable: Items & Library custom Tag/Type.
        let lib_tag =
            Payload::Tag(parse_tag("status:todo").unwrap(), Origin::Library);
        let lib_type = Payload::Type(TagType::from("status"), Origin::Library);
        for payload in
            [Payload::Items(vec![ItemId::Stored(1)]), lib_tag, lib_type]
        {
            set_active_drag(Some(payload.clone()));
            assert!(
                side.trash.has_css_class("trash-drop-ready"),
                "{payload:?}"
            );
            assert!(
                !side.trash.has_css_class("trash-drop-forbidden"),
                "{payload:?}"
            );
            assert!(!forbid.is_visible(), "{payload:?}");
        }

        // Focus-dependent Inspector tag: forbidden when unfocused.
        let ins_tag =
            Payload::Tag(parse_tag("status:todo").unwrap(), Origin::Inspector);
        set_focus_active(false);
        set_active_drag(Some(ins_tag.clone()));
        assert!(side.trash.has_css_class("trash-drop-forbidden"));
        assert!(!side.trash.has_css_class("trash-drop-ready"));
        assert!(forbid.is_visible());

        set_focus_active(true);
        set_active_drag(Some(ins_tag));
        assert!(side.trash.has_css_class("trash-drop-ready"));
        assert!(!side.trash.has_css_class("trash-drop-forbidden"));
        assert!(!forbid.is_visible());

        // Non-deletable system tag/type & query.
        for payload in [
            Payload::Tag(parse_tag("size:10").unwrap(), Origin::Library),
            Payload::Type(TagType::from("name"), Origin::Library),
            Payload::Query("status:todo".into()),
        ] {
            set_active_drag(Some(payload.clone()));
            assert!(
                side.trash.has_css_class("trash-drop-forbidden"),
                "{payload:?}"
            );
            assert!(
                !side.trash.has_css_class("trash-drop-ready"),
                "{payload:?}"
            );
            assert!(forbid.is_visible(), "{payload:?}");
        }

        set_active_drag(None);
        set_focus_active(false);
        assert!(!side.trash.has_css_class("trash-drop-ready"));
        assert!(!side.trash.has_css_class("trash-drop-forbidden"));
        assert!(!forbid.is_visible());
    });
}

#[test]
fn side_preview_readonly_blocks_edits_selection_and_keeps_search() {
    use crate::ui::dnd::is_drag_blocked;

    crate::on_gtk_thread(|| {
        let ctx = test_ctx();
        let side = Side::new(&ctx);
        side.apply_finder_filter("newkind:demo");
        side.show_inspector(0, Vec::new(), 1);
        assert!(side.create_tag.button.is_visible());

        let todo = parse_tag("status:todo").unwrap();
        side.tag_ctrl
            .handle_chip_click(todo.clone(), ClickMods::default());
        assert!(side.has_tag_selection());

        side.set_preview_readonly(true);
        assert!(side.inspector.has_css_class("side-preview-readonly"));
        assert!(is_drag_blocked());
        assert!(!side.has_tag_selection());
        assert!(!side.create_tag.button.is_visible());
        assert!(!side.create_type.button.is_visible());
        assert!(!side.create_attach.button.is_visible());

        side.tag_ctrl.handle_chip_click(todo, ClickMods::default());
        assert!(!side.has_tag_selection());

        side.show_types_tab();
        assert_eq!(side.tab(), SideTab::Types);
        side.type_ctrl
            .handle_chip_click(TagType::from("status"), ClickMods::default());
        assert!(!side.has_type_selection());
        assert!(!side.create_type.button.is_visible());

        side.show_tags_tab();
        side.apply_finder_filter("status:todo");
        assert!(side.has_finder_filter());

        side.apply_finder_filter("newkind:demo");
        side.set_preview_readonly(false);
        assert!(!side.inspector.has_css_class("side-preview-readonly"));
        assert!(!is_drag_blocked());
        assert!(side.create_tag.button.is_visible());
    });
}

#[test]
fn click_mode_helpers_and_range_behave_as_designed() {
    use relm4::gtk::gdk;

    let default_prefs = ClickModePrefs::default();
    assert_eq!(
        next_click_mode(ClickMode::Replace, false, &default_prefs.cycle),
        ClickMode::Or
    );
    assert_eq!(
        next_click_mode(ClickMode::Or, false, &default_prefs.cycle),
        ClickMode::And
    );
    assert_eq!(
        next_click_mode(ClickMode::And, false, &default_prefs.cycle),
        ClickMode::Replace
    );
    let custom_cycle =
        vec![ClickMode::Replace, ClickMode::Diff, ClickMode::Nest];
    assert_eq!(
        next_click_mode(ClickMode::Replace, false, &custom_cycle),
        ClickMode::Diff
    );
    assert_eq!(
        next_click_mode(ClickMode::Diff, false, &custom_cycle),
        ClickMode::Nest
    );
    assert_eq!(
        next_click_mode(ClickMode::Nest, false, &custom_cycle),
        ClickMode::Replace
    );
    assert_eq!(
        next_click_mode(ClickMode::And, false, &custom_cycle),
        ClickMode::Replace
    );
    assert_eq!(
        next_click_mode(ClickMode::Replace, true, &custom_cycle),
        ClickMode::Or
    );
    assert_eq!(
        next_click_mode(ClickMode::Or, true, &custom_cycle),
        ClickMode::Replace
    );
    assert_eq!(
        next_click_mode(ClickMode::Nest, true, &custom_cycle),
        ClickMode::Replace
    );

    let custom_prefs = ClickModePrefs {
        cycle: custom_cycle,
        ctrl: ClickMode::Diff,
        alt: ClickMode::Nest,
    };
    assert_eq!(
        effective_click_mode(
            ClickMode::Replace,
            false,
            true,
            false,
            &custom_prefs
        ),
        ClickMode::Diff
    );
    assert_eq!(
        effective_click_mode(
            ClickMode::Replace,
            false,
            false,
            true,
            &custom_prefs
        ),
        ClickMode::Nest
    );
    assert_eq!(
        effective_click_mode(
            ClickMode::Replace,
            true,
            false,
            true,
            &custom_prefs
        ),
        ClickMode::Replace
    );
    assert_eq!(
        effective_click_mode(
            ClickMode::Nest,
            true,
            false,
            false,
            &custom_prefs
        ),
        ClickMode::Replace
    );
    assert_eq!(
        effective_click_mode(
            ClickMode::Replace,
            true,
            true,
            false,
            &custom_prefs
        ),
        ClickMode::Or
    );

    assert_eq!(click_mode_visual(ClickMode::Replace, false).0, "🡔");
    assert_eq!(click_mode_visual(ClickMode::Replace, false).1, None);
    assert_eq!(click_mode_visual(ClickMode::Replace, true).0, ".");
    assert_eq!(
        click_mode_visual(ClickMode::Or, false).1,
        Some("click-mode-or")
    );
    assert_eq!(
        click_mode_visual(ClickMode::And, false).1,
        Some("click-mode-and")
    );
    assert_eq!(click_mode_visual(ClickMode::Diff, false).0, "-");
    assert_eq!(
        click_mode_visual(ClickMode::Diff, false).1,
        Some("click-mode-diff")
    );
    assert_eq!(click_mode_visual(ClickMode::Nest, false).0, "&:");
    assert_eq!(
        click_mode_visual(ClickMode::Nest, false).1,
        Some("click-mode-nest")
    );

    assert_eq!(
        modifier_state_after_key(
            gdk::Key::Control_L,
            gdk::ModifierType::empty(),
            true
        ),
        (true, false)
    );
    assert_eq!(
        modifier_state_after_key(
            gdk::Key::Control_L,
            gdk::ModifierType::CONTROL_MASK,
            false
        ),
        (false, false)
    );
    assert_eq!(
        modifier_state_after_key(
            gdk::Key::Alt_L,
            gdk::ModifierType::CONTROL_MASK,
            true
        ),
        (true, true)
    );

    let items = vec![1, 2, 3, 4, 5];
    assert_eq!(chip_range(&items, Some(&2), &4), vec![2, 3, 4]);
    assert_eq!(chip_range(&items, Some(&4), &2), vec![2, 3, 4]);
    assert_eq!(chip_range(&items, None, &3), vec![3]);
    assert_eq!(chip_range(&items, Some(&99), &3), vec![3]);
}

#[test]
fn type_tab_supports_click_modes_shift_range_and_compound_remove() {
    crate::on_gtk_thread(|| {
        let (ctx, rx) = test_ctx_with_rx();
        let seen = Rc::new(RefCell::new(Vec::new()));
        glib::MainContext::default()
            .spawn_local(collect_msgs(rx, seen.clone()));
        let side = Side::new(&ctx);
        side.show_types_tab();
        side.show_inspector(0, Vec::new(), 1);
        let ordered: Vec<TagType> = side
            .type_ctrl
            .chips
            .borrow()
            .iter()
            .map(|c| c.tag_type.clone())
            .collect();
        assert!(ordered.len() >= 3);
        let (t0, t1, t2) =
            (ordered[0].clone(), ordered[1].clone(), ordered[2].clone());

        side.sync_query_chips(&analyze_query_chips(&format!(
            "{t0}: & {t1}: | {t2}:"
        )));
        drain_msgs(&seen);
        side.simulate_type_click_mods(&t2, ClickMods::default());
        let msgs = drain_msgs(&seen);
        assert!(
            msgs.iter().any(|m| {
                matches!(
                    m,
                    Msg::RemoveChipQuery {
                        role: ChipQueryRole::Or,
                        func: None,
                        chip: SingleChip::Type(ty),
                    } if *ty == t2
                )
            }),
            "{msgs:?}"
        );

        side.simulate_type_click_mods(&t0, ClickMods::default());
        assert!(drain_msgs(&seen).iter().any(|m| matches!(
            m,
            Msg::RemoveChipQuery {
                role: ChipQueryRole::And,
                func: None,
                chip: SingleChip::Type(ty),
            } if *ty == t0
        )));
        side.sync_query_chips(&analyze_query_chips(&format!("{t1}:")));
        side.simulate_type_click_mods(&t0, ClickMods::default());
        assert!(!side.type_ctrl.query_chips.borrow().has_non_or());
        drain_msgs(&seen);
        side.simulate_type_click_mods(&t0, ClickMods::default());
        let msgs = drain_msgs(&seen);
        assert!(
            msgs.iter().any(|m| {
                matches!(
                    m,
                    Msg::ApplyChipQuery {
                        mode: QueryApplyMode::Replace,
                        target: ChipTarget::Types(ts),
                    } if ts.is_empty()
                )
            }),
            "{msgs:?}"
        );

        side.sync_query_chips(&analyze_query_chips(STAR_QUERY));
        drain_msgs(&seen);
        side.simulate_type_click_mods(&t0, ClickMods::default());
        drain_msgs(&seen);
        side.simulate_type_click_mods(
            &t2,
            ClickMods {
                shift: true,
                ..Default::default()
            },
        );
        let msgs = drain_msgs(&seen);
        assert!(
            msgs.iter().any(|m| {
                matches!(
                    m,
                    Msg::ApplyChipQuery {
                        mode: QueryApplyMode::Replace,
                        target: ChipTarget::Types(ts),
                    } if *ts == ordered[..=2]
                )
            }),
            "{msgs:?}"
        );

        side.set_focused(true);
        drain_msgs(&seen);
        side.simulate_type_click_mods(&t0, ClickMods::default());
        side.simulate_type_click_mods(
            &t1,
            ClickMods {
                ctrl: true,
                ..Default::default()
            },
        );
        let msgs = drain_msgs(&seen);
        assert!(
            msgs.iter().any(|m| {
                matches!(
                    m,
                    Msg::TypeSelectionChanged(ts)
                        if *ts == vec![t0.clone(), t1.clone()]
                )
            }),
            "{msgs:?}"
        );
    });
}

#[test]
fn attached_height_cap_and_toggle_label_rules() {
    assert_eq!(attached_max_chips_height(600, 56), 144);
    assert_eq!(attached_max_chips_height(0, 56), 144);
    assert_eq!(attached_max_chips_height(120, 56), 1);
    assert_eq!(attached_max_chips_height(300, -10), 100);

    assert_eq!(attached_toggle_label(false, 0), None);
    assert_eq!(attached_toggle_label(true, 0), None);
    assert_eq!(
        attached_toggle_label(false, 4).as_deref(),
        Some("全て表示 (残り 4 件)")
    );
    assert_eq!(
        attached_toggle_label(true, 4).as_deref(),
        Some("折りたたむ")
    );
}

fn find_widget_by_name(
    root: &impl IsA<gtk::Widget>,
    name: &str,
) -> gtk::Widget {
    let mut stack = vec![root.clone().upcast::<gtk::Widget>()];
    while let Some(widget) = stack.pop() {
        if widget.widget_name() == name {
            return widget;
        }
        let mut child = widget.first_child();
        while let Some(c) = child {
            child = c.next_sibling();
            stack.push(c);
        }
    }
    panic!("widget {name} not found");
}

#[test]
fn right_click_menus_and_type_sync_with_modifiers_work() {
    crate::on_gtk_thread(|| {
        let db = Db::shared_samples();
        let (tx, rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let panel = Panel::new(&overlay);
        let ctx = Ctx {
            tx,
            db,
            panel: panel.clone(),
        };
        let seen = Rc::new(RefCell::new(Vec::new()));
        glib::MainContext::default()
            .spawn_local(collect_msgs(rx, seen.clone()));

        let side = Side::new(&ctx);
        overlay.set_child(Some(&side.inspector));
        let _win = crate::test_window(420, 620, &overlay);
        side.show_inspector(0, Vec::new(), 1);

        let mode_btn = find_widget_by_name(&side.inspector, "side-click-mode")
            .downcast::<gtk::Button>()
            .unwrap();
        let func_btn = find_widget_by_name(&side.inspector, "side-func-mode")
            .downcast::<gtk::Button>()
            .unwrap();

        side.open_click_mode_menu_for_test();
        assert!(panel.is_open());

        let grid = find_widget_by_name(&overlay, "click-mode-menu-grid")
            .downcast::<gtk::Grid>()
            .unwrap();
        let header_at = |col: i32| -> Option<String> {
            grid.child_at(col, 0)
                .and_downcast::<gtk::Label>()
                .map(|l| l.label().to_string())
        };
        assert_eq!(header_at(0).as_deref(), Some("表示"));
        assert_eq!(header_at(1).as_deref(), Some("Ctrl"));
        assert_eq!(header_at(2).as_deref(), Some("Alt"));
        assert!(grid.child_at(3, 0).is_none());
        assert_eq!(
            grid.child_at(0, 1).map(|w| w.widget_name().to_string()),
            Some("click-mode-cycle-replace".to_string())
        );
        assert_eq!(
            grid.child_at(1, 1).map(|w| w.widget_name().to_string()),
            Some("click-mode-ctrl-replace".to_string())
        );
        assert_eq!(
            grid.child_at(2, 1).map(|w| w.widget_name().to_string()),
            Some("click-mode-alt-replace".to_string())
        );
        let replace_name =
            find_widget_by_name(&overlay, "click-mode-name-replace")
                .downcast::<gtk::Button>()
                .unwrap();
        assert_eq!(
            grid.child_at(3, 1),
            Some(replace_name.clone().upcast::<gtk::Widget>())
        );
        assert!(replace_name.has_css_class("tag-chip-selected"));
        assert!(!replace_name.has_css_class("click-mode-radio-replace"));

        let nest_name = find_widget_by_name(&overlay, "click-mode-name-nest")
            .downcast::<gtk::Button>()
            .unwrap();
        nest_name.emit_clicked();
        assert!(!panel.is_open());
        assert_eq!(mode_btn.label().as_deref(), Some("&:"));
        assert_eq!(side.tab(), SideTab::Types);

        side.open_click_mode_menu_for_test();
        let diff_cycle = find_widget_by_name(&overlay, "click-mode-cycle-diff")
            .downcast::<gtk::CheckButton>()
            .unwrap();
        let or_cycle = find_widget_by_name(&overlay, "click-mode-cycle-or")
            .downcast::<gtk::CheckButton>()
            .unwrap();
        let and_cycle = find_widget_by_name(&overlay, "click-mode-cycle-and")
            .downcast::<gtk::CheckButton>()
            .unwrap();
        let replace_cycle =
            find_widget_by_name(&overlay, "click-mode-cycle-replace")
                .downcast::<gtk::CheckButton>()
                .unwrap();
        assert!(!diff_cycle.is_active());
        diff_cycle.set_active(true);
        or_cycle.set_active(false);
        and_cycle.set_active(false);
        diff_cycle.set_active(false);
        assert!(!replace_cycle.is_sensitive());

        let alt_nest = find_widget_by_name(&overlay, "click-mode-alt-nest")
            .downcast::<gtk::CheckButton>()
            .unwrap();
        alt_nest.set_active(true);
        let msgs = drain_msgs(&seen);
        assert!(msgs.iter().any(|m| matches!(
            m,
            Msg::UpdateClickModePrefs(p) if p.alt == ClickMode::Nest
        )));

        let replace_name =
            find_widget_by_name(&overlay, "click-mode-name-replace")
                .downcast::<gtk::Button>()
                .unwrap();
        replace_name.emit_clicked();
        assert_eq!(side.tab(), SideTab::Tags);
        side.set_modifier_keys_for_test(false, true);
        assert_eq!(mode_btn.label().as_deref(), Some("&:"));
        assert_eq!(side.tab(), SideTab::Types);
        side.set_modifier_keys_for_test(false, false);
        crate::assert_replace_mode_icon(&mode_btn);
        assert_eq!(side.tab(), SideTab::Tags);

        side.open_func_mode_menu_for_test();
        assert!(panel.is_open());
        let avg_item = find_widget_by_name(&overlay, "func-mode-item-avg")
            .downcast::<gtk::Button>()
            .unwrap();
        avg_item.emit_clicked();
        assert!(!panel.is_open());
        assert_eq!(func_btn.label().as_deref(), Some("μ"));
        assert_eq!(side.tab(), SideTab::Types);
        assert_eq!(side.current_func(), QueryFunc::Avg);

        side.show_inspector(0, Vec::new(), 2);
        let first_type_lbl =
            side.type_ctrl.chips.borrow()[0].widget.label().to_string();
        assert!(first_type_lbl.starts_with("μ("), "{first_type_lbl}");

        side.add_cut_operand("sum(size:)".to_string());
        assert!(side.cut_type_box.is_visible());
        side.consume_func_oneshot();
        assert_eq!(side.current_func(), QueryFunc::Id);
        assert_eq!(side.tab(), SideTab::Tags);
    });
}

#[test]
fn and_diff_nest_chip_click_emits_remove_msgs() {
    crate::on_gtk_thread(|| {
        let (ctx, rx) = test_ctx_with_rx();
        let seen = Rc::new(RefCell::new(Vec::new()));
        glib::MainContext::default()
            .spawn_local(collect_msgs(rx, seen.clone()));
        let side = Side::new(&ctx);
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

        let mode_btn = find_widget_by_name(&side.inspector, "side-click-mode")
            .downcast::<gtk::Button>()
            .unwrap();
        let a = parse_tag("status:todo").unwrap();
        let b = parse_tag("status:done").unwrap();
        let proj = TagType::from("project");
        let ext = TagType::from("extension");

        mode_btn.emit_clicked(); // -> And
        side.sync_query_chips(&analyze_query_chips(
            "status:todo & status:done",
        ));
        drain_msgs(&seen);
        side.simulate_tag_click_mods(&a, ClickMods::default());
        assert!(drain_msgs(&seen).iter().any(|m| matches!(
            m,
            Msg::RemoveChipQuery {
                role: ChipQueryRole::And,
                func: None,
                chip: SingleChip::Tag(t),
            } if *t == a
        )));

        side.sync_query_chips(&analyze_query_chips("status:todo"));
        drain_msgs(&seen);
        side.simulate_tag_click_mods(&a, ClickMods::default());
        assert!(drain_msgs(&seen).iter().any(|m| matches!(
            m,
            Msg::ApplyChipQuery {
                mode: QueryApplyMode::Replace,
                target: ChipTarget::Tags(t),
            } if t.is_empty()
        )));

        mode_btn.emit_clicked(); // -> Diff
        side.sync_query_chips(&analyze_query_chips(
            "status:todo - status:done",
        ));
        drain_msgs(&seen);
        side.simulate_tag_click_mods(&b, ClickMods::default());
        assert!(drain_msgs(&seen).iter().any(|m| matches!(
            m,
            Msg::RemoveChipQuery {
                role: ChipQueryRole::Not,
                func: None,
                chip: SingleChip::Tag(t),
            } if *t == b
        )));

        side.sync_query_chips(&analyze_query_chips("project: -: extension:"));
        side.show_types_tab();
        side.show_inspector(0, Vec::new(), 1);
        drain_msgs(&seen);
        side.simulate_type_click_mods(&ext, ClickMods::default());
        assert!(drain_msgs(&seen).iter().any(|m| matches!(
            m,
            Msg::RemoveChipQuery {
                role: ChipQueryRole::Not,
                func: None,
                chip: SingleChip::Type(t),
            } if *t == ext
        )));

        mode_btn.emit_clicked(); // -> Nest
        side.sync_query_chips(&analyze_query_chips(
            "project: &: (status:todo)",
        ));
        drain_msgs(&seen);
        side.simulate_type_click_mods(&proj, ClickMods::default());
        assert!(drain_msgs(&seen).iter().any(|m| matches!(
            m,
            Msg::RemoveChipQuery {
                role: ChipQueryRole::Nest,
                func: None,
                chip: SingleChip::Type(t),
            } if *t == proj
        )));
    });
}

#[test]
fn func_mode_highlights_matching_func_chips_and_click_removes_func() {
    crate::on_gtk_thread(|| {
        let (ctx, rx) = test_ctx_with_rx();
        let seen = Rc::new(RefCell::new(Vec::new()));
        glib::MainContext::default()
            .spawn_local(collect_msgs(rx, seen.clone()));
        let side = Side::new(&ctx);
        side.show_inspector(0, Vec::new(), 1);

        let func_btn = find_widget_by_name(&side.inspector, "side-func-mode")
            .downcast::<gtk::Button>()
            .unwrap();
        let todo = parse_tag("status:todo").unwrap();
        let done = parse_tag("status:done").unwrap();

        side.sync_query_chips(&analyze_query_chips(
            "status:todo | count(status:done)",
        ));
        let has_sel = |tag: &TypedTag| {
            side.tag_ctrl
                .chips
                .borrow()
                .iter()
                .find(|c| &c.tag == tag)
                .unwrap()
                .compact
                .root
                .has_css_class("tag-chip-selected")
        };
        assert!(has_sel(&todo));
        assert!(!has_sel(&done));

        func_btn.emit_clicked(); // -> n (Count)
        assert!(!has_sel(&todo));
        assert!(has_sel(&done));

        drain_msgs(&seen);
        side.simulate_tag_click_mods(&done, ClickMods::default());
        assert!(drain_msgs(&seen).iter().any(|m| matches!(
            m,
            Msg::RemoveChipQuery {
                role: ChipQueryRole::Or,
                func: Some(QueryFunc::Count),
                chip: SingleChip::Tag(tag),
            } if *tag == done
        )));
        assert_eq!(side.current_func(), QueryFunc::Id);
        assert!(has_sel(&todo));
        assert!(!has_sel(&done));

        side.sync_query_chips(&analyze_query_chips(
            "status:todo & count(status:done)",
        ));
        func_btn.emit_clicked(); // -> Count
        drain_msgs(&seen);
        side.simulate_tag_click_mods(&done, ClickMods::default());
        assert!(drain_msgs(&seen).iter().any(|m| matches!(
            m,
            Msg::RemoveChipQuery {
                role: ChipQueryRole::And,
                func: Some(QueryFunc::Count),
                chip: SingleChip::Tag(tag),
            } if *tag == done
        )));
    });
}

#[test]
fn func_button_glows_on_tag_drag_only_when_not_id() {
    crate::on_gtk_thread(|| {
        use crate::ui::dnd::{set_active_drag, Origin, Payload};

        let ctx = test_ctx();
        let side = Side::new(&ctx);
        let func_btn = find_widget_by_name(&side.inspector, "side-func-mode")
            .downcast::<gtk::Button>()
            .unwrap();
        let tag =
            Payload::Tag(parse_tag("status:todo").unwrap(), Origin::Library);

        assert_eq!(side.current_func(), QueryFunc::Id);
        set_active_drag(Some(tag.clone()));
        assert!(!func_btn.has_css_class("func-drop-ready"));
        set_active_drag(None);

        func_btn.emit_clicked();
        assert_eq!(side.current_func(), QueryFunc::Count);
        set_active_drag(Some(tag));
        assert!(func_btn.has_css_class("func-drop-ready"));
        set_active_drag(None);
        assert!(!func_btn.has_css_class("func-drop-ready"));
    });
}

#[test]
fn type_toggle_symbolic_icon_svg_has_baked_rotation() {
    let svg_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("resource/icon/typedtag-type-symbolic.svg");
    let svg = std::fs::read_to_string(&svg_path)
        .expect("typedtag-type-symbolic.svg must exist");
    assert!(!svg.contains("transform="), "{svg}");
    assert!(svg.contains("<path"), "{svg}");
}

#[test]
fn type_toggle_outline_svg_is_filled_evenodd_with_baked_rotation() {
    let svg_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("resource/icon/typedtag-type-outline-symbolic.svg");
    let svg = std::fs::read_to_string(&svg_path)
        .expect("typedtag-type-outline-symbolic.svg must exist");
    assert!(!svg.contains("transform="), "{svg}");
    assert!(!svg.contains("fill=\"none\""), "{svg}");
    assert!(!svg.contains("stroke="), "{svg}");
    assert!(svg.contains("fill-rule=\"evenodd\""), "{svg}");
    assert!(svg.contains("<path"), "{svg}");
    crate::on_gtk_thread(move || {
        use relm4::gtk::{self, gio};

        let paintable = gtk::IconPaintable::for_file(
            &gio::File::for_path(&svg_path),
            32,
            1,
        );
        assert!(paintable.file().is_some());
    });
}

#[test]
fn type_toggle_stays_active_when_clicked_off_while_modifier_forces_type() {
    crate::on_gtk_thread(|| {
        let ctx = test_ctx();
        let side = Side::new(&ctx);
        side.apply_click_mode_prefs(ClickModePrefs {
            alt: ClickMode::Nest,
            ..ClickModePrefs::default()
        });
        side.modes.set_modifiers(false, true);
        let toggle = side.modes.type_toggle();
        assert!(toggle.is_active());

        toggle.set_active(false);
        assert!(toggle.is_active());
        assert!(toggle.has_css_class("side-type-active"));
    });
}

#[test]
fn tag_chip_classes_distinguish_editable_and_removable_states() {
    use ttfm::types::SType;

    let status = parse_tag("status:todo").unwrap();
    assert_eq!(tag_chip_classes(&status, true), ("tag-chip", false));
    assert_eq!(tag_chip_classes(&status, false), ("tag-chip", true));

    let path = parse_tag("path:/tmp/demo").unwrap();
    assert_eq!(tag_chip_classes(&path, true), ("tag-chip", false));
    assert_eq!(tag_chip_classes(&path, false), ("tag-chip", true));

    let itemfile = TypedTag::new(SType::Itemfile, "/tmp/demo");
    assert_eq!(tag_chip_classes(&itemfile, true), ("tag-chip", false));
    assert_eq!(
        tag_chip_classes(&itemfile, false),
        ("tag-chip-forbidden", false)
    );

    let item_id = TypedTag::new(SType::ItemId, 1_i64);
    assert_eq!(tag_chip_classes(&item_id, true), ("tag-chip", false));
    assert_eq!(
        tag_chip_classes(&item_id, false),
        ("tag-chip-forbidden", false)
    );

    let size = TypedTag::new(SType::Size, 10_i64);
    assert_eq!(
        tag_chip_classes(&size, false),
        ("tag-chip-forbidden", false)
    );

    let meta = TypedTag::new(SType::TypedTag, "*");
    assert_eq!(tag_chip_classes(&meta, true), ("tag-chip-forbidden", false));
}
