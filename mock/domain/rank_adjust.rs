use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use ttfm::edit::QueryType;
use ttfm::types::ItemId;
use ttfm::Item;

use super::db::Db;
use super::tags::id_query;

pub const RANK_UNIT: i64 = 1_000;
pub const RANK_SUB_UNIT: i64 = 100;
pub const EDIT_RANK_STEP: i64 = RANK_UNIT;
pub const CREATED_ITEM_RANK: i64 = RANK_UNIT;
pub const CREATED_TYPE_RANK: i64 =
    (ttfm::rank::SystemRank::NAME + 1) * RANK_UNIT;
pub const EDIT_RANK_CAP: i64 = 14 * RANK_UNIT;
pub const SECONDS_PER_DAY: i64 = 86_400;
pub const SELECTOR_TAG_PREFIX: &str = "selector_";
pub const TAG_RANK_BOOST: &str = "selector_rank_boost";
pub const TAG_RANK_UPDATED_AT: &str = "selector_rank_updated_at";

/// Format a TTFM `i64` rank in Selector `r` units (`1r = 1000`).
pub fn format_rank_r(raw: i64) -> String {
    let sign = if raw < 0 { "-" } else { "" };
    let abs = raw.unsigned_abs();
    let whole = abs / (RANK_UNIT as u64);
    let frac = abs % (RANK_UNIT as u64);
    if frac == 0 {
        return format!("{sign}{whole}r");
    }
    let frac_str = format!("{frac:03}");
    let trimmed = frac_str.trim_end_matches('0');
    format!("{sign}{whole}.{trimmed}r")
}

fn find_upper_tie_run(
    others: &[(String, i64)],
    pos: usize,
    lower: i64,
) -> (usize, i64) {
    let mut run_start = pos - 1;
    let mut step = RANK_SUB_UNIT;
    while run_start > 0 {
        let n = (pos - run_start + 1) as i64;
        let ceiling = others[run_start - 1].1;
        if ceiling.saturating_sub(lower) >= (n + 1) * RANK_SUB_UNIT {
            step = RANK_SUB_UNIT;
            break;
        }
        if ceiling.saturating_sub(lower) >= n + 1 {
            step = (ceiling - lower) / (n + 1);
            break;
        }
        run_start -= 1;
    }
    (run_start, step)
}

fn find_lower_tie_run(
    others: &[(String, i64)],
    pos: usize,
    upper: i64,
) -> (usize, i64) {
    let mut run_end = pos + 1;
    let mut step = RANK_SUB_UNIT;
    while run_end < others.len() {
        let n = (run_end - pos + 1) as i64;
        let floor = others[run_end].1;
        if upper.saturating_sub(floor) >= (n + 1) * RANK_SUB_UNIT {
            step = RANK_SUB_UNIT;
            break;
        }
        if upper.saturating_sub(floor) >= n + 1 {
            step = (upper - floor) / (n + 1);
            break;
        }
        run_end += 1;
    }
    (run_end, step)
}

fn redistribute_tied_ranks(
    others: &[(String, i64)],
    moving_type: &str,
    pos: usize,
    upper: i64,
    lower: i64,
) -> Vec<(String, i64)> {
    let (run_start, up_step) = find_upper_tie_run(others, pos, lower);
    let (run_end, down_step) = find_lower_tie_run(others, pos, upper);
    let up_count = pos - run_start;
    let down_count = run_end - pos;
    if down_count < up_count {
        let mut updates =
            vec![(moving_type.to_string(), upper.saturating_sub(down_step))];
        for offset in 0..down_count {
            let idx = pos + offset;
            let dropped = upper.saturating_sub(down_step * (offset as i64 + 2));
            if others[idx].1 != dropped {
                updates.push((others[idx].0.clone(), dropped));
            }
        }
        return updates;
    }
    let mut updates =
        vec![(moving_type.to_string(), lower.saturating_add(up_step))];
    for offset in 0..up_count {
        let idx = pos - 1 - offset;
        let bumped = lower.saturating_add(up_step * (offset as i64 + 2));
        if others[idx].1 != bumped {
            updates.push((others[idx].0.clone(), bumped));
        }
    }
    updates
}

