use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use ttfm::{TagType, TypedTag};

use crate::domain::db::{TagFilter, TypeEntry, TypeMatch};
use crate::domain::dnd::Origin;
use crate::domain::prefs::{ClickMode, ClickModePrefs};
use crate::domain::tags::definable_tag;
use crate::query_bar::QueryFunc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClickMods {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TypeToggleEffect {
    pub type_changed: bool,
    pub click_reset: bool,
    pub func_reset: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FocusModeEffect {
    pub func_reset: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SideViewMode {
    #[default]
    Grouped,
    Types,
    Tags,
}

impl SideViewMode {
    pub const ALL: [Self; 3] = [Self::Grouped, Self::Types, Self::Tags];

    pub fn next(self) -> Self {
        match self {
            Self::Grouped => Self::Types,
            Self::Types => Self::Tags,
            Self::Tags => Self::Grouped,
        }
    }

    pub fn menu_label(self) -> &'static str {
        match self {
            Self::Grouped => "グループ表示 (上位 Type 展開)",
            Self::Types => "Type のみ",
            Self::Tags => "タグのみ",
        }
    }
}

pub const DEFAULT_EXPANDED_TYPE_COUNT: usize = 3;
pub const GROUP_TAG_INITIAL_LIMIT: usize = 8;

/// Pure state machine for the right-pane Type/ClickMode/FuncMode controls.
#[derive(Clone, Debug, Default)]
pub struct SideModeState {
    pub manual_view_mode: SideViewMode,
    pub click_base: ClickMode,
    pub ctrl_held: bool,
    pub alt_held: bool,
    pub prefs: ClickModePrefs,
    pub func: QueryFunc,
    pub focus_active: bool,
    pub preview_readonly: bool,
    pub random_seed: Option<u64>,
}

static SEED_COUNTER: AtomicU64 = AtomicU64::new(1);

fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

pub fn next_random_seed(prev: Option<u64>) -> u64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64);
    let seq = SEED_COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut candidate = splitmix64(nanos ^ seq.wrapping_mul(0x9e37_79b9));
    if candidate == 0 {
        candidate = 1;
    }
    if Some(candidate) == prev {
        candidate = splitmix64(candidate ^ 1).max(1);
    }
    candidate
}

impl SideModeState {
    pub fn effective_click_mode(&self, mods: ClickMods) -> ClickMode {
        effective_click_mode(
            self.click_base,
            self.focus_active,
            mods.ctrl,
            mods.alt,
            &self.prefs,
        )
    }

    pub fn effective_click_mode_current(&self) -> ClickMode {
        effective_click_mode(
            self.click_base,
            self.focus_active,
            self.ctrl_held,
            self.alt_held,
            &self.prefs,
        )
    }

    pub fn forced_type(&self) -> bool {
        if self.focus_active {
            return false;
        }
        let eff = effective_click_mode(
            self.click_base,
            false,
            self.ctrl_held,
            self.alt_held,
            &self.prefs,
        );
        eff.requires_type() || self.func.requires_type()
    }

    pub fn effective_view_mode(&self) -> SideViewMode {
        if self.forced_type() {
            SideViewMode::Types
        } else {
            self.manual_view_mode
        }
    }

    #[cfg(test)]
    pub fn is_type_mode(&self) -> bool {
        self.effective_view_mode() == SideViewMode::Types
    }

    /// Apply an explicit view-mode choice; resets forced modes when leaving Types.
    pub fn set_view_mode_manual(
        &mut self,
        mode: SideViewMode,
    ) -> TypeToggleEffect {
        let prev = self.effective_view_mode();
        let mut effect = TypeToggleEffect::default();
        if mode != SideViewMode::Types && self.forced_type() {
            if self.click_base.requires_type() {
                self.click_base = ClickMode::Replace;
                effect.click_reset = true;
            }
            if self.func.requires_type() {
                self.func = QueryFunc::Id;
                effect.func_reset = true;
            }
        }
        self.manual_view_mode = mode;
        effect.type_changed = prev != self.effective_view_mode();
        effect
    }

    pub fn cycle_view_mode(&mut self) -> TypeToggleEffect {
        let next = self.effective_view_mode().next();
        self.set_view_mode_manual(next)
    }

    pub fn set_click_base(&mut self, mode: ClickMode) {
        self.click_base = mode;
    }

    pub fn apply_prefs(&mut self, prefs: ClickModePrefs) {
        self.prefs = prefs.normalized();
    }

    pub fn set_modifiers(&mut self, ctrl: bool, alt: bool) {
        self.ctrl_held = ctrl;
        self.alt_held = alt;
    }

    pub fn set_func(&mut self, func: QueryFunc) -> bool {
        if self.func == func {
            return false;
        }
        self.func = func;
        true
    }

