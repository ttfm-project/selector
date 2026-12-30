mod mode_model_tests {
    use ttfm::TagType;

    use super::super::mode_model::{
        attached_max_chips_height, attached_toggle_label,
        attached_types_for_filter, can_attach_wanted, chip_range,
        click_mode_visual, cut_type_label, cut_type_tooltip,
        effective_click_mode, filter_heading_text, finder_pin_visual,
        next_click_mode, resolve_drag_origin, resolve_expanded_types,
        selected_tags_heading, selected_types_heading,
        sort_attached_tags_for_filter, toggle_type_group_override,
        type_chip_text, ClickMods, FocusModeEffect, SideModeState,
        SideViewMode, TypeToggleEffect,
    };
    use crate::domain::db::{TagFilter, TypeEntry, TypeMatch};
    use crate::domain::dnd::Origin;
    use crate::domain::prefs::{ClickMode, ClickModePrefs};
    use crate::domain::tags::parse_tag;
    use crate::query_bar::QueryFunc;

    #[test]
    fn side_mode_state_tracks_forced_type_reset_and_clear_button() {
        let mut mode = SideModeState::default();
        assert!(!mode.forced_type());
        assert_eq!(mode.effective_view_mode(), SideViewMode::Grouped);
        assert!(!mode.is_type_mode());

        mode.set_click_base(ClickMode::Nest);
        assert!(mode.forced_type());
        assert!(mode.is_type_mode());

        assert!(mode.set_func(QueryFunc::Sum));
        assert!(mode.forced_type());

        // Switching away from Types resets forced click/func modes.
        assert_eq!(
            mode.set_view_mode_manual(SideViewMode::Tags),
            TypeToggleEffect {
                type_changed: true,
                click_reset: true,
                func_reset: true,
            }
        );
        assert_eq!(mode.click_base, ClickMode::Replace);
        assert_eq!(mode.func, QueryFunc::Id);
        assert!(!mode.forced_type());
        assert_eq!(mode.effective_view_mode(), SideViewMode::Tags);

        // Cycle: Tags -> Grouped -> Types -> Tags.
        assert_eq!(
            mode.cycle_view_mode(),
            TypeToggleEffect {
                type_changed: true,
                click_reset: false,
                func_reset: false,
            }
        );
        assert_eq!(mode.effective_view_mode(), SideViewMode::Grouped);
        assert_eq!(mode.cycle_view_mode().type_changed, true);
        assert_eq!(mode.effective_view_mode(), SideViewMode::Types);
        assert_eq!(
            mode.set_view_mode_manual(SideViewMode::Types),
            TypeToggleEffect::default()
        );
        assert_eq!(mode.cycle_view_mode().type_changed, true);
        assert_eq!(mode.effective_view_mode(), SideViewMode::Tags);

        // Entering focus clears oneshot func, resets click_base, and suppresses
        // forced type. Same-state calls return None; preview_readonly reports
        // changes only when toggled.
        mode.set_click_base(ClickMode::Nest);
        assert!(mode.set_func(QueryFunc::Count));
        assert_eq!(
            mode.set_focus_active(true),
            Some(FocusModeEffect { func_reset: true })
        );
        assert_eq!(mode.set_focus_active(true), None);
        assert!(!mode.forced_type());
        assert_eq!(mode.effective_click_mode_current(), ClickMode::Replace);
        assert_eq!(
            mode.clear_button_state(false, true),
            (false, "選択をクリア")
        );
        assert_eq!(
            mode.clear_button_state(true, false),
            (true, "選択をクリア")
        );

        assert!(mode.set_preview_readonly(true));
        assert!(!mode.set_preview_readonly(true));
        assert_eq!(
            mode.clear_button_state(true, true),
            (false, "選択をクリア")
        );

        assert!(mode.set_preview_readonly(false));
        assert_eq!(
            mode.set_focus_active(false),
            Some(FocusModeEffect { func_reset: false })
        );
        assert_eq!(
            mode.clear_button_state(false, true),
            (true, "クエリと選択をクリア")
        );

        // Switching to Tags while Alt forces Nest keeps Types mode active.
        mode.apply_prefs(ClickModePrefs {
            alt: ClickMode::Nest,
            ..ClickModePrefs::default()
        });
        mode.set_modifiers(false, true);
        assert!(mode.is_type_mode());
        let off_effect = mode.set_view_mode_manual(SideViewMode::Tags);
        assert!(!off_effect.type_changed);
        assert!(mode.is_type_mode());
    }

    #[test]
    fn grouped_type_resolution_and_toggle_override_rules() {
        let entry = |name: &str| TypeEntry {
            tag_type: TagType::from(name),
            match_kind: TypeMatch::Direct,
        };
        let ordered = vec![
            entry("album"),
            entry("project"),
            entry("status"),
            entry("name"),
            entry("extension"),
        ];
        let (exp, col) = resolve_expanded_types(&ordered, &[], &[]);
        assert_eq!(
            exp.iter()
                .map(|e| e.tag_type.to_string())
                .collect::<Vec<_>>(),
            vec!["album", "project", "status"]
        );
        assert_eq!(
            col.iter()
                .map(|e| e.tag_type.to_string())
                .collect::<Vec<_>>(),
            vec!["name", "extension"]
        );

        let (m_exp, m_col) =
            toggle_type_group_override("name", false, false, &[], &[]);
        assert_eq!(m_exp, vec!["name"]);
        assert!(m_col.is_empty());

        let (m_exp, m_col) =
            toggle_type_group_override("album", true, true, &m_exp, &m_col);
        assert_eq!(m_exp, vec!["name"]);
        assert_eq!(m_col, vec!["album"]);

        let (exp, col) = resolve_expanded_types(&ordered, &m_exp, &m_col);
        assert_eq!(
            exp.iter()
                .map(|e| e.tag_type.to_string())
                .collect::<Vec<_>>(),
            vec!["project", "status", "name"]
        );
        assert_eq!(
            col.iter()
                .map(|e| e.tag_type.to_string())
                .collect::<Vec<_>>(),
            vec!["album", "extension"]
        );

        let (m_exp, m_col) =
            toggle_type_group_override("name", true, false, &m_exp, &m_col);
        assert!(m_exp.is_empty());
        assert_eq!(m_col, vec!["album"]);

        // Pinned default_top keeps initially-expanded Types open even when
        // their rank drops below the top 3.
        let default_top = vec![
            "album".to_string(),
            "project".to_string(),
            "status".to_string(),
        ];
        let reordered = vec![
            entry("album"),
            entry("name"),
            entry("extension"),
            entry("project"),
            entry("status"),
        ];
        let (exp, col) =
            crate::inspector::mode_model::resolve_expanded_types_with_defaults(
                &reordered,
                &default_top,
                &[],
                &[],
            );
        assert_eq!(
            exp.iter()
                .map(|e| e.tag_type.to_string())
                .collect::<Vec<_>>(),
            vec!["album", "project", "status"]
        );
        assert_eq!(
            col.iter()
                .map(|e| e.tag_type.to_string())
                .collect::<Vec<_>>(),
            vec!["name", "extension"]
        );

        // Explicit collapse in right pane still closes a pinned default Type.
        let (m_exp2, m_col2) =
            toggle_type_group_override("status", true, true, &[], &[]);
        let (exp2, col2) =
            crate::inspector::mode_model::resolve_expanded_types_with_defaults(
                &reordered,
                &default_top,
                &m_exp2,
                &m_col2,
            );
        assert_eq!(
            exp2.iter()
                .map(|e| e.tag_type.to_string())
                .collect::<Vec<_>>(),
            vec!["album", "project"]
        );
        assert_eq!(
            col2.iter()
                .map(|e| e.tag_type.to_string())
                .collect::<Vec<_>>(),
            vec!["name", "extension", "status"]
        );
    }

    #[test]
    fn pure_mode_and_filter_helpers_behave_consistently() {
        let prefs = ClickModePrefs::default();
        assert_eq!(
            next_click_mode(ClickMode::Replace, false, &prefs.cycle),
            ClickMode::Or
        );
        assert_eq!(
            next_click_mode(ClickMode::Replace, true, &prefs.cycle),
            ClickMode::Or
        );
        assert_eq!(
            effective_click_mode(ClickMode::And, true, true, false, &prefs),
            ClickMode::Or
        );
        assert_eq!(click_mode_visual(ClickMode::Nest, false).0, "&:");

        let m = SideModeState::default();
        assert_eq!(
            m.effective_click_mode(ClickMods {
                ctrl: true,
                alt: false,
                shift: false,
            }),
            ClickMode::Or
        );

        let ordered = vec![1, 2, 3, 4];
        assert_eq!(chip_range(&ordered, Some(&3), &1), vec![1, 2, 3]);
        assert_eq!(
            cut_type_label(&[TagType::from("status"), TagType::from("rank")]),
            "status: (+1)"
        );
        assert_eq!(cut_type_tooltip(&[TagType::from("status")]), "status:");
        assert_eq!(type_chip_text(&TagType::from("a")), "a:");
        assert_eq!(attached_max_chips_height(0, 56), 144);
        assert_eq!(
            attached_toggle_label(false, 2).as_deref(),
            Some("全て表示 (残り 2 件)")
        );
        assert_eq!(finder_pin_visual(true).0, "edit-clear-symbolic");
        assert!(selected_tags_heading(2, 1, 3, true).contains("絞込中"));
        assert!(selected_types_heading(2, 1, 1, false).contains("Type"));
        assert_eq!(
            filter_heading_text(" status: ", &TagFilter::parse("status:"))
                .as_deref(),
            Some("絞り込み中: status:")
        );

        let t1 = parse_tag("status:todo").unwrap();
        let t2 = parse_tag("project:selector").unwrap();
        let mut attached = vec![(t2.clone(), 1), (t1.clone(), 1)];
        sort_attached_tags_for_filter(
            &mut attached,
            &TagFilter::parse("status:todo"),
            |_| None,
        );
        assert_eq!(attached[0].0, t1);
        assert!(!can_attach_wanted("status:todo", &attached, 1));
        assert!(can_attach_wanted("status:done", &attached, 1));
        assert_eq!(
            resolve_drag_origin(
                &[t1.clone(), t2.clone()],
                &[t1.clone(), t2.clone()],
                Origin::Library,
            ),
            Origin::Library
        );
        assert_eq!(
            resolve_drag_origin(
                &[t1.clone(), t2.clone()],
                &[t1.clone(), t2],
                Origin::Inspector,
            ),
            Origin::Inspector
        );
        let types = attached_types_for_filter(
            &attached,
            &TagFilter::parse("status"),
            |_| 0,
        );
        assert_eq!(
            types,
            vec![TypeEntry {
                tag_type: TagType::from("status"),
                match_kind: TypeMatch::Exact,
            }]
        );
    }

    #[test]
    fn random_mode_rolls_and_clears_distinct_seeds() {
        let mut st = SideModeState::default();
        assert_eq!(st.random_seed, None);
        assert!(!st.clear_random());

        let s1 = st.roll_random();
        assert_ne!(s1, 0);
        assert_eq!(st.random_seed, Some(s1));

        let s2 = st.roll_random();
        assert_ne!(s2, 0);
        assert_ne!(s2, s1);
        assert_eq!(st.random_seed, Some(s2));

        assert!(st.clear_random());
        assert_eq!(st.random_seed, None);
        assert!(!st.clear_random());

        let s3 = st.roll_random();
        assert_ne!(s3, 0);
        assert_ne!(s3, s2);
    }
}