/// Compute minimal `type_rank` updates to insert `moving_type` before `index`.
pub fn compute_type_reorder_ranks(
    ordered_types: &[(String, i64)],
    moving_type: &str,
    insert_before_idx: usize,
) -> Option<Vec<(String, i64)>> {
    let clamped = insert_before_idx.min(ordered_types.len());
    if let Some(cur) =
        ordered_types.iter().position(|(ty, _)| ty == moving_type)
    {
        if clamped == cur || clamped == cur + 1 {
            return None;
        }
    }
    let pos = ordered_types[..clamped]
        .iter()
        .filter(|(ty, _)| ty != moving_type)
        .count();
    let others: Vec<(String, i64)> = ordered_types
        .iter()
        .filter(|(ty, _)| ty != moving_type)
        .cloned()
        .collect();
    if others.is_empty() {
        return None;
    }
    let upper = (pos > 0).then(|| others[pos - 1].1);
    let lower = (pos < others.len()).then(|| others[pos].1);
    match (upper, lower) {
        (None, Some(l)) => {
            Some(vec![(moving_type.to_string(), l.saturating_add(RANK_UNIT))])
        }
        (Some(u), None) => {
            Some(vec![(moving_type.to_string(), u.saturating_sub(RANK_UNIT))])
        }
        (Some(u), Some(l)) if u - l >= 2 => {
            Some(vec![(moving_type.to_string(), l + (u - l) / 2)])
        }
        (Some(u), Some(l)) => {
            Some(redistribute_tied_ranks(&others, moving_type, pos, u, l))
        }
        (None, None) => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RankUpdate {
    pub new_rank: i64,
    pub new_boost: i64,
    pub new_updated_at: Option<i64>,
}

/// Return true if `name` is a Selector-managed metadata tag classified as System.
pub fn is_selector_system_tag_name(name: &str) -> bool {
    name.to_ascii_lowercase().starts_with(SELECTOR_TAG_PREFIX)
}

/// Return current UTC Unix timestamp in seconds.
pub fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        // Before 1970 falls back to epoch 0 cleanly.
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

// Howard Hinnant's civil_from_days (days since 1970-01-01).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = if m <= 2 { y + 1 } else { y };
    (y, m, d)
}

// Howard Hinnant's days_from_civil (days since 1970-01-01).
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let m = m as u64;
    let d = d as u64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe as i64 - 719_468
}

/// Format Unix seconds as UTC ISO 8601 (`YYYY-MM-DDTHH:MM:SSZ`).
pub fn format_utc_timestamp(unix_secs: i64) -> String {
    let days = unix_secs.div_euclid(SECONDS_PER_DAY);
    let sod = unix_secs.rem_euclid(SECONDS_PER_DAY);
    let (y, m, d) = civil_from_days(days);
    let hour = sod / 3600;
    let min = (sod % 3600) / 60;
    let sec = sod % 60;
    format!("{y:04}-{m:02}-{d:02}T{hour:02}:{min:02}:{sec:02}Z")
}

/// Parse UTC ISO 8601 (`YYYY-MM-DDTHH:MM:SSZ`) into Unix seconds.
pub fn parse_utc_timestamp(raw: &str) -> Option<i64> {
    let s = raw.trim().strip_suffix('Z')?;
    let (date, time) = s.split_once('T')?;
    let mut d_parts = date.split('-');
    let y: i64 = d_parts.next()?.parse().ok()?;
    let m: u32 = d_parts.next()?.parse().ok()?;
    let d: u32 = d_parts.next()?.parse().ok()?;
    if d_parts.next().is_some()
        || !(1..=12).contains(&m)
        || !(1..=31).contains(&d)
    {
        return None;
    }
    let mut t_parts = time.split(':');
    let hour: i64 = t_parts.next()?.parse().ok()?;
    let min: i64 = t_parts.next()?.parse().ok()?;
    let sec: i64 = t_parts.next()?.parse().ok()?;
    if t_parts.next().is_some()
        || !(0..=23).contains(&hour)
        || !(0..=59).contains(&min)
        || !(0..=59).contains(&sec)
    {
        return None;
    }
    let days = days_from_civil(y, m, d);
    if civil_from_days(days) != (y, m, d) {
        return None;
    }
    Some(days * SECONDS_PER_DAY + hour * 3600 + min * 60 + sec)
}