    pub fn consume_func_oneshot(&mut self) -> bool {
        if self.func == QueryFunc::Id {
            return false;
        }
        self.set_func(QueryFunc::Id)
    }

    pub fn set_preview_readonly(&mut self, readonly: bool) -> bool {
        if self.preview_readonly == readonly {
            return false;
        }
        self.preview_readonly = readonly;
        true
    }

    pub fn set_focus_active(
        &mut self,
        focused: bool,
    ) -> Option<FocusModeEffect> {
        if self.focus_active == focused {
            return None;
        }
        self.click_base = ClickMode::Replace;
        self.focus_active = focused;
        let func_reset = focused && self.consume_func_oneshot();
        Some(FocusModeEffect { func_reset })
    }

    pub fn roll_random(&mut self) -> u64 {
        let next = next_random_seed(self.random_seed);
        self.random_seed = Some(next);
        next
    }

    pub fn clear_random(&mut self) -> bool {
        self.random_seed.take().is_some()
    }

    pub fn clear_button_state(
        &self,
        has_selection: bool,
        has_query_chips: bool,
    ) -> (bool, &'static str) {
        let sensitive = if self.focus_active {
            !self.preview_readonly && has_selection
        } else {
            !self.preview_readonly && has_query_chips
        };
        let tip = if self.focus_active {
            "選択をクリア"
        } else {
            "クエリと選択をクリア"
        };
        (sensitive, tip)
    }
}

pub fn next_click_mode(
    current: ClickMode,
    focused: bool,
    cycle: &[ClickMode],
) -> ClickMode {
    if focused {
        return match current {
            ClickMode::Replace => ClickMode::Or,
            _ => ClickMode::Replace,
        };
    }
    if cycle.is_empty() {
        return ClickMode::Replace;
    }
    match cycle.iter().position(|mode| *mode == current) {
        Some(idx) => cycle[(idx + 1) % cycle.len()],
        None => cycle[0],
    }
}

pub fn effective_click_mode(
    base: ClickMode,
    focused: bool,
    ctrl: bool,
    alt: bool,
    prefs: &ClickModePrefs,
) -> ClickMode {
    if focused {
        if ctrl {
            return ClickMode::Or;
        }
        return match base {
            ClickMode::Or => ClickMode::Or,
            _ => ClickMode::Replace,
        };
    }
    if ctrl {
        prefs.ctrl
    } else if alt {
        prefs.alt
    } else {
        base
    }
}

pub fn click_mode_visual(
    mode: ClickMode,
    focused: bool,
) -> (&'static str, Option<&'static str>, &'static str) {
    match (mode, focused) {
        (ClickMode::Or, true) => (
            "|",
            Some("click-mode-or"),
            "クリック動作: 複数選択 (| / Ctrlで切替 / 右クリックで設定)",
        ),
        (ClickMode::Or, false) => (
            "|",
            Some("click-mode-or"),
            "クリック動作: OR 追加 (| / 右クリックで設定)",
        ),
        (ClickMode::And, false) => (
            "&",
            Some("click-mode-and"),
            "クリック動作: AND 追加 (& / 右クリックで設定)",
        ),
        (ClickMode::Diff, false) => (
            "-",
            Some("click-mode-diff"),
            "クリック動作: 差集合 (- / -:) (右クリックで設定)",
        ),
        (ClickMode::Nest, false) => (
            "&:",
            Some("click-mode-nest"),
            "クリック動作: ネスト (&: / Type専用 / 右クリックで設定)",
        ),
        (
            ClickMode::Replace
            | ClickMode::And
            | ClickMode::Diff
            | ClickMode::Nest,
            true,
        ) => (".", None, "クリック動作: 単一選択 (. / クリックで切替)"),
        (ClickMode::Replace, false) => {
            ("🡔", None, "クリック動作: 置換 (🡔 / 右クリックで設定)")
        }
    }
}

pub fn click_mode_key(mode: ClickMode) -> &'static str {
    match mode {
        ClickMode::Replace => "replace",
        ClickMode::Or => "or",
        ClickMode::And => "and",
        ClickMode::Diff => "diff",
        ClickMode::Nest => "nest",
    }
}

pub fn click_mode_menu_label(mode: ClickMode) -> &'static str {
    match mode {
        ClickMode::Replace => "🡔 置換",
        ClickMode::Or => "| OR",
        ClickMode::And => "& AND",
        ClickMode::Diff => "- 差集合",
        ClickMode::Nest => "&: ネスト",
    }
}