mod side_tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use relm4::gtk;
    use relm4::gtk::glib;
    use relm4::gtk::prelude::*;
    use ttfm::types::ItemId;
    use ttfm::{TagType, TypedTag};

    use super::super::finder::{should_clear_finder_focus, GhostEntry};
    use super::super::mode_model::{
        attached_max_chips_height, attached_toggle_label,
        attached_types_for_filter, can_attach_wanted, chip_range,
        click_mode_visual, cut_type_label, effective_click_mode,
        filter_heading_text, finder_pin_visual, next_click_mode,
        resolve_drag_origin, selected_tags_heading, selected_types_heading,
        sort_attached_tags_for_filter, type_chip_text,
    };
    use super::super::rubberband::{is_interactive_target, widget_rect};
    use super::super::{
        tag_chip_classes, type_chip_classes, ClickMode, ClickMods, Side,
        SideTab,
    };
    use crate::app::{
        ChipTarget, Msg, QueryApplyMode, SingleChip, StageShelf, Staged,
    };
    use crate::domain::db::{Db, TagFilter, TypeEntry, TypeMatch};
    use crate::domain::prefs::ClickModePrefs;
    use crate::domain::tags::parse_tag;
    use crate::kit::dnd::Origin;
    use crate::kit::overlay::Panel;
    use crate::kit::UiShell;
    use crate::query_bar::{
        analyze_query_chips, ChipQueryRole, QueryFunc, STAR_QUERY,
    };

    use super::super::modes::modifier_state_after_key;

    struct TestCtx {
        tx: crate::kit::Tx,
        db: Rc<Db>,
        panel: Panel,
    }
    impl TestCtx {
        fn shell(&self) -> UiShell {
            UiShell {
                tx: self.tx.clone(),
                panel: self.panel.clone(),
            }
        }
    }
    fn test_ctx_with_rx() -> (TestCtx, relm4::Receiver<Msg>) {
        let db = Db::shared_samples();
        let (tx, rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let ctx = TestCtx {
            tx,
            db,
            panel: Panel::new(&overlay),
        };
        (ctx, rx)
    }

    fn test_ctx() -> TestCtx {
        test_ctx_with_rx().0
    }

    fn run_show_inspector_keeps_tab_and_toggles_frames() {
        let ctx = test_ctx();
        let side = Side::new(&ctx.shell(), ctx.db.clone(), ctx.db.clone());
        assert_eq!(side.tab(), SideTab::Grouped);
        assert!(!side.selected_tag_box.is_visible());

        let tags = vec![(parse_tag("project:selector").unwrap(), 1)];
        side.show_inspector(1, tags.clone(), 1);
        assert_eq!(side.tab(), SideTab::Grouped);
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

    async fn collect_msgs(
        rx: relm4::Receiver<Msg>,
        seen: Rc<RefCell<Vec<Msg>>>,
    ) {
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
        glib::MainContext::default()
            .spawn_local(collect_msgs(rx, seen.clone()));
        let side = Side::new(&ctx.shell(), ctx.db.clone(), ctx.db.clone());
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
        let side = Side::new(&ctx.shell(), ctx.db.clone(), ctx.db.clone());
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
        let side = Side::new(&ctx.shell(), ctx.db.clone(), ctx.db.clone());
        let stage = crate::stage::StagePane::new(&ctx.shell());
        let mut shelf = StageShelf::default();
        shelf
            .push_explicit(Staged::Items(vec![
                crate::stage::StagedItem::new(
                    ItemId::Stored(1),
                    "one.rs".into(),
                    false,
                ),
                crate::stage::StagedItem::new(
                    ItemId::Stored(2),
                    "two.rs".into(),
                    false,
                ),
            ]))
            .unwrap();
        shelf.sync_selected_tags(vec![parse_tag("status:todo").unwrap()]);
        stage.show(&shelf);

        let first = stage
            .chips_box()
            .first_child()
            .and_downcast::<gtk::Button>()
            .unwrap();
        let second =
            first.next_sibling().and_downcast::<gtk::Button>().unwrap();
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

        assert!(!stage.is_expanded());
        stage.toggle_expanded();
        assert!(stage.is_expanded());
        stage.set_search_text("status");
        stage.toggle_expanded();
        assert!(!stage.is_expanded());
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
        let rank = |ty: &TagType| match ty.as_str() {
            "name" => 10,
            "filename" => 2,
            "project" => 1,
            _ => 0,
        };
        assert_eq!(
            attached_types_for_filter(&tags, &TagFilter::default(), rank),
            vec![
                TypeEntry {
                    tag_type: TagType::from("name"),
                    match_kind: TypeMatch::Direct,
                },
                TypeEntry {
                    tag_type: TagType::from("filename"),
                    match_kind: TypeMatch::Direct,
                },
                TypeEntry {
                    tag_type: TagType::from("project"),
                    match_kind: TypeMatch::Direct,
                },
                TypeEntry {
                    tag_type: TagType::from("status"),
                    match_kind: TypeMatch::Direct,
                },
                TypeEntry {
                    tag_type: TagType::from("todo_list"),
                    match_kind: TypeMatch::Direct,
                },
            ]
        );
        assert_eq!(
            attached_types_for_filter(&tags, &TagFilter::parse("todo"), rank,),
            vec![
                TypeEntry {
                    tag_type: TagType::from("todo_list"),
                    match_kind: TypeMatch::Direct,
                },
                TypeEntry {
                    tag_type: TagType::from("name"),
                    match_kind: TypeMatch::Indirect,
                },
                TypeEntry {
                    tag_type: TagType::from("status"),
                    match_kind: TypeMatch::Indirect,
                },
            ]
        );
        assert_eq!(
            attached_types_for_filter(&tags, &TagFilter::parse("name"), rank,),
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
        assert!(attached_types_for_filter(&[], &TagFilter::default(), rank)
            .is_empty());
    }

    #[test]
    fn type_chip_text_uses_trailing_colon() {
        assert_eq!(type_chip_text(&TagType::from("album")), "album:");
        assert_eq!(type_chip_text(&TagType::from("size")), "size:");
        assert_eq!(type_chip_text(&TagType::from("item_id")), "item_id:");
    }

    #[test]
    fn sort_attached_tags_for_filter_places_exact_first_and_ranks_desc() {
        let extra = parse_tag("status:todo_extra").unwrap();
        let proj = parse_tag("project:alpha").unwrap();
        let exact = parse_tag("status:todo").unwrap();
        let sys = parse_tag("file_id:abc").unwrap();
        let mut items = vec![
            (sys.clone(), 1),
            (extra.clone(), 1),
            (proj.clone(), 2),
            (exact.clone(), 1),
        ];
        let tag_rank = |t: &TypedTag| match t.to_string().as_str() {
            "project:alpha" => Some(5),
            "status:todo" => Some(-20),
            "status:todo_extra" => Some(-20),
            _ => None,
        };
        sort_attached_tags_for_filter(
            &mut items,
            &TagFilter::new("status", "todo"),
            tag_rank,
        );
        assert_eq!(
            items,
            vec![
                (exact.clone(), 1),
                (proj.clone(), 2),
                (extra.clone(), 1),
                (sys.clone(), 1)
            ]
        );
        sort_attached_tags_for_filter(
            &mut items,
            &TagFilter::default(),
            tag_rank,
        );
        assert_eq!(items, vec![(proj, 2), (exact, 1), (extra, 1), (sys, 1)]);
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
            resolve_drag_origin(
                &[a.clone(), b.clone()],
                &both,
                Origin::Library
            ),
            Origin::Library
        );
        assert_eq!(
            resolve_drag_origin(&[a, b], &both, Origin::Inspector),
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
        assert_eq!(
            selected_types_heading(2, 4, 4, false),
            "対象: 2 件・4 Type"
        );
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
            filter_heading_text(
                "status:todo",
                &TagFilter::parse("status:todo")
            ),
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
            let side = Side::new(&ctx.shell(), ctx.db.clone(), ctx.db.clone());
            assert!(side.selected_tag_section.is_expanded());
            assert_eq!(
                side.selected_tag_section.widget_name(),
                "selected-tags-expander"
            );
            assert_eq!(side.selected_tag_heading.text(), "");
            assert!(
                crate::inspector::tests::side_tests::find_optional_by_name(
                    &side.inspector,
                    "system-tags-expander"
                )
                .is_none()
            );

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
            cut_type_label(&[
                TagType::from("status"),
                TagType::from("project")
            ]),
            "status: (+1)"
        );
    }

    #[test]
    fn side_cut_types_add_deduplicates_keeps_finder_and_removes_on_consume() {
        crate::on_gtk_thread(|| {
            let ctx = test_ctx();
            let side = Side::new(&ctx.shell(), ctx.db.clone(), ctx.db.clone());
            assert!(!side.cut_type_box.is_visible());
            side.finder.input.set_value("existing", false);

            let id1 =
                side.add_cut_types(vec![TagType::from("status")]).unwrap();
            assert_eq!(side.tab(), SideTab::Grouped);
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
            assert_eq!(
                entry.entry.placeholder_text().as_deref(),
                Some("status")
            );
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
            let side = Side::new(&ctx.shell(), ctx.db.clone(), ctx.db.clone());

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
            let side = Side::new(&ctx.shell(), ctx.db.clone(), ctx.db.clone());
            let input = &side.finder.input.entry;
            let text_child = input
                .first_child()
                .expect("gtk::Entry has internal Text child");

            assert!(!should_clear_finder_focus(
                Some(input.upcast_ref()),
                input
            ));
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
            use crate::kit::dnd::{set_active_drag, Payload};

            let ctx = test_ctx();
            let side = Side::new(&ctx.shell(), ctx.db.clone(), ctx.db.clone());
            let toggle = side.modes.type_toggle();
            let stack = toggle
                .child()
                .and_downcast::<gtk::Stack>()
                .expect("type toggle must contain Stack");
            assert_eq!(stack.visible_child_name().as_deref(), Some("grouped"));
            assert!(!toggle.has_css_class("side-type-scissors"));
            for name in ["grouped", "types", "tags"] {
                let img = stack
                    .child_by_name(name)
                    .and_downcast::<gtk::Image>()
                    .unwrap_or_else(|| panic!("{name} must be Image"));
                assert_eq!(img.pixel_size(), 22);
            }

            set_active_drag(Some(Payload::Tag(
                parse_tag("status:todo").unwrap(),
                Origin::Library,
            )));
            assert_eq!(stack.visible_child_name().as_deref(), Some("scissors"));
            assert!(toggle.has_css_class("side-type-scissors"));

            set_active_drag(None);
            assert_eq!(stack.visible_child_name().as_deref(), Some("grouped"));
            assert!(!toggle.has_css_class("side-type-scissors"));

            toggle.emit_clicked();
            assert_eq!(side.tab(), SideTab::Types);
            assert_eq!(stack.visible_child_name().as_deref(), Some("types"));
            toggle.emit_clicked();
            assert_eq!(side.tab(), SideTab::Tags);
            assert_eq!(stack.visible_child_name().as_deref(), Some("tags"));
            toggle.emit_clicked();
            assert_eq!(side.tab(), SideTab::Grouped);
            assert_eq!(stack.visible_child_name().as_deref(), Some("grouped"));

            side.apply_finder_filter("todo");
            side.show_types_tab();
            assert_eq!(stack.visible_child_name().as_deref(), Some("types"));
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
                        || b.icon_name().as_deref()
                            == Some("user-trash-symbolic")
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
            let side = Side::new(&ctx.shell(), ctx.db.clone(), ctx.db.clone());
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
            assert_eq!(
                base.icon_name().as_deref(),
                Some("user-trash-symbolic")
            );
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
            let stage = crate::stage::StagePane::new(&ctx.shell());
            assert!(!has_trash_btn(stage.root.upcast_ref()));

            side.set_trash_active(true);
            assert!(side.trash.has_css_class("trash-active"));
            side.set_trash_active(false);
            assert!(!side.trash.has_css_class("trash-active"));

            side.trash.emit_clicked();
            let msgs = drain_msgs(&seen);
            assert!(matches!(msgs.as_slice(), [Msg::ToggleTrash]), "{msgs:?}");
        });
    }

    #[test]
    fn trash_button_updates_classes_and_forbidden_icon_on_drag() {
        use crate::kit::dnd::{set_active_drag, set_focus_active, Payload};
        use ttfm::types::ItemId;

        crate::on_gtk_thread(|| {
            let ctx = test_ctx();
            let side = Side::new(&ctx.shell(), ctx.db.clone(), ctx.db.clone());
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
            let lib_tag = Payload::Tag(
                parse_tag("status:todo").unwrap(),
                Origin::Library,
            );
            let lib_type =
                Payload::Type(TagType::from("status"), Origin::Library);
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
            let ins_tag = Payload::Tag(
                parse_tag("status:todo").unwrap(),
                Origin::Inspector,
            );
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
        use crate::kit::dnd::is_drag_blocked;

        crate::on_gtk_thread(|| {
            let ctx = test_ctx();
            let side = Side::new(&ctx.shell(), ctx.db.clone(), ctx.db.clone());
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
            side.type_ctrl.handle_chip_click(
                TagType::from("status"),
                ClickMods::default(),
            );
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
            let side = Side::new(&ctx.shell(), ctx.db.clone(), ctx.db.clone());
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
            let ctx = TestCtx {
                tx,
                db,
                panel: panel.clone(),
            };
            let seen = Rc::new(RefCell::new(Vec::new()));
            glib::MainContext::default()
                .spawn_local(collect_msgs(rx, seen.clone()));

            let side = Side::new(&ctx.shell(), ctx.db.clone(), ctx.db.clone());
            overlay.set_child(Some(&side.inspector));
            let _win = crate::test_window(420, 620, &overlay);
            side.show_inspector(0, Vec::new(), 1);

            let mode_btn =
                find_widget_by_name(&side.inspector, "side-click-mode")
                    .downcast::<gtk::Button>()
                    .unwrap();
            let func_btn =
                find_widget_by_name(&side.inspector, "side-func-mode")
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

            let nest_name =
                find_widget_by_name(&overlay, "click-mode-name-nest")
                    .downcast::<gtk::Button>()
                    .unwrap();
            nest_name.emit_clicked();
            assert!(!panel.is_open());
            assert_eq!(mode_btn.label().as_deref(), Some("&:"));
            assert_eq!(side.tab(), SideTab::Types);

            side.open_click_mode_menu_for_test();
            let diff_cycle =
                find_widget_by_name(&overlay, "click-mode-cycle-diff")
                    .downcast::<gtk::CheckButton>()
                    .unwrap();
            let or_cycle = find_widget_by_name(&overlay, "click-mode-cycle-or")
                .downcast::<gtk::CheckButton>()
                .unwrap();
            let and_cycle =
                find_widget_by_name(&overlay, "click-mode-cycle-and")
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
            assert_eq!(side.tab(), SideTab::Grouped);
            side.set_modifier_keys_for_test(false, true);
            assert_eq!(mode_btn.label().as_deref(), Some("&:"));
            assert_eq!(side.tab(), SideTab::Types);
            side.set_modifier_keys_for_test(false, false);
            crate::assert_replace_mode_icon(&mode_btn);
            assert_eq!(side.tab(), SideTab::Grouped);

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
                side.type_ctrl.chips.borrow()[0].label.label().to_string();
            assert!(first_type_lbl.starts_with("μ("), "{first_type_lbl}");

            side.add_cut_operand("sum(size:)".to_string());
            assert!(side.cut_type_box.is_visible());
            side.consume_func_oneshot();
            assert_eq!(side.current_func(), QueryFunc::Id);
            assert_eq!(side.tab(), SideTab::Grouped);
        });
    }

    #[test]
    fn and_diff_nest_chip_click_emits_remove_msgs() {
        crate::on_gtk_thread(|| {
            let (ctx, rx) = test_ctx_with_rx();
            let seen = Rc::new(RefCell::new(Vec::new()));
            glib::MainContext::default()
                .spawn_local(collect_msgs(rx, seen.clone()));
            let side = Side::new(&ctx.shell(), ctx.db.clone(), ctx.db.clone());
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

            let mode_btn =
                find_widget_by_name(&side.inspector, "side-click-mode")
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

            side.sync_query_chips(&analyze_query_chips(
                "project: -: extension:",
            ));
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
            let side = Side::new(&ctx.shell(), ctx.db.clone(), ctx.db.clone());
            side.show_inspector(0, Vec::new(), 1);

            let func_btn =
                find_widget_by_name(&side.inspector, "side-func-mode")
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
            use crate::kit::dnd::{set_active_drag, Origin, Payload};

            let ctx = test_ctx();
            let side = Side::new(&ctx.shell(), ctx.db.clone(), ctx.db.clone());
            let func_btn =
                find_widget_by_name(&side.inspector, "side-func-mode")
                    .downcast::<gtk::Button>()
                    .unwrap();
            let tag = Payload::Tag(
                parse_tag("status:todo").unwrap(),
                Origin::Library,
            );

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
            let side = Side::new(&ctx.shell(), ctx.db.clone(), ctx.db.clone());
            side.apply_click_mode_prefs(ClickModePrefs {
                alt: ClickMode::Nest,
                ..ClickModePrefs::default()
            });
            side.modes.set_modifiers(false, true);
            let toggle = side.modes.type_toggle();
            assert!(toggle.has_css_class("side-type-active"));

            toggle.emit_clicked();
            assert!(toggle.has_css_class("side-type-active"));
            assert_eq!(side.tab(), SideTab::Types);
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
        assert_eq!(
            tag_chip_classes(&meta, true),
            ("tag-chip-forbidden", false)
        );
    }

    #[test]
    fn type_chip_classes_match_tag_list_color_tiers() {
        use ttfm::types::SType;

        assert_eq!(
            type_chip_classes(&TagType::from("project")),
            ("tag-chip", false)
        );
        for editable_sys in [
            SType::Name,
            SType::Rank,
            SType::Mtime,
            SType::Path,
            SType::Filename,
            SType::Extension,
            SType::Parentdir,
        ] {
            assert_eq!(
                type_chip_classes(&TagType::Base(editable_sys)),
                ("tag-chip", true),
                "{editable_sys:?}"
            );
        }
        for readonly_sys in [
            SType::Size,
            SType::ItemKind,
            SType::ItemId,
            SType::Itemfile,
            SType::Origin,
            SType::Definition,
            SType::TypedTag,
            SType::Type,
            SType::Label,
        ] {
            assert_eq!(
                type_chip_classes(&TagType::Base(readonly_sys)),
                ("tag-chip-forbidden", false),
                "{readonly_sys:?}"
            );
        }
    }

    #[test]
    fn grouped_view_type_chips_use_tag_list_color_tiers_and_types_mode_stays_plain(
    ) {
        crate::on_gtk_thread(|| {
            let (ctx, _rx) = test_ctx_with_rx();
            let side = Side::new(&ctx.shell(), ctx.db.clone(), ctx.db.clone());
            side.show_inspector(0, Vec::new(), 1);

            let proj = find_widget_by_name(
                &side.grouped_frames,
                "side-group-type-project",
            );
            assert!(proj.has_css_class("tag-chip"));
            assert!(!proj.has_css_class("tag-chip-unremovable"));
            assert!(!proj.has_css_class("tag-chip-forbidden"));

            let name = find_widget_by_name(
                &side.grouped_types_flow,
                "side-group-type-name",
            );
            assert!(name.has_css_class("tag-chip"));
            assert!(name.has_css_class("tag-chip-unremovable"));
            assert!(!name.has_css_class("tag-chip-forbidden"));

            side.apply_finder_filter("size");
            let size = find_optional_by_name(
                &side.grouped_frames,
                "side-group-type-size",
            )
            .or_else(|| {
                find_optional_by_name(
                    &side.grouped_types_flow,
                    "side-group-type-size",
                )
            })
            .expect("size group chip must be visible under filter");
            assert!(size.has_css_class("tag-chip-forbidden"));
            assert!(!size.has_css_class("tag-chip"));
            assert!(size.has_css_class("tag-chip-exact"));

            side.apply_finder_filter("status");
            let status = find_optional_by_name(
                &side.grouped_frames,
                "side-group-type-status",
            )
            .or_else(|| {
                find_optional_by_name(
                    &side.grouped_types_flow,
                    "side-group-type-status",
                )
            })
            .expect("status group chip must be visible under filter");
            assert!(status.has_css_class("tag-chip"));
            assert!(status.has_css_class("tag-chip-exact"));

            // Indirect match (only tags under the type match the filter).
            side.apply_finder_filter("selector");
            let indirect = find_optional_by_name(
                &side.grouped_frames,
                "side-group-type-project",
            )
            .or_else(|| {
                find_optional_by_name(
                    &side.grouped_types_flow,
                    "side-group-type-project",
                )
            })
            .expect("project group chip must appear as indirect match");
            assert!(indirect.has_css_class("tag-chip-indirect"));

            // Types-only mode intentionally stays uniform (.tag-chip only).
            side.apply_finder_filter("");
            side.show_types_tab();
            let plain_types: Vec<_> = side
                .type_ctrl
                .chips
                .borrow()
                .iter()
                .map(|c| c.widget.clone())
                .collect();
            assert!(!plain_types.is_empty());
            for chip in plain_types {
                assert!(chip.has_css_class("tag-chip"));
                assert!(!chip.has_css_class("tag-chip-unremovable"));
                assert!(!chip.has_css_class("tag-chip-forbidden"));
            }
        });
    }

    #[test]
    fn show_inspector_reuses_library_chips_across_focus_changes_for_tags_and_types(
    ) {
        crate::on_gtk_thread(|| {
            let ctx = test_ctx();
            let side = Side::new(&ctx.shell(), ctx.db.clone(), ctx.db.clone());
            side.show_inspector(0, Vec::new(), 1);

            let initial_tags = side.visible_library_tag_order_for_test();
            assert!(initial_tags.len() >= 2, "{initial_tags:?}");
            let tag_a = parse_tag("project:selector").unwrap();
            assert!(initial_tags.contains(&tag_a), "{initial_tags:?}");
            let tag_survivor = initial_tags
                .iter()
                .find(|t| **t != tag_a)
                .expect("survivor tag")
                .clone();
            let tag_a_ptr =
                side.library_chip_widget_ptr_for_test(&tag_a).unwrap();
            let survivor_ptr = side
                .library_chip_widget_ptr_for_test(&tag_survivor)
                .unwrap();
            let initial_count = initial_tags.len();

            side.show_inspector(1, vec![(tag_a.clone(), 1)], 1);
            let focused_tags = side.visible_library_tag_order_for_test();
            assert!(side
                .visible_attached_tag_order_for_test()
                .contains(&tag_a));
            assert!(focused_tags.contains(&tag_a), "{focused_tags:?}");
            assert_eq!(focused_tags.len(), initial_count);
            assert_eq!(
                side.library_chip_widget_ptr_for_test(&tag_survivor),
                Some(survivor_ptr)
            );
            assert_eq!(
                side.library_chip_widget_ptr_for_test(&tag_a),
                Some(tag_a_ptr)
            );

            side.show_inspector(0, Vec::new(), 1);
            let restored_tags = side.visible_library_tag_order_for_test();
            assert_eq!(
                &restored_tags[..initial_tags.len()],
                initial_tags.as_slice(),
                "restored tags must keep original order"
            );
            assert_eq!(
                side.library_chip_widget_ptr_for_test(&tag_a),
                Some(tag_a_ptr)
            );
            assert_eq!(
                side.library_chip_widget_ptr_for_test(&tag_survivor),
                Some(survivor_ptr)
            );

            // Flat Tags mode also keeps and reuses chips across focus changes.
            side.show_tags_tab();
            side.show_inspector(0, Vec::new(), 1);
            let flat_tags = side.visible_library_tag_order_for_test();
            let flat_target = flat_tags.first().expect("tag exists").clone();
            let flat_ptr =
                side.library_chip_widget_ptr_for_test(&flat_target).unwrap();
            side.show_inspector(1, vec![(flat_target.clone(), 1)], 1);
            assert!(side
                .visible_library_tag_order_for_test()
                .contains(&flat_target));
            assert_eq!(
                side.library_chip_widget_ptr_for_test(&flat_target),
                Some(flat_ptr)
            );
            side.show_inspector(0, Vec::new(), 1);
            assert!(side
                .visible_library_tag_order_for_test()
                .contains(&flat_target));
            assert_eq!(
                side.library_chip_widget_ptr_for_test(&flat_target),
                Some(flat_ptr)
            );

            // Type tab: library type chips stay visible and are reused.
            side.show_types_tab();
            side.show_inspector(0, Vec::new(), 1);
            let initial_types: Vec<TagType> = side
                .tags
                .type_chips
                .borrow()
                .iter()
                .filter(|e| e.widget.get_visible())
                .map(|e| e.tag_type.clone())
                .collect();
            let type_a = TagType::from("project");
            assert!(initial_types.contains(&type_a), "{initial_types:?}");
            let type_survivor = initial_types
                .iter()
                .find(|t| **t != type_a)
                .expect("survivor type")
                .clone();
            let type_a_ptr =
                side.library_type_chip_widget_ptr_for_test(&type_a).unwrap();
            let type_survivor_ptr = side
                .library_type_chip_widget_ptr_for_test(&type_survivor)
                .unwrap();

            side.show_inspector(1, vec![(tag_a, 1)], 1);
            let focused_types: Vec<TagType> = side
                .tags
                .type_chips
                .borrow()
                .iter()
                .filter(|e| e.widget.get_visible())
                .map(|e| e.tag_type.clone())
                .collect();
            assert!(focused_types.contains(&type_a), "{focused_types:?}");
            assert_eq!(
                side.library_type_chip_widget_ptr_for_test(&type_survivor),
                Some(type_survivor_ptr)
            );
            assert_eq!(
                side.library_type_chip_widget_ptr_for_test(&type_a),
                Some(type_a_ptr)
            );

            side.show_inspector(0, Vec::new(), 1);
            let restored_types: Vec<TagType> = side
                .tags
                .type_chips
                .borrow()
                .iter()
                .filter(|e| e.widget.get_visible())
                .map(|e| e.tag_type.clone())
                .collect();
            assert_eq!(
                &restored_types[..initial_types.len()],
                &initial_types[..]
            );
            assert_eq!(
                side.library_type_chip_widget_ptr_for_test(&type_a),
                Some(type_a_ptr)
            );
            assert_eq!(
                side.library_type_chip_widget_ptr_for_test(&type_survivor),
                Some(type_survivor_ptr)
            );
        });
    }

    fn find_optional_by_name(
        root: &impl IsA<gtk::Widget>,
        name: &str,
    ) -> Option<gtk::Widget> {
        let mut stack = vec![root.clone().upcast::<gtk::Widget>()];
        while let Some(w) = stack.pop() {
            if w.widget_name() == name {
                return Some(w);
            }
            let mut child = w.first_child();
            while let Some(c) = child {
                child = c.next_sibling();
                stack.push(c);
            }
        }
        None
    }

    #[test]
    fn grouped_mode_expands_top_three_toggles_persists_and_loads_more() {
        crate::on_gtk_thread(|| {
            let db = Rc::new(Db::with_samples().unwrap());
            for i in 0..10 {
                let label = format!("p{i:02}");
                db.create_tag(&TypedTag::new("project", label.as_str()))
                    .unwrap();
            }
            let (tx, rx) = relm4::channel::<Msg>();
            let overlay = gtk::Overlay::new();
            let panel = Panel::new(&overlay);
            let shell = UiShell {
                tx,
                panel: panel.clone(),
            };
            let seen = Rc::new(RefCell::new(Vec::new()));
            glib::MainContext::default()
                .spawn_local(collect_msgs(rx, seen.clone()));
            let side = Side::new(&shell, db.clone(), db.clone());
            side.show_inspector(0, Vec::new(), 1);

            assert_eq!(side.tab(), SideTab::Grouped);
            assert!(find_optional_by_name(
                &side.inspector,
                "system-tags-expander"
            )
            .is_none());
            for top in ["album", "project", "status"] {
                let frame = find_widget_by_name(
                    &side.grouped_frames,
                    &format!("side-type-group-{top}"),
                );
                assert!(frame.has_css_class("side-type-group-frame"));
            }
            let proj_frame = find_widget_by_name(
                &side.grouped_frames,
                "side-type-group-project",
            );
            let more_btn = find_widget_by_name(
                &proj_frame,
                "side-type-group-more-project",
            )
            .downcast::<gtk::Button>()
            .unwrap();
            assert_eq!(
                more_btn.icon_name().as_deref(),
                Some("go-down-symbolic")
            );
            assert!(more_btn.is_visible());
            let before_count = side
                .grouped_tag_chips
                .borrow()
                .iter()
                .filter(|c| c.tag.tag_type() == TagType::from("project"))
                .count();
            assert_eq!(before_count, 8);
            more_btn.emit_clicked();
            let after_count = side
                .grouped_tag_chips
                .borrow()
                .iter()
                .filter(|c| c.tag.tag_type() == TagType::from("project"))
                .count();
            assert!(after_count > before_count);
            assert!(!more_btn.is_visible());

            // Label-only display inside frame; full tooltip preserved.
            let sel_entry = side
                .grouped_tag_chips
                .borrow()
                .iter()
                .find(|c| c.tag == parse_tag("project:selector").unwrap())
                .cloned()
                .unwrap();
            assert_eq!(sel_entry.base_display, "selector");
            assert_eq!(sel_entry.base_tooltip, "project:selector");

            // Expand 4th+ type (`name`) into a 4th dashed frame.
            let name_chip = find_widget_by_name(
                &side.grouped_types_flow,
                "side-group-type-name",
            );
            let rel_click = name_chip
                .observe_controllers()
                .into_iter()
                .filter_map(|o| o.ok().and_downcast::<gtk::GestureClick>())
                .find(|g| g.button() == gtk::gdk::BUTTON_PRIMARY)
                .unwrap();
            drain_msgs(&seen);
            rel_click
                .emit_by_name::<()>("released", &[&1i32, &4.0f64, &4.0f64]);
            let (exp, col) = drain_msgs(&seen)
                .into_iter()
                .find_map(|m| match m {
                    Msg::SetSideTypeOverrides(e, c) => Some((e, c)),
                    _ => None,
                })
                .expect("clicking collapsed type emits SetSideTypeOverrides");
            assert_eq!(exp, vec!["name"]);
            assert!(col.is_empty());
            side.apply_type_overrides(&exp, &col);
            assert!(find_optional_by_name(
                &side.grouped_frames,
                "side-type-group-name"
            )
            .is_some());

            // Collapse default top type (`album`) below the frames.
            let album_chip = find_widget_by_name(
                &side.grouped_frames,
                "side-group-type-album",
            );
            let rel_album = album_chip
                .observe_controllers()
                .into_iter()
                .filter_map(|o| o.ok().and_downcast::<gtk::GestureClick>())
                .find(|g| g.button() == gtk::gdk::BUTTON_PRIMARY)
                .unwrap();
            drain_msgs(&seen);
            rel_album
                .emit_by_name::<()>("released", &[&1i32, &4.0f64, &4.0f64]);
            let (exp2, col2) = drain_msgs(&seen)
                .into_iter()
                .find_map(|m| match m {
                    Msg::SetSideTypeOverrides(e, c) => Some((e, c)),
                    _ => None,
                })
                .expect("clicking expanded type emits SetSideTypeOverrides");
            assert_eq!(exp2, vec!["name"]);
            assert_eq!(col2, vec!["album"]);
            side.apply_type_overrides(&exp2, &col2);
            assert!(find_optional_by_name(
                &side.grouped_frames,
                "side-type-group-album"
            )
            .is_none());
            assert!(find_optional_by_name(
                &side.grouped_types_flow,
                "side-group-type-album"
            )
            .is_some());

            // Right-clicking side-type-toggle opens 3-mode menu.
            let toggle = side.modes.type_toggle();
            let right = toggle
                .observe_controllers()
                .into_iter()
                .filter_map(|o| o.ok().and_downcast::<gtk::GestureClick>())
                .find(|g| g.button() == gtk::gdk::BUTTON_SECONDARY)
                .expect("secondary click gesture on side-type-toggle");
            right.emit_by_name::<()>("pressed", &[&1i32, &4.0f64, &4.0f64]);
            assert!(panel.is_open());
            let menu = find_widget_by_name(&overlay, "view-mode-menu");
            assert!(find_optional_by_name(&menu, "view-mode-item-grouped")
                .is_some());
            assert!(
                find_optional_by_name(&menu, "view-mode-item-types").is_some()
            );
            let tags_item = find_widget_by_name(&menu, "view-mode-item-tags")
                .downcast::<gtk::Button>()
                .unwrap();
            tags_item.emit_clicked();
            assert!(!panel.is_open());
            assert_eq!(side.tab(), SideTab::Tags);
        });
    }

    #[test]
    fn group_type_drag_operand_formats_wildcard_with_func() {
        let proj = TagType::from("project");
        assert_eq!(
            super::super::library::group_type_drag_operand(
                &proj,
                QueryFunc::Id
            ),
            ("project:*".to_string(), "project:*".to_string())
        );
        assert_eq!(
            super::super::library::group_type_drag_operand(
                &proj,
                QueryFunc::Count
            ),
            ("n(project:*)".to_string(), "count(project:*)".to_string())
        );
    }

    #[test]
    fn random_button_left_click_rerolls_and_right_click_resets() {
        crate::on_gtk_thread(|| {
            let (ctx, rx) = test_ctx_with_rx();
            let seen = Rc::new(RefCell::new(Vec::new()));
            glib::MainContext::default()
                .spawn_local(collect_msgs(rx, seen.clone()));
            let side = Side::new(&ctx.shell(), ctx.db.clone(), ctx.db.clone());
            let btn =
                find_widget_by_name(&side.inspector, "side-random-button")
                    .downcast::<gtk::Button>()
                    .unwrap();

            assert_eq!(side.random_seed_for_test(), None);
            assert!(!btn.has_css_class("random-mode-active"));

            drain_msgs(&seen);
            btn.emit_clicked();
            let s1 = side
                .random_seed_for_test()
                .expect("first click activates random");
            assert!(btn.has_css_class("random-mode-active"));
            assert!(drain_msgs(&seen)
                .iter()
                .any(|m| matches!(m, Msg::Refresh)));

            btn.emit_clicked();
            let s2 = side
                .random_seed_for_test()
                .expect("second click rerolls random");
            assert_ne!(s2, s1);
            assert!(btn.has_css_class("random-mode-active"));
            assert!(drain_msgs(&seen)
                .iter()
                .any(|m| matches!(m, Msg::Refresh)));

            let ctrls = btn.observe_controllers();
            let right = (0..ctrls.n_items())
                .filter_map(|i| ctrls.item(i))
                .filter_map(|o| o.downcast::<gtk::GestureClick>().ok())
                .find(|g| g.button() == gtk::gdk::BUTTON_SECONDARY)
                .expect("secondary click gesture must exist");
            right.emit_by_name::<()>("pressed", &[&1i32, &4.0f64, &4.0f64]);
            assert_eq!(side.random_seed_for_test(), None);
            assert!(!btn.has_css_class("random-mode-active"));
            assert!(drain_msgs(&seen)
                .iter()
                .any(|m| matches!(m, Msg::Refresh)));

            right.emit_by_name::<()>("pressed", &[&1i32, &4.0f64, &4.0f64]);
            assert_eq!(side.random_seed_for_test(), None);
            assert!(drain_msgs(&seen).is_empty());
        });
    }
}

#[cfg(test)]
mod tag_editor_tests {
    use relm4::gtk::gdk;

    use super::super::tag_editor::{
        extract_label_candidate, filter_type_candidates,
        inline_entry_pixel_width, is_shift_tab_key,
    };

    #[test]
    fn shift_tab_detection_handles_iso_left_tab_and_shifted_tab() {
        assert!(is_shift_tab_key(
            gdk::Key::ISO_Left_Tab,
            gdk::ModifierType::empty()
        ));
        assert!(is_shift_tab_key(
            gdk::Key::ISO_Left_Tab,
            gdk::ModifierType::SHIFT_MASK
        ));
        assert!(is_shift_tab_key(
            gdk::Key::Tab,
            gdk::ModifierType::SHIFT_MASK
        ));
        assert!(!is_shift_tab_key(gdk::Key::Tab, gdk::ModifierType::empty()));
    }

    #[test]
    fn type_candidate_filtering_excludes_non_replaceable_and_tags() {
        let raw = vec![
            "project:".to_string(),
            "status:".to_string(),
            "status:todo".to_string(),
            "size:".to_string(),
            "item_id:".to_string(),
            "itemfile:".to_string(),
            "name:".to_string(),
            "project:".to_string(),
        ];
        assert_eq!(
            filter_type_candidates(&raw),
            vec!["project", "status", "name"]
        );
    }

    #[test]
    fn label_candidate_extraction_strips_prefix_and_quotes() {
        assert_eq!(
            extract_label_candidate("status:todo", "status").as_deref(),
            Some("todo")
        );
        assert_eq!(
            extract_label_candidate("project:\"two words\"", "project")
                .as_deref(),
            Some("two words")
        );
        assert_eq!(extract_label_candidate("status:", "status"), None);
    }

    #[test]
    fn inline_entry_pixel_width_clamps_to_text_bounds() {
        assert_eq!(inline_entry_pixel_width(0), 18);
        assert_eq!(inline_entry_pixel_width(40), 50);
        assert_eq!(inline_entry_pixel_width(300), 220);
    }

    #[test]
    fn tag_inline_editor_has_no_strong_reference_cycle() {
        use std::rc::Rc;

        use relm4::gtk;
        use relm4::gtk::prelude::*;

        use super::super::tag_editor::TagInlineEditor;
        use crate::app::Msg;
        use crate::domain::db::Db;
        use crate::domain::tags::parse_tag;
        use crate::kit::dnd::Origin;
        use crate::kit::overlay::Panel;
        use crate::kit::UiShell;

        crate::on_gtk_thread(|| {
            let db = Db::shared_samples();
            let (tx, _rx) = relm4::channel::<Msg>();
            let overlay = gtk::Overlay::new();
            let panel = Panel::new(&overlay);
            let shell = UiShell {
                tx,
                panel: panel.clone(),
            };
            let tag = parse_tag("project:selector").unwrap();
            let editor = TagInlineEditor::new(
                &shell,
                db.clone(),
                tag,
                Origin::Library,
                false,
                Rc::new(|| {}),
            );
            let weak_root = editor.root.downgrade();
            let weak_panel = panel.downgrade();
            let weak_overlay = overlay.downgrade();
            drop(editor);
            drop(shell);
            drop(panel);
            drop(overlay);
            assert!(
                weak_root.upgrade().is_none(),
                "TagInlineEditor must not retain strong reference cycles"
            );
            assert!(
                weak_panel.upgrade().is_none(),
                "Panel must not be retained by uncancelled TagInlineEditor"
            );
            assert!(
                weak_overlay.upgrade().is_none(),
                "Overlay must not be retained by uncancelled TagInlineEditor"
            );
        });
    }

    #[test]
    fn grouped_toggle_skips_type_reload_and_load_more_preserves_frames() {
        use std::cell::Cell;
        use std::rc::Rc;

        use relm4::gtk;
        use relm4::gtk::prelude::*;

        use super::super::{Side, TagList};
        use crate::app::Msg;
        use crate::domain::db::{Db, Page, TagCursor, TagFilter, TypeEntry};
        use crate::domain::{QueryCompleter, TagCatalog};
        use crate::kit::overlay::Panel;
        use crate::kit::UiShell;

        struct CountingCatalog {
            inner: Rc<Db>,
            type_page_calls: Cell<usize>,
        }

        impl TagCatalog for CountingCatalog {
            fn all_type_names(&self) -> Vec<String> {
                self.inner.all_type_names()
            }
            fn tag_rank(&self, tag: &ttfm::TypedTag) -> Option<i64> {
                self.inner.tag_rank(tag)
            }
            fn type_rank(&self, kind: &ttfm::TagType) -> i64 {
                self.inner.type_rank(kind)
            }
            fn knows_tag(&self, tag: &ttfm::TypedTag) -> bool {
                self.inner.knows_tag(tag)
            }
            fn knows_type(&self, kind: &ttfm::TagType) -> bool {
                self.inner.knows_type(kind)
            }
            fn all_type_entry_page_with_seed(
                &self,
                filter: &TagFilter,
                from: TagCursor,
                random_seed: Option<u64>,
            ) -> Page<TypeEntry> {
                self.type_page_calls.set(self.type_page_calls.get() + 1);
                self.inner.all_type_entry_page_with_seed(
                    filter,
                    from,
                    random_seed,
                )
            }
            fn all_tag_page_with_seed(
                &self,
                filter: &TagFilter,
                from: TagCursor,
                random_seed: Option<u64>,
            ) -> Page<ttfm::TypedTag> {
                self.inner.all_tag_page_with_seed(filter, from, random_seed)
            }
            fn tags_for_type_page_with_seed(
                &self,
                tag_type: &ttfm::TagType,
                filter: &TagFilter,
                offset: usize,
                limit: usize,
                random_seed: Option<u64>,
            ) -> Page<ttfm::TypedTag> {
                self.inner.tags_for_type_page_with_seed(
                    tag_type,
                    filter,
                    offset,
                    limit,
                    random_seed,
                )
            }
        }

        let db = Db::with_samples().unwrap();
        for i in 0..25 {
            let ty = ttfm::TagType::from(format!("extra_ty_{i:02}").as_str());
            db.create_type(&ty).unwrap();
        }
        crate::on_gtk_thread(move || {
            let db = Rc::new(db);
            let cat = Rc::new(CountingCatalog {
                inner: db.clone(),
                type_page_calls: Cell::new(0),
            });
            let comp: Rc<dyn QueryCompleter> = db;
            let (tx, _rx) = relm4::channel::<Msg>();
            let overlay = gtk::Overlay::new();
            let shell = UiShell {
                tx,
                panel: Panel::new(&overlay),
            };
            let side = Side::new(&shell, cat.clone(), comp);
            side.show_inspector(0, Vec::new(), 0);
            assert_eq!(cat.type_page_calls.get(), 1);

            let first_frame_before = side.grouped_frames.first_child().unwrap();
            side.apply_type_overrides(&[], &["status".to_string()]);
            assert_eq!(
                cat.type_page_calls.get(),
                1,
                "toggling an already-loaded Type must not reload type page"
            );

            let first_frame_mid = side.grouped_frames.first_child().unwrap();
            side.load_more(TagList::User);
            assert_eq!(cat.type_page_calls.get(), 2);
            let first_frame_after = side.grouped_frames.first_child().unwrap();
            assert_eq!(
                first_frame_after, first_frame_mid,
                "load_more in Grouped mode must preserve existing frames"
            );
            assert_ne!(first_frame_after, first_frame_before);
        });
    }

    #[test]
    fn ensure_type_group_expanded_opens_collapsed_type_without_closing_others()
    {
        use super::super::mode_model::ensure_type_group_expanded;

        // Already expanded via default_top -> no-op.
        assert_eq!(
            ensure_type_group_expanded(
                "status",
                true,
                &["custom".to_string()],
                &["project".to_string()],
            ),
            None
        );
        // Default-top type that was manually collapsed -> remove from collapsed.
        assert_eq!(
            ensure_type_group_expanded(
                "status",
                true,
                &["custom".to_string()],
                &["project".to_string(), "status".to_string()],
            ),
            Some((vec!["custom".to_string()], vec!["project".to_string()]))
        );
        // Non-top collapsed type -> add to expanded, preserving others.
        assert_eq!(
            ensure_type_group_expanded(
                "genre",
                false,
                &["custom".to_string()],
                &["project".to_string()],
            ),
            Some((
                vec!["custom".to_string(), "genre".to_string()],
                vec!["project".to_string()],
            ))
        );
        // Non-top already manually expanded -> no-op.
        assert_eq!(
            ensure_type_group_expanded(
                "genre",
                false,
                &["custom".to_string(), "genre".to_string()],
                &["project".to_string()],
            ),
            None
        );
    }
}
