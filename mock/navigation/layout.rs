use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaneArea {
    Pinned,
    Favorites,
    History,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitHandle {
    Middle,
    Bottom,
}

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize,
)]
pub struct PaneSplit {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned_rows: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fav_rows: Option<usize>,
}

impl PaneSplit {
    pub fn is_custom(self) -> bool {
        self.pinned_rows.is_some() || self.fav_rows.is_some()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PaneDemand {
    pub pinned: usize,
    pub fav: usize,
    pub history: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PaneAllocation {
    pub pinned_rows: usize,
    pub fav_rows: usize,
    pub history_rows: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PeakInput {
    pub pinned_offset: usize,
    pub pinned_shown: usize,
    pub pinned_total: usize,
    pub fav_offset: usize,
    pub fav_shown: usize,
    pub fav_total: usize,
    pub history_scroll: usize,
    pub history_shown: usize,
    pub history_total: usize,
    pub history_has_older: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PeakState {
    pub pinned_above: bool,
    pub pinned_below: bool,
    pub fav_above: bool,
    pub fav_below: bool,
    pub history_above: bool,
    pub history_below: bool,
}

pub fn allocate_rows(budget: usize, demand: PaneDemand) -> PaneAllocation {
    let p_min = usize::from(demand.pinned > 0);
    let f_min = 1usize;
    let fav_want = demand.fav.max(1);
    let max_hist_floor = budget.saturating_sub(p_min + f_min).max(1);
    let hist_floor = demand.history.clamp(1, 3).min(max_hist_floor);
    let available = budget.saturating_sub(demand.pinned + fav_want);
    let history_rows = available.max(hist_floor);
    let left = budget.saturating_sub(demand.pinned + history_rows);
    let fav_rows = left.clamp(1, fav_want);
    let left = budget.saturating_sub(fav_rows + history_rows);
    PaneAllocation {
        pinned_rows: demand.pinned.min(left),
        fav_rows,
        history_rows,
    }
}

fn take(value: &mut usize, min: usize, need: usize) -> usize {
    let spare = value.saturating_sub(min);
    let taken = spare.min(need);
    *value -= taken;
    taken
}

fn take_pair(
    first: &mut usize,
    first_min: usize,
    second: &mut usize,
    second_min: usize,
    need: usize,
) -> usize {
    let got = take(first, first_min, need);
    got + take(second, second_min, need - got)
}

pub fn allocate_with_split(
    budget: usize,
    demand: PaneDemand,
    split: PaneSplit,
) -> PaneAllocation {
    if !split.is_custom() {
        return allocate_rows(budget, demand);
    }
    let p_min = usize::from(demand.pinned > 0);
    if budget < p_min + 2 {
        return allocate_rows(budget, demand);
    }
    let base = allocate_rows(budget, demand);
    let fav_want = demand.fav.max(1);
    let mut p = split.pinned_rows.unwrap_or(base.pinned_rows);
    p = p.clamp(p_min, demand.pinned);
    let mut f = split.fav_rows.unwrap_or(base.fav_rows).clamp(1, fav_want);
    let mut excess = (p + f).saturating_sub(budget - 1);
    excess -= take(&mut f, 1, excess);
    let _ = take(&mut p, p_min, excess);
    PaneAllocation {
        pinned_rows: p,
        fav_rows: f,
        history_rows: budget - p - f,
    }
}

fn drag_middle(
    mut p: usize,
    mut f: usize,
    mut h: usize,
    demand: PaneDemand,
    delta_rows: isize,
) -> (usize, usize) {
    let p_min = usize::from(demand.pinned > 0);
    let fav_want = demand.fav.max(1);
    if delta_rows >= 0 {
        let delta = delta_rows as usize;
        let need = delta.min(demand.pinned.saturating_sub(p));
        let got = take_pair(&mut f, 1, &mut h, 1, need);
        return (p + got, f);
    }
    let freed = take(&mut p, p_min, delta_rows.unsigned_abs());
    let to_fav = freed.min(fav_want.saturating_sub(f));
    (p, f + to_fav)
}

fn drag_bottom(
    mut p: usize,
    mut f: usize,
    mut h: usize,
    demand: PaneDemand,
    delta_rows: isize,
) -> (usize, usize) {
    let p_min = usize::from(demand.pinned > 0);
    let fav_want = demand.fav.max(1);
    if delta_rows >= 0 {
        let need = (delta_rows as usize).min(fav_want.saturating_sub(f));
        let got = take(&mut h, 1, need);
        return (p, f + got);
    }
    let _ = take_pair(&mut f, 1, &mut p, p_min, delta_rows.unsigned_abs());
    (p, f)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DragDirections {
    pub up: bool,
    pub down: bool,
}

fn normalized_alloc(
    alloc: PaneAllocation,
    budget: usize,
    demand: PaneDemand,
) -> PaneAllocation {
    let split = PaneSplit {
        pinned_rows: Some(alloc.pinned_rows),
        fav_rows: Some(alloc.fav_rows),
    };
    allocate_with_split(budget, demand, split)
}

fn can_drag_step(
    base: PaneAllocation,
    budget: usize,
    demand: PaneDemand,
    handle: SplitHandle,
    delta_rows: isize,
) -> bool {
    let next = drag_split(base, budget, demand, handle, delta_rows);
    allocate_with_split(budget, demand, next) != base
}

pub fn drag_directions(
    alloc: PaneAllocation,
    budget: usize,
    demand: PaneDemand,
    handle: SplitHandle,
) -> DragDirections {
    if handle == SplitHandle::Middle && demand.pinned == 0 {
        return DragDirections::default();
    }
    let base = normalized_alloc(alloc, budget, demand);
    DragDirections {
        up: can_drag_step(base, budget, demand, handle, -1),
        down: can_drag_step(base, budget, demand, handle, 1),
    }
}

pub fn drag_split(
    start: PaneAllocation,
    budget: usize,
    demand: PaneDemand,
    handle: SplitHandle,
    delta_rows: isize,
) -> PaneSplit {
    let base = allocate_with_split(
        budget,
        demand,
        PaneSplit {
            pinned_rows: Some(start.pinned_rows),
            fav_rows: Some(start.fav_rows),
        },
    );
    let (p, f) = match handle {
        SplitHandle::Middle => drag_middle(
            base.pinned_rows,
            base.fav_rows,
            base.history_rows,
            demand,
            delta_rows,
        ),
        SplitHandle::Bottom => drag_bottom(
            base.pinned_rows,
            base.fav_rows,
            base.history_rows,
            demand,
            delta_rows,
        ),
    };
    PaneSplit {
        pinned_rows: Some(p),
        fav_rows: Some(f),
    }
}

pub fn allocate_for_focus(
    budget: usize,
    demand: PaneDemand,
    split: PaneSplit,
    focus: Option<PaneArea>,
) -> PaneAllocation {
    let mut base = allocate_with_split(budget, demand, split);
    let Some(area) = focus else {
        return base;
    };
    let p_min = usize::from(demand.pinned > 0);
    if budget < p_min + 2 {
        return base;
    }
    let fav_want = demand.fav.max(1);
    let hist_want = demand.history.max(1);
    match area {
        PaneArea::Pinned if demand.pinned > 0 => {
            let need = demand
                .pinned
                .min(budget - 2)
                .saturating_sub(base.pinned_rows);
            let got = take_pair(
                &mut base.history_rows,
                1,
                &mut base.fav_rows,
                1,
                need,
            );
            base.pinned_rows += got;
        }
        PaneArea::Pinned => {}
        PaneArea::Favorites => {
            let need = fav_want
                .min(budget - p_min - 1)
                .saturating_sub(base.fav_rows);
            let got = take_pair(
                &mut base.history_rows,
                1,
                &mut base.pinned_rows,
                p_min,
                need,
            );
            base.fav_rows += got;
        }
        PaneArea::History => {
            let target = hist_want.min(budget - p_min - 1);
            let need = target.saturating_sub(base.history_rows);
            let got = take_pair(
                &mut base.fav_rows,
                1,
                &mut base.pinned_rows,
                p_min,
                need,
            );
            base.history_rows += got;
        }
    }
    base
}

pub fn clamp_scroll(offset: usize, shown: usize, total: usize) -> usize {
    offset.min(total.saturating_sub(shown))
}

pub fn reveal_offset(offset: usize, shown: usize, index: usize) -> usize {
    if shown == 0 || (offset..offset + shown).contains(&index) {
        return offset;
    }
    if index < offset {
        return index;
    }
    index + 1 - shown
}

pub fn separator_peaks(input: PeakInput) -> PeakState {
    let history_end = input.history_scroll + input.history_shown;
    let history_more =
        history_end < input.history_total || input.history_has_older;
    PeakState {
        pinned_above: input.pinned_offset > 0,
        pinned_below: input.pinned_offset + input.pinned_shown
            < input.pinned_total,
        fav_above: input.fav_offset > 0,
        fav_below: input.fav_offset + input.fav_shown < input.fav_total,
        history_above: input.history_scroll > 0,
        history_below: history_more,
    }
}