pub fn func_key(func: QueryFunc) -> &'static str {
    match func {
        QueryFunc::Id => "id",
        QueryFunc::Count => "count",
        QueryFunc::Sum => "sum",
        QueryFunc::Avg => "avg",
        QueryFunc::Max => "max",
        QueryFunc::Min => "min",
        QueryFunc::Eval => "q",
        QueryFunc::Paren => "paren",
    }
}

pub fn chip_range<T: Clone + PartialEq>(
    ordered: &[T],
    anchor: Option<&T>,
    target: &T,
) -> Vec<T> {
    let Some(target_idx) = ordered.iter().position(|item| item == target)
    else {
        return vec![target.clone()];
    };
    let Some(anchor_idx) =
        anchor.and_then(|a| ordered.iter().position(|item| item == a))
    else {
        return vec![target.clone()];
    };
    let (lo, hi) = (anchor_idx.min(target_idx), anchor_idx.max(target_idx));
    ordered[lo..=hi].to_vec()
}

pub fn type_chip_text(tag_type: &TagType) -> String {
    format!("{tag_type}:")
}

pub fn sort_attached_tags_for_filter(
    tags: &mut [(TypedTag, usize)],
    filter: &TagFilter,
    rank_of: impl Fn(&TypedTag) -> Option<i64>,
) {
    tags.sort_by(|(a, _), (b, _)| {
        let exact_ord = if filter.is_empty() {
            std::cmp::Ordering::Equal
        } else {
            (!filter.is_exact_tag(a)).cmp(&(!filter.is_exact_tag(b)))
        };
        exact_ord
            .then_with(|| rank_of(b).cmp(&rank_of(a)))
            .then_with(|| a.to_string().cmp(&b.to_string()))
    });
}

pub fn attached_types_for_filter(
    tags: &[(TypedTag, usize)],
    filter: &TagFilter,
    type_rank: impl Fn(&TagType) -> i64,
) -> Vec<TypeEntry> {
    let mut types: Vec<TypeEntry> = Vec::new();
    for (tag, _) in tags {
        let kind = tag.tag_type();
        if kind.to_string().eq_ignore_ascii_case("null") {
            continue;
        }
        let match_kind = filter.classify_type(&kind);
        if !filter.is_empty()
            && match_kind == TypeMatch::Indirect
            && !filter.admits(tag)
        {
            continue;
        }
        if !types.iter().any(|entry| entry.tag_type == kind) {
            types.push(TypeEntry {
                tag_type: kind,
                match_kind,
            });
        }
    }
    types.sort_by(|a, b| {
        let tier_ord = if filter.is_empty() {
            std::cmp::Ordering::Equal
        } else {
            a.match_kind.cmp(&b.match_kind)
        };
        tier_ord
            .then_with(|| type_rank(&b.tag_type).cmp(&type_rank(&a.tag_type)))
            .then_with(|| a.tag_type.to_string().cmp(&b.tag_type.to_string()))
    });
    types
}

pub fn can_attach_wanted(
    text: &str,
    attached: &[(TypedTag, usize)],
    targets: usize,
) -> bool {
    if targets == 0 {
        return false;
    }
    let Ok(tag) = definable_tag(text) else {
        return false;
    };
    !attached
        .iter()
        .any(|(held, count)| *held == tag && *count == targets)
}

pub fn resolve_drag_origin(
    targets: &[TypedTag],
    attached: &[TypedTag],
    fallback: Origin,
) -> Origin {
    if targets.len() <= 1 || fallback != Origin::Inspector {
        return fallback;
    }
    if targets.iter().all(|tag| attached.contains(tag)) {
        Origin::Inspector
    } else {
        Origin::Library
    }
}

pub const ATTACHED_FALLBACK_VIEWPORT_HEIGHT: i32 = 600;
pub const ATTACHED_CHROME_HEIGHT: i32 = 56;
pub const ATTACHED_CREATE_HEIGHT: i32 = 32;

pub fn attached_max_chips_height(
    viewport_height: i32,
    chrome_height: i32,
) -> i32 {
    let base = if viewport_height > 0 {
        viewport_height
    } else {
        ATTACHED_FALLBACK_VIEWPORT_HEIGHT
    };
    ((base / 3) - chrome_height.max(0)).max(1)
}

pub fn attached_toggle_label(
    expanded: bool,
    hidden_count: usize,
) -> Option<String> {
    if hidden_count == 0 {
        return None;
    }
    if expanded {
        return Some("折りたたむ".to_string());
    }
    Some(format!("全て表示 (残り {hidden_count} 件)"))
}

pub fn format_inspector_heading(title: Option<&str>, targets: usize) -> String {
    match title.filter(|t| !t.is_empty()) {
        Some(t) => t.to_string(),
        None if targets > 0 => format!("対象 {targets} 件"),
        None => String::new(),
    }
}

