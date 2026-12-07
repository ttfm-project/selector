use crate::model::pane_layout::{
    allocate_for_focus, allocate_rows, allocate_with_split, clamp_scroll,
    drag_directions, drag_split, reveal_offset, separator_peaks,
    DragDirections, PaneAllocation, PaneArea, PaneDemand, PaneSplit, PeakInput,
    PeakState, SplitHandle,
};

#[test]
fn reveal_offset_scrolls_only_as_far_as_needed() {
    assert_eq!(reveal_offset(4, 3, 5), 4);
    assert_eq!(reveal_offset(4, 3, 6), 4);
    assert_eq!(reveal_offset(4, 3, 2), 2);
    assert_eq!(reveal_offset(0, 3, 7), 5);
    assert_eq!(reveal_offset(0, 0, 7), 0);
}

fn demand(pinned: usize, fav: usize, history: usize) -> PaneDemand {
    PaneDemand {
        pinned,
        fav,
        history,
    }
}

fn alloc(
    pinned_rows: usize,
    fav_rows: usize,
    history_rows: usize,
) -> PaneAllocation {
    PaneAllocation {
        pinned_rows,
        fav_rows,
        history_rows,
    }
}

#[test]
fn default_allocation_gives_extra_space_to_history_and_shrinks_by_priority() {
    assert_eq!(allocate_rows(40, demand(5, 10, 20)), alloc(5, 10, 25));
    assert_eq!(allocate_rows(30, demand(5, 10, 20)), alloc(5, 10, 15));
    assert_eq!(allocate_rows(29, demand(5, 10, 20)), alloc(5, 10, 14));
    assert_eq!(allocate_rows(20, demand(6, 10, 20)), alloc(6, 10, 4));
    assert_eq!(allocate_rows(19, demand(6, 10, 20)), alloc(6, 10, 3));
    assert_eq!(allocate_rows(20, demand(0, 10, 20)), alloc(0, 10, 10));
    assert_eq!(allocate_rows(40, demand(0, 3, 20)), alloc(0, 3, 37));
    assert_eq!(allocate_rows(40, demand(0, 0, 20)), alloc(0, 1, 39));
    assert_eq!(allocate_rows(15, demand(6, 10, 20)), alloc(6, 6, 3));
    assert_eq!(allocate_rows(10, demand(8, 5, 20)), alloc(6, 1, 3));
    assert_eq!(allocate_rows(10, demand(3, 5, 20)), alloc(3, 4, 3));
    assert_eq!(allocate_rows(10, demand(8, 5, 2)), alloc(7, 1, 2));
    assert_eq!(allocate_rows(3, demand(8, 5, 20)), alloc(1, 1, 1));
    assert_eq!(allocate_rows(0, demand(8, 5, 20)), alloc(0, 1, 1));
}

#[test]
fn custom_split_respects_targets_and_clamps_on_small_budget_or_demand() {
    let needs = demand(8, 8, 12);
    assert!(!PaneSplit::default().is_custom());
    assert_eq!(
        allocate_with_split(20, needs, PaneSplit::default()),
        allocate_rows(20, needs)
    );

    let split = PaneSplit {
        pinned_rows: Some(4),
        fav_rows: Some(6),
    };
    assert!(split.is_custom());
    assert_eq!(allocate_with_split(20, needs, split), alloc(4, 6, 10));
    assert_eq!(allocate_with_split(8, needs, split), alloc(4, 3, 1));
    assert_eq!(allocate_with_split(4, needs, split), alloc(2, 1, 1));
    assert_eq!(
        allocate_with_split(12, demand(0, 8, 12), split),
        alloc(0, 6, 6)
    );
    assert_eq!(
        allocate_with_split(12, demand(8, 2, 12), split),
        alloc(4, 2, 6)
    );
}

#[test]
fn drag_split_moves_middle_and_bottom_boundaries_within_bounds() {
    let needs = demand(8, 5, 12);
    let start = alloc(4, 3, 8);

    let mid_down = drag_split(start, 15, needs, SplitHandle::Middle, 2);
    assert_eq!(allocate_with_split(15, needs, mid_down), alloc(6, 1, 8));

    let mid_push = drag_split(start, 15, needs, SplitHandle::Middle, 4);
    assert_eq!(allocate_with_split(15, needs, mid_push), alloc(8, 1, 6));

    let mid_up = drag_split(start, 15, needs, SplitHandle::Middle, -3);
    assert_eq!(allocate_with_split(15, needs, mid_up), alloc(1, 5, 9));

    let empty_pin = alloc(0, 5, 10);
    let mid_noop =
        drag_split(empty_pin, 15, demand(0, 8, 12), SplitHandle::Middle, 2);
    assert_eq!(
        allocate_with_split(15, demand(0, 8, 12), mid_noop),
        empty_pin
    );

    let bot_down = drag_split(start, 15, needs, SplitHandle::Bottom, 5);
    assert_eq!(allocate_with_split(15, needs, bot_down), alloc(4, 5, 6));

    let bot_up = drag_split(start, 15, needs, SplitHandle::Bottom, -2);
    assert_eq!(allocate_with_split(15, needs, bot_up), alloc(4, 1, 10));

    let bot_push = drag_split(start, 15, needs, SplitHandle::Bottom, -4);
    assert_eq!(allocate_with_split(15, needs, bot_push), alloc(2, 1, 12));
}

fn dirs(up: bool, down: bool) -> DragDirections {
    DragDirections { up, down }
}

