use ttfm::TagType;

use super::{
    attached_max_chips_height, attached_toggle_label,
    attached_types_for_filter, can_attach_wanted, chip_range,
    click_mode_visual, cut_type_label, cut_type_tooltip, effective_click_mode,
    filter_heading_text, finder_pin_visual, next_click_mode,
    resolve_drag_origin, selected_tags_heading, selected_types_heading,
    sort_attached_tags_for_filter, type_chip_text, ClickMods, FocusModeEffect,
    SideModeState, TypeToggleEffect,
};
use crate::model::db::{TagFilter, TypeEntry, TypeMatch};
use crate::model::dnd::Origin;
use crate::model::query::QueryFunc;
use crate::model::tags::parse_tag;
use crate::model::ui_prefs::{ClickMode, ClickModePrefs};

#[test]
fn side_mode_state_tracks_forced_type_reset_and_clear_button() {
    let mut mode = SideModeState::default();
    assert!(!mode.forced_type());
    assert!(!mode.is_type_mode());

    mode.set_click_base(ClickMode::Nest);
    assert!(mode.forced_type());
    assert!(mode.is_type_mode());

    assert!(mode.set_func(QueryFunc::Sum));
    assert!(mode.forced_type());

    // Turning off type toggle resets forced click/func modes.
    assert_eq!(
        mode.toggle_type_manual(false),
        TypeToggleEffect {
            type_changed: true,
            click_reset: true,
            func_reset: true,
        }
    );
    assert_eq!(mode.click_base, ClickMode::Replace);
    assert_eq!(mode.func, QueryFunc::Id);
    assert!(!mode.forced_type());
    assert!(!mode.is_type_mode());

    // Manual type toggle activates and deactivates type mode cleanly.
    assert_eq!(
        mode.toggle_type_manual(true),
        TypeToggleEffect {
            type_changed: true,
            click_reset: false,
            func_reset: false,
        }
    );
    assert!(mode.is_type_mode());
    assert_eq!(mode.toggle_type_manual(true), TypeToggleEffect::default());
    assert_eq!(
        mode.toggle_type_manual(false),
        TypeToggleEffect {
            type_changed: true,
            click_reset: false,
            func_reset: false,
        }
    );
    assert!(!mode.is_type_mode());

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
    assert_eq!(mode.clear_button_state(true, false), (true, "選択をクリア"));

    assert!(mode.set_preview_readonly(true));
    assert!(!mode.set_preview_readonly(true));
    assert_eq!(mode.clear_button_state(true, true), (false, "選択をクリア"));

    assert!(mode.set_preview_readonly(false));
    assert_eq!(
        mode.set_focus_active(false),
        Some(FocusModeEffect { func_reset: false })
    );
    assert_eq!(
        mode.clear_button_state(false, true),
        (true, "クエリと選択をクリア")
    );

    // Turning manual type off while Alt forces Nest keeps Type mode active.
    mode.apply_prefs(ClickModePrefs {
        alt: ClickMode::Nest,
        ..ClickModePrefs::default()
    });
    mode.set_modifiers(false, true);
    assert!(mode.is_type_mode());
    let off_effect = mode.toggle_type_manual(false);
    assert!(!off_effect.type_changed);
    assert!(mode.is_type_mode());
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
    );
    assert_eq!(attached[0].0, t1);
    assert!(!can_attach_wanted("status:todo", &attached, 1));
    assert!(can_attach_wanted("status:done", &attached, 1));
    assert_eq!(
        resolve_drag_origin(
            &[t1.clone(), t2.clone()],
            &[t1.clone(), t2],
            Origin::Library,
        ),
        Origin::Inspector
    );
    let types =
        attached_types_for_filter(&attached, &TagFilter::parse("status"));
    assert_eq!(
        types,
        vec![TypeEntry {
            tag_type: TagType::from("status"),
            match_kind: TypeMatch::Exact,
        }]
    );
}

#[test]
fn random_mode_toggles_and_rerolls_distinct_seeds() {
    let mut st = SideModeState::default();
    assert_eq!(st.random_seed, None);
    assert_eq!(st.reroll_random(), None);

    let s1 = st.toggle_random().expect("first toggle enables random");
    assert_ne!(s1, 0);
    assert_eq!(st.random_seed, Some(s1));

    let s2 = st.reroll_random().expect("reroll keeps random active");
    assert_ne!(s2, 0);
    assert_ne!(s2, s1);
    assert_eq!(st.random_seed, Some(s2));

    assert_eq!(st.toggle_random(), None);
    assert_eq!(st.random_seed, None);
    assert_eq!(st.reroll_random(), None);

    let s3 = st.toggle_random().expect("second enable generates seed");
    assert_ne!(s3, 0);
    assert_ne!(s3, s2);
}
