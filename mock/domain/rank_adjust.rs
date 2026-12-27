use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use ttfm::edit::QueryType;
use ttfm::types::ItemId;
use ttfm::Item;

use super::db::Db;
use super::tags::id_query;

pub const CREATED_ITEM_RANK: i64 = 1;
pub const CREATED_TYPE_RANK: i64 = ttfm::rank::SystemRank::NAME + 1;
pub const EDIT_RANK_CAP: i64 = 14;
pub const SECONDS_PER_DAY: i64 = 86_400;
pub const SELECTOR_TAG_PREFIX: &str = "selector_";
pub const TAG_RANK_BOOST: &str = "selector_rank_boost";
pub const TAG_RANK_UPDATED_AT: &str = "selector_rank_updated_at";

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

/// Plan a `+1` rank boost on user edit (capped at `EDIT_RANK_CAP`).
pub fn plan_edit_boost(
    current_rank: i64,
    current_boost: i64,
    now_secs: i64,
) -> Option<RankUpdate> {
    if current_rank >= EDIT_RANK_CAP {
        return None;
    }
    let boost_base = current_boost.max(0);
    Some(RankUpdate {
        new_rank: (current_rank + 1).min(EDIT_RANK_CAP),
        new_boost: (boost_base + 1).min(EDIT_RANK_CAP),
        new_updated_at: Some(now_secs),
    })
}

/// Plan daily `-1` decay for boosted rank metadata.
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
    let decay = elapsed_days.min(current_boost);
    let new_boost = current_boost - decay;
    let new_rank = (current_rank - decay).max(0);
    let new_updated_at =
        (new_boost > 0).then_some(updated_at_secs + decay * SECONDS_PER_DAY);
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

fn apply_rank_update_buckets(
    db: &Db,
    updates: Vec<(ItemId, bool, RankUpdate)>,
) -> Result<usize, String> {
    let mut buckets: BTreeMap<(i64, i64, Option<i64>, bool), Vec<ItemId>> =
        BTreeMap::new();
    let count = updates.len();
    for (id, had_tags, upd) in updates {
        let key = (upd.new_rank, upd.new_boost, upd.new_updated_at, had_tags);
        buckets.entry(key).or_default().push(id);
    }
    for ((new_rank, new_boost, new_updated_at, had_tags), ids) in buckets {
        let search = id_query(&ids);
        if had_tags {
            let untag = format!("{TAG_RANK_BOOST}: {TAG_RANK_UPDATED_AT}:");
            db.edit_noconfirm(&search, Some(&untag), QueryType::Untag)
                .map_err(|e| {
                    format!("ランク更新タグの除去に失敗しました: {e}")
                })?;
        }
        let edit = match new_updated_at {
            Some(ts) => {
                let iso = format_utc_timestamp(ts);
                format!(
                    "rank:{new_rank} {TAG_RANK_BOOST}:{new_boost} \
                     {TAG_RANK_UPDATED_AT}:\"{iso}\""
                )
            }
            None => format!("rank:{new_rank}"),
        };
        db.edit_noconfirm(&search, Some(&edit), QueryType::Tag)
            .map_err(|e| format!("ランク更新に失敗しました: {e}"))?;
    }
    Ok(count)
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
    let mut updates = Vec::new();
    for item in items {
        let boost = item_boost_value(&item);
        let had_tags = item.get_tag_value(TAG_RANK_BOOST).is_some()
            || item.get_tag_value(TAG_RANK_UPDATED_AT).is_some();
        if let Some(upd) = plan_edit_boost(item.rank, boost, now_secs) {
            updates.push((item.id, had_tags, upd));
        }
    }
    apply_rank_update_buckets(db, updates)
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
    apply_rank_update_buckets(db, updates)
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
    fn plan_edit_boost_and_daily_decay_respect_cap_and_zero_floor() {
        let now = 1_760_000_000;
        assert_eq!(
            plan_edit_boost(1, 0, now),
            Some(RankUpdate {
                new_rank: 2,
                new_boost: 1,
                new_updated_at: Some(now),
            })
        );
        assert_eq!(
            plan_edit_boost(13, 2, now),
            Some(RankUpdate {
                new_rank: 14,
                new_boost: 3,
                new_updated_at: Some(now),
            })
        );
        assert_eq!(plan_edit_boost(14, 1, now), None);
        assert_eq!(plan_edit_boost(20, 0, now), None);

        assert_eq!(
            plan_daily_decay(3, 2, now, now + SECONDS_PER_DAY - 1),
            None
        );
        assert_eq!(
            plan_daily_decay(3, 2, now, now + SECONDS_PER_DAY),
            Some(RankUpdate {
                new_rank: 2,
                new_boost: 1,
                new_updated_at: Some(now + SECONDS_PER_DAY),
            })
        );
        assert_eq!(
            plan_daily_decay(3, 2, now, now + 5 * SECONDS_PER_DAY),
            Some(RankUpdate {
                new_rank: 1,
                new_boost: 0,
                new_updated_at: None,
            })
        );
        assert_eq!(
            plan_daily_decay(1, 1, now, now + SECONDS_PER_DAY),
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
}