#[test]
fn drag_directions_reports_movable_vertical_sides() {
    let needs = demand(8, 5, 12);
    let mid_both =
        drag_directions(alloc(4, 3, 8), 15, needs, SplitHandle::Middle);
    assert_eq!(mid_both, dirs(true, true));
    let mid_down =
        drag_directions(alloc(1, 6, 8), 15, needs, SplitHandle::Middle);
    assert_eq!(mid_down, dirs(false, true));
    let mid_up =
        drag_directions(alloc(8, 1, 6), 15, needs, SplitHandle::Middle);
    assert_eq!(mid_up, dirs(true, false));
    let mid_empty = drag_directions(
        alloc(0, 5, 10),
        15,
        demand(0, 8, 12),
        SplitHandle::Middle,
    );
    assert_eq!(mid_empty, dirs(false, false));
    let mid_one = drag_directions(
        alloc(1, 5, 9),
        15,
        demand(1, 8, 12),
        SplitHandle::Middle,
    );
    assert_eq!(mid_one, dirs(false, false));
    let mid_tiny = drag_directions(
        alloc(0, 1, 1),
        2,
        demand(3, 5, 10),
        SplitHandle::Middle,
    );
    assert_eq!(mid_tiny, dirs(false, false));

    let bot_both =
        drag_directions(alloc(4, 3, 8), 15, needs, SplitHandle::Bottom);
    assert_eq!(bot_both, dirs(true, true));
    let bot_up_fav =
        drag_directions(alloc(4, 5, 6), 15, needs, SplitHandle::Bottom);
    assert_eq!(bot_up_fav, dirs(true, false));
    let bot_up_hist =
        drag_directions(alloc(4, 3, 1), 8, needs, SplitHandle::Bottom);
    assert_eq!(bot_up_hist, dirs(true, false));
    let bot_down =
        drag_directions(alloc(1, 1, 13), 15, needs, SplitHandle::Bottom);
    assert_eq!(bot_down, dirs(false, true));
    let bot_push_pin = drag_directions(
        alloc(3, 1, 6),
        10,
        demand(3, 5, 10),
        SplitHandle::Bottom,
    );
    assert_eq!(bot_push_pin, dirs(true, true));
    let bot_fixed = drag_directions(
        alloc(0, 1, 9),
        10,
        demand(0, 1, 12),
        SplitHandle::Bottom,
    );
    assert_eq!(bot_fixed, dirs(false, false));
}

#[test]
fn focus_allocation_expands_from_split_up_to_demand() {
    let split = PaneSplit {
        pinned_rows: Some(4),
        fav_rows: Some(5),
    };
    let needs = demand(15, 20, 20);
    let base = allocate_with_split(15, needs, split);
    assert_eq!(base, alloc(4, 5, 6));
    assert_eq!(allocate_for_focus(15, needs, split, None), base);

    let pin = allocate_for_focus(15, needs, split, Some(PaneArea::Pinned));
    assert_eq!(pin, alloc(13, 1, 1));

    let fav = allocate_for_focus(15, needs, split, Some(PaneArea::Favorites));
    assert_eq!(fav, alloc(1, 13, 1));

    let hist = allocate_for_focus(15, needs, split, Some(PaneArea::History));
    assert_eq!(hist, alloc(1, 1, 13));

    let fits = demand(2, 3, 4);
    let fits_base = allocate_rows(20, fits);
    for area in [PaneArea::Pinned, PaneArea::Favorites, PaneArea::History] {
        let next =
            allocate_for_focus(20, fits, PaneSplit::default(), Some(area));
        assert_eq!(next, fits_base);
    }

    let no_pin = demand(0, 8, 12);
    let no_pin_base = allocate_rows(10, no_pin);
    let pinned_try = allocate_for_focus(
        10,
        no_pin,
        PaneSplit::default(),
        Some(PaneArea::Pinned),
    );
    assert_eq!(pinned_try, no_pin_base);
    assert_eq!(pinned_try.pinned_rows, 0);
}

#[test]
fn separator_peaks_reflect_hidden_rows_including_history() {
    let none = PeakInput {
        pinned_offset: 0,
        pinned_shown: 3,
        pinned_total: 3,
        fav_offset: 0,
        fav_shown: 5,
        fav_total: 5,
        history_scroll: 0,
        history_shown: 4,
        history_total: 4,
        history_has_older: false,
    };
    assert_eq!(separator_peaks(none), PeakState::default());

    let mid = PeakInput {
        pinned_offset: 0,
        pinned_shown: 3,
        pinned_total: 6,
        fav_offset: 2,
        fav_shown: 5,
        fav_total: 10,
        history_scroll: 1,
        history_shown: 4,
        history_total: 10,
        history_has_older: false,
    };
    let expected = PeakState {
        pinned_above: false,
        pinned_below: true,
        fav_above: true,
        fav_below: true,
        history_above: true,
        history_below: true,
    };
    assert_eq!(separator_peaks(mid), expected);

    let disk = PeakInput {
        pinned_offset: 3,
        pinned_shown: 3,
        pinned_total: 6,
        fav_offset: 5,
        fav_shown: 5,
        fav_total: 10,
        history_scroll: 6,
        history_shown: 4,
        history_total: 10,
        history_has_older: true,
    };
    let peaks = separator_peaks(disk);
    assert!(peaks.pinned_above && !peaks.pinned_below);
    assert!(peaks.fav_above && !peaks.fav_below);
    assert!(peaks.history_above && peaks.history_below);

    let at_end = PeakInput {
        history_has_older: false,
        ..disk
    };
    assert!(!separator_peaks(at_end).history_below);

    assert_eq!(clamp_scroll(9, 3, 6), 3);
    assert_eq!(clamp_scroll(2, 3, 6), 2);
    assert_eq!(clamp_scroll(4, 5, 3), 0);
}