#[cfg(test)]
pub fn selected_tags_heading(
    targets: usize,
    shown: usize,
    total: usize,
    filtered: bool,
) -> String {
    if filtered {
        format!("対象: {targets} 件・{shown}/{total} タグ (絞込中)")
    } else {
        format!("対象: {targets} 件・{shown} タグ (灰色は編集不可)")
    }
}

#[cfg(test)]
pub fn selected_types_heading(
    targets: usize,
    shown: usize,
    total: usize,
    filtered: bool,
) -> String {
    if filtered {
        format!("対象: {targets} 件・{shown}/{total} Type (絞込中)")
    } else {
        format!("対象: {targets} 件・{shown} Type")
    }
}

pub fn filter_heading_text(raw: &str, filter: &TagFilter) -> Option<String> {
    if filter.is_empty() {
        return None;
    }
    Some(format!("絞り込み中: {}", raw.trim()))
}

pub fn finder_pin_visual(pinned: bool) -> (&'static str, &'static str) {
    if pinned {
        ("edit-clear-symbolic", "固定を解除してクリア")
    } else {
        ("view-pin-symbolic", "絞り込みを固定")
    }
}

pub fn cut_type_label(types: &[TagType]) -> String {
    match types {
        [] => String::new(),
        [only] => type_chip_text(only),
        [first, rest @ ..] => format!("{first}: (+{})", rest.len()),
    }
}

pub fn cut_type_tooltip(types: &[TagType]) -> String {
    types
        .iter()
        .map(type_chip_text)
        .collect::<Vec<_>>()
        .join("\n")
}

/// Partition `ordered_types` into expanded frames and collapsed chips while
/// preserving rank/name order in both vectors.
#[cfg(test)]
pub fn resolve_expanded_types(
    ordered_types: &[TypeEntry],
    manual_expanded: &[String],
    manual_collapsed: &[String],
) -> (Vec<TypeEntry>, Vec<TypeEntry>) {
    resolve_expanded_types_with_defaults(
        ordered_types,
        &[],
        manual_expanded,
        manual_collapsed,
    )
}

/// Partition `ordered_types` using an already-established `default_top`
/// baseline so rank changes never auto-collapse or auto-expand Type frames.
pub fn resolve_expanded_types_with_defaults(
    ordered_types: &[TypeEntry],
    default_top: &[String],
    manual_expanded: &[String],
    manual_collapsed: &[String],
) -> (Vec<TypeEntry>, Vec<TypeEntry>) {
    let mut expanded = Vec::new();
    let mut collapsed = Vec::new();
    for (idx, entry) in ordered_types.iter().enumerate() {
        let name = entry.tag_type.to_string();
        let in_top = if default_top.is_empty() {
            idx < DEFAULT_EXPANDED_TYPE_COUNT
        } else {
            default_top.iter().any(|n| n == &name)
        };
        let is_exp = (in_top && !manual_collapsed.iter().any(|n| n == &name))
            || manual_expanded.iter().any(|n| n == &name);
        if is_exp {
            expanded.push(entry.clone());
        } else {
            collapsed.push(entry.clone());
        }
    }
    (expanded, collapsed)
}

/// Compute next `(manual_expanded, manual_collapsed)` override lists when
/// toggling a single Type chip in Grouped mode.
pub fn toggle_type_group_override(
    type_name: &str,
    currently_expanded: bool,
    in_default_top: bool,
    manual_expanded: &[String],
    manual_collapsed: &[String],
) -> (Vec<String>, Vec<String>) {
    let mut exp = manual_expanded.to_vec();
    let mut col = manual_collapsed.to_vec();
    if currently_expanded {
        exp.retain(|n| n != type_name);
        if in_default_top && !col.iter().any(|n| n == type_name) {
            col.push(type_name.to_string());
        }
    } else {
        col.retain(|n| n != type_name);
        if !in_default_top && !exp.iter().any(|n| n == type_name) {
            exp.push(type_name.to_string());
        }
    }
    (exp, col)
}

/// Ensure `type_name` is expanded in Grouped mode without collapsing
/// any other Type frames. Returns `Some((exp, col))` only if changed.
pub fn ensure_type_group_expanded(
    type_name: &str,
    in_default_top: bool,
    manual_expanded: &[String],
    manual_collapsed: &[String],
) -> Option<(Vec<String>, Vec<String>)> {
    let mut exp = manual_expanded.to_vec();
    let mut col = manual_collapsed.to_vec();
    let col_before = col.len();
    col.retain(|n| n != type_name);
    let mut changed = col.len() != col_before;
    if !in_default_top && !exp.iter().any(|n| n == type_name) {
        exp.push(type_name.to_string());
        changed = true;
    }
    changed.then_some((exp, col))
}