/// Plan a `+1r` (`+1000`) rank boost on user edit (capped at `EDIT_RANK_CAP`).
pub fn plan_edit_boost(
    current_rank: i64,
    current_boost: i64,
    now_secs: i64,
) -> Option<RankUpdate> {
    if current_rank >= EDIT_RANK_CAP {
        return None;
    }
    let delta = (EDIT_RANK_CAP - current_rank).min(EDIT_RANK_STEP);
    let boost_base = current_boost.max(0);
    Some(RankUpdate {
        new_rank: current_rank + delta,
        new_boost: (boost_base + delta).min(EDIT_RANK_CAP),
        new_updated_at: Some(now_secs),
    })
}

/// Plan daily `-1r` (`-1000`) decay for boosted rank metadata.
pub fn plan_daily_decay(
    current_rank: i64,
    current_boost: i64,
    updated_at_secs: i64,
    now_secs: i64,
) -> Option<RankUpdate> {
    if current_boost <= 0 {
        return Some(RankUpdate {
            new_rank: current_rank.max(0),
            new_boost: 0,
            new_updated_at: None,
        });
    }
    let elapsed = now_secs - updated_at_secs;
    if elapsed < SECONDS_PER_DAY {
        return None;
    }
    let elapsed_days = elapsed / SECONDS_PER_DAY;
    let decay = elapsed_days
        .saturating_mul(EDIT_RANK_STEP)
        .min(current_boost);
    let new_boost = current_boost - decay;
    let new_rank = (current_rank - decay).max(0);
    let new_updated_at = (new_boost > 0)
        .then_some(updated_at_secs + elapsed_days * SECONDS_PER_DAY);
    Some(RankUpdate {
        new_rank,
        new_boost,
        new_updated_at,
    })
}

fn item_boost_value(item: &Item) -> i64 {
    item.get_tag_value(TAG_RANK_BOOST)
        // Non-numeric legacy boost tag is treated as 0 so decay clears it.
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(0)
}

fn item_updated_at_secs(item: &Item) -> Option<i64> {
    item.get_tag_value(TAG_RANK_UPDATED_AT)
        .and_then(|v| parse_utc_timestamp(&v))
}

/// Format `rank:` and boost metadata tags for a single `QueryType::Tag` edit.
pub fn format_boost_tags(upd: RankUpdate) -> String {
    match upd.new_updated_at {
        Some(ts) => {
            let iso = format_utc_timestamp(ts);
            format!(
                "rank:{} {TAG_RANK_BOOST}:{} {TAG_RANK_UPDATED_AT}:\"{iso}\"",
                upd.new_rank, upd.new_boost
            )
        }
        None => format!("rank:{}", upd.new_rank),
    }
}

/// Return true if any stored item in `items` is below `EDIT_RANK_CAP`.
pub fn any_item_needs_boost(items: &[Item]) -> bool {
    items
        .iter()
        .any(|it| it.id.is_stored() && it.rank < EDIT_RANK_CAP)
}

/// Return true if at least one item in `items` does not already have all `tags`.
pub fn items_missing_any_tag(items: &[Item], tags: &[ttfm::TypedTag]) -> bool {
    items.iter().any(|item| {
        tags.iter()
            .any(|tag| !item.tags.entries.iter().any(|e| e.typed_tag == *tag))
    })
}

/// If every stored item in `items` shares one `RankUpdate`, return
/// `(any_had_boost_tags, update)` so callers can inline it into `EditOp::Tag`.
pub fn plan_single_bucket_boost(
    items: &[Item],
    now_secs: i64,
) -> Option<(bool, RankUpdate)> {
    let mut shared: Option<RankUpdate> = None;
    let mut any_had_tags = false;
    for item in items {
        if !item.id.is_stored() {
            return None;
        }
        let boost = item_boost_value(item);
        let upd = plan_edit_boost(item.rank, boost, now_secs)?;
        let had = item.get_tag_value(TAG_RANK_BOOST).is_some()
            || item.get_tag_value(TAG_RANK_UPDATED_AT).is_some();
        any_had_tags |= had;
        match shared {
            None => shared = Some(upd),
            Some(prev) if prev == upd => {}
            Some(_) => return None,
        }
    }
    shared.map(|upd| (any_had_tags, upd))
}

