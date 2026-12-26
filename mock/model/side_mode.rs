use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use ttfm::{TagType, TypedTag};

use super::db::{TagFilter, TypeEntry, TypeMatch};
use super::dnd::Origin;
use super::query::QueryFunc;
use super::tags::definable_tag;
use super::ui_prefs::{ClickMode, ClickModePrefs};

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

/// Pure state machine for the right-pane Type/ClickMode/FuncMode controls.
#[derive(Clone, Debug, Default)]
pub struct SideModeState {
    pub manual_type_mode: bool,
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

    pub fn is_type_mode(&self) -> bool {
        self.forced_type() || self.manual_type_mode
    }

    /// Apply a user click on the Type toggle button; resets forced modes on
    /// off.
    pub fn toggle_type_manual(&mut self, active: bool) -> TypeToggleEffect {
        let prev = self.is_type_mode();
        let mut effect = TypeToggleEffect::default();
        if !active && self.forced_type() {
            if self.click_base.requires_type() {
                self.click_base = ClickMode::Replace;
                effect.click_reset = true;
            }
            if self.func.requires_type() {
                self.func = QueryFunc::Id;
                effect.func_reset = true;
            }
        }
        self.manual_type_mode = active;
        effect.type_changed = prev != self.is_type_mode();
        effect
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

    pub fn toggle_random(&mut self) -> Option<u64> {
        self.random_seed = match self.random_seed {
            Some(_) => None,
            None => Some(next_random_seed(None)),
        };
        self.random_seed
    }

    pub fn reroll_random(&mut self) -> Option<u64> {
        let prev = self.random_seed?;
        let next = next_random_seed(Some(prev));
        self.random_seed = Some(next);
        Some(next)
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
) {
    if !filter.is_empty() {
        tags.sort_by_key(|(tag, _)| !filter.is_exact_tag(tag));
    }
}

pub fn attached_types_for_filter(
    tags: &[(TypedTag, usize)],
    filter: &TagFilter,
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
    if !filter.is_empty() {
        types.sort_by_key(|entry| entry.match_kind);
    }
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
    if targets.len() <= 1 {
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

#[cfg(test)]
mod tests {
    use ttfm::TagType;

    use super::{
        attached_max_chips_height, attached_toggle_label,
        attached_types_for_filter, can_attach_wanted, chip_range,
        click_mode_visual, cut_type_label, cut_type_tooltip,
        effective_click_mode, filter_heading_text, finder_pin_visual,
        next_click_mode, resolve_drag_origin, selected_tags_heading,
        selected_types_heading, sort_attached_tags_for_filter, type_chip_text,
        ClickMods, FocusModeEffect, SideModeState, TypeToggleEffect,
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
}