fn apply_rank_update_buckets(
    db: &Db,
    updates: Vec<(ItemId, bool, RankUpdate)>,
    preserve_library: bool,
) -> Result<usize, String> {
    if updates.is_empty() {
        return Ok(0);
    }
    let needs_replace = updates
        .iter()
        .any(|(_, had, upd)| *had && upd.new_updated_at.is_some());
    let mut created_strategy = false;
    if needs_replace {
        created_strategy =
            db.ensure_rank_boost_replace_strategy().unwrap_or(false);
    }
    let preserve = preserve_library && !created_strategy;
    let replace_active = db.has_rank_boost_replace_strategy();
    let mut buckets: BTreeMap<(i64, i64, Option<i64>, bool), Vec<ItemId>> =
        BTreeMap::new();
    let count = updates.len();
    for (id, had_tags, upd) in updates {
        let needs_untag =
            had_tags && (upd.new_updated_at.is_none() || !replace_active);
        let key =
            (upd.new_rank, upd.new_boost, upd.new_updated_at, needs_untag);
        buckets.entry(key).or_default().push(id);
    }
    for ((new_rank, new_boost, new_updated_at, needs_untag), ids) in buckets {
        let search = id_query(&ids);
        if needs_untag {
            let untag = format!("{TAG_RANK_BOOST}: {TAG_RANK_UPDATED_AT}:");
            db.edit_noconfirm_scoped(
                &search,
                Some(&untag),
                QueryType::Untag,
                preserve,
            )
            .map_err(|e| format!("ランク更新タグの除去に失敗しました: {e}"))?;
        }
        let upd = RankUpdate {
            new_rank,
            new_boost,
            new_updated_at,
        };
        let edit = format_boost_tags(upd);
        db.edit_noconfirm_scoped(
            &search,
            Some(&edit),
            QueryType::Tag,
            preserve,
        )
        .map_err(|e| format!("ランク更新に失敗しました: {e}"))?;
    }
    Ok(count)
}

/// Apply `+1` rank boost using already-loaded `Item` snapshots (0 read queries).
pub fn apply_edit_rank_boost_items(
    db: &Db,
    items: &[Item],
    now_secs: i64,
) -> Result<usize, String> {
    apply_edit_rank_boost_items_scoped(db, items, now_secs, false)
}

/// Same as `apply_edit_rank_boost_items`, optionally preserving library caches.
pub fn apply_edit_rank_boost_items_scoped(
    db: &Db,
    items: &[Item],
    now_secs: i64,
    preserve_library: bool,
) -> Result<usize, String> {
    let mut updates = Vec::new();
    for item in items {
        if !item.id.is_stored() {
            continue;
        }
        let boost = item_boost_value(item);
        let had_tags = item.get_tag_value(TAG_RANK_BOOST).is_some()
            || item.get_tag_value(TAG_RANK_UPDATED_AT).is_some();
        if let Some(upd) = plan_edit_boost(item.rank, boost, now_secs) {
            updates.push((item.id, had_tags, upd));
        }
    }
    apply_rank_update_buckets(db, updates, preserve_library)
}

/// Apply `+1` rank boost (up to `EDIT_RANK_CAP`) to stored items after user edit.
pub fn apply_edit_rank_boost(
    db: &Db,
    ids: &[ItemId],
    now_secs: i64,
) -> Result<usize, String> {
    let stored: Vec<ItemId> =
        ids.iter().copied().filter(|id| id.is_stored()).collect();
    if stored.is_empty() {
        return Ok(0);
    }
    let items = db
        .items(&id_query(&stored))
        .map_err(|e| format!("ランク更新対象を取得できません: {e}"))?;
    apply_edit_rank_boost_items(db, &items, now_secs)
}

/// Decay all items with `selector_rank_boost` by elapsed full UTC days.
pub fn decay_rank_boosts(db: &Db, now_secs: i64) -> Result<usize, String> {
    let items = db
        .items(&format!("{TAG_RANK_BOOST}:*"))
        .map_err(|e| format!("減衰対象を取得できません: {e}"))?;
    let mut updates = Vec::new();
    for item in items {
        if !item.id.is_stored() {
            continue;
        }
        let boost = item_boost_value(&item);
        let Some(updated_at) = item_updated_at_secs(&item) else {
            if boost <= 0 {
                updates.push((
                    item.id,
                    true,
                    RankUpdate {
                        new_rank: item.rank.max(0),
                        new_boost: 0,
                        new_updated_at: None,
                    },
                ));
            }
            continue;
        };
        if let Some(upd) =
            plan_daily_decay(item.rank, boost, updated_at, now_secs)
        {
            updates.push((item.id, true, upd));
        }
    }
    apply_rank_update_buckets(db, updates, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_selector_system_tag_name_matches_prefix_case_insensitively() {
        assert!(is_selector_system_tag_name(TAG_RANK_BOOST));
        assert!(is_selector_system_tag_name(TAG_RANK_UPDATED_AT));
        assert!(is_selector_system_tag_name("Selector_Future"));
        assert!(!is_selector_system_tag_name("project"));
        assert!(!is_selector_system_tag_name("my_selector_tag"));
    }

    #[test]
    fn utc_timestamp_roundtrips_epoch_and_leap_day() {
        for ts in [0, 1_709_164_800, 1_760_000_000, 2_000_000_000] {
            let formatted = format_utc_timestamp(ts);
            assert_eq!(
                parse_utc_timestamp(&formatted),
                Some(ts),
                "{formatted}"
            );
        }
        assert_eq!(format_utc_timestamp(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_utc_timestamp(1_709_164_800), "2024-02-29T00:00:00Z");
        assert!(parse_utc_timestamp("invalid").is_none());
        assert!(parse_utc_timestamp("2024-13-01T00:00:00Z").is_none());
    }

    #[test]
    fn format_rank_r_formats_without_floats_or_trailing_zeros() {
        assert_eq!(format_rank_r(15_000), "15r");
        assert_eq!(format_rank_r(14_500), "14.5r");
        assert_eq!(format_rank_r(14_250), "14.25r");
        assert_eq!(format_rank_r(100), "0.1r");
        assert_eq!(format_rank_r(1), "0.001r");
        assert_eq!(format_rank_r(0), "0r");
        assert_eq!(format_rank_r(-1_000), "-1r");
        assert_eq!(format_rank_r(-1_250), "-1.25r");
    }

    #[test]
    fn compute_type_reorder_ranks_handles_bounds_midpoints_and_ties() {
        let ordered = vec![
            ("project".to_string(), 14_000),
            ("status".to_string(), 12_000),
            ("topic".to_string(), 10_000),
        ];
        assert_eq!(compute_type_reorder_ranks(&ordered, "project", 0), None);
        assert_eq!(compute_type_reorder_ranks(&ordered, "project", 1), None);
        assert_eq!(
            compute_type_reorder_ranks(&ordered, "topic", 0),
            Some(vec![("topic".to_string(), 15_000)])
        );
        assert_eq!(
            compute_type_reorder_ranks(&ordered, "project", 3),
            Some(vec![("project".to_string(), 9_000)])
        );
        assert_eq!(
            compute_type_reorder_ranks(&ordered, "topic", 1),
            Some(vec![("topic".to_string(), 13_000)])
        );

        let tied = vec![
            ("a".to_string(), 10_000),
            ("b".to_string(), 10_000),
            ("c".to_string(), 9_000),
        ];
        assert_eq!(
            compute_type_reorder_ranks(&tied, "c", 1),
            Some(vec![("c".to_string(), 10_100), ("a".to_string(), 10_200),])
        );

        // Long tie run: lowering "a" near the tail pushes the shorter lower
        // side ("e") down instead of rewriting all upper tied entries.
        let long_tied = vec![
            ("a".to_string(), 11_000),
            ("b".to_string(), 11_000),
            ("c".to_string(), 11_000),
            ("d".to_string(), 11_000),
            ("e".to_string(), 11_000),
        ];
        let down = compute_type_reorder_ranks(&long_tied, "a", 4).unwrap();
        assert_eq!(
            down,
            vec![("a".to_string(), 10_900), ("e".to_string(), 10_800)]
        );
    }

    #[test]
    fn plan_edit_boost_and_daily_decay_respect_cap_and_zero_floor() {
        let now = 1_760_000_000;
        assert_eq!(
            plan_edit_boost(1_000, 0, now),
            Some(RankUpdate {
                new_rank: 2_000,
                new_boost: 1_000,
                new_updated_at: Some(now),
            })
        );
        assert_eq!(
            plan_edit_boost(13_000, 2_000, now),
            Some(RankUpdate {
                new_rank: 14_000,
                new_boost: 3_000,
                new_updated_at: Some(now),
            })
        );
        assert_eq!(
            plan_edit_boost(13_500, 2_000, now),
            Some(RankUpdate {
                new_rank: 14_000,
                new_boost: 2_500,
                new_updated_at: Some(now),
            })
        );
        assert_eq!(plan_edit_boost(14_000, 1_000, now), None);
        assert_eq!(plan_edit_boost(20_000, 0, now), None);

        assert_eq!(
            plan_daily_decay(3_000, 2_000, now, now + SECONDS_PER_DAY - 1),
            None
        );
        assert_eq!(
            plan_daily_decay(3_000, 2_000, now, now + SECONDS_PER_DAY),
            Some(RankUpdate {
                new_rank: 2_000,
                new_boost: 1_000,
                new_updated_at: Some(now + SECONDS_PER_DAY),
            })
        );
        assert_eq!(
            plan_daily_decay(3_000, 2_000, now, now + 5 * SECONDS_PER_DAY),
            Some(RankUpdate {
                new_rank: 1_000,
                new_boost: 0,
                new_updated_at: None,
            })
        );
        assert_eq!(
            plan_daily_decay(1_000, 1_000, now, now + SECONDS_PER_DAY),
            Some(RankUpdate {
                new_rank: 0,
                new_boost: 0,
                new_updated_at: None,
            })
        );
    }

    #[test]
    fn parse_utc_timestamp_rejects_nonexistent_calendar_dates() {
        assert!(parse_utc_timestamp("2024-02-29T00:00:00Z").is_some());
        assert_eq!(parse_utc_timestamp("2023-02-29T00:00:00Z"), None);
        assert_eq!(parse_utc_timestamp("2024-02-31T00:00:00Z"), None);
        assert_eq!(parse_utc_timestamp("2024-04-31T00:00:00Z"), None);
    }

    #[test]
    fn plan_single_bucket_boost_and_missing_tag_helpers() {
        let now = 1_760_000_000;
        let mut a = Item::new_empty(ItemId::Stored(1), ttfm::ItemKind::File);
        a.rank = 1_000;
        a.tags
            .push(ttfm::TypedTag::new("project", "alpha"), ttfm::Origin::User);
        let (had, upd) =
            plan_single_bucket_boost(std::slice::from_ref(&a), now).unwrap();
        assert!(!had);
        assert_eq!(upd.new_rank, 2_000);
        assert_eq!(upd.new_boost, 1_000);
        assert_eq!(
            format_boost_tags(upd),
            format!(
                "rank:2000 {TAG_RANK_BOOST}:1000 \
                 {TAG_RANK_UPDATED_AT}:\"{}\"",
                format_utc_timestamp(now)
            )
        );
        assert!(!items_missing_any_tag(
            std::slice::from_ref(&a),
            &[ttfm::TypedTag::new("project", "alpha")]
        ));
        assert!(items_missing_any_tag(
            std::slice::from_ref(&a),
            &[ttfm::TypedTag::new("project", "beta")]
        ));

        let mut b = Item::new_empty(ItemId::Stored(2), ttfm::ItemKind::File);
        b.rank = 3_000;
        assert!(plan_single_bucket_boost(&[a.clone(), b], now).is_none());

        a.rank = EDIT_RANK_CAP;
        assert!(!any_item_needs_boost(std::slice::from_ref(&a)));
        assert!(
            plan_single_bucket_boost(std::slice::from_ref(&a), now).is_none()
        );
    }
}
