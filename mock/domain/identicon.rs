use crate::query_bar::normalized;

pub const GRID: usize = 5;
pub const LABEL_ICON_ROWS: usize = 3;
pub const LABEL_ICON_COLS: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Identicon {
    pub cells: [[bool; GRID]; GRID],
}

/// Horizontal 3x5 non-symmetric identicon used for compacted chip labels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LabelIdenticon {
    pub cells: [[bool; LABEL_ICON_COLS]; LABEL_ICON_ROWS],
}

fn hash_query(text: &str) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for &byte in text.as_bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    let mut z = hash.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

fn from_hash(hash: u64) -> Identicon {
    let mut cells = [[false; GRID]; GRID];
    let mut any = false;
    for row in 0..GRID {
        for col in 0..3 {
            let bit = (hash >> (row * 3 + col)) & 1 == 1;
            cells[row][col] = bit;
            cells[row][GRID - 1 - col] = bit;
            any |= bit;
        }
    }
    if !any {
        cells[2][2] = true;
    }
    Identicon { cells }
}

impl Identicon {
    pub fn for_query(query: &str) -> Self {
        from_hash(hash_query(normalized(query)))
    }
}

impl LabelIdenticon {
    /// Generate a deterministic 3x5 non-symmetric icon for any label text.
    pub fn for_text(text: &str) -> Self {
        let hash = hash_query(text);
        let mut cells = [[false; LABEL_ICON_COLS]; LABEL_ICON_ROWS];
        let mut any = false;
        for (row, line) in cells.iter_mut().enumerate() {
            for (col, cell) in line.iter_mut().enumerate() {
                let bit = (hash >> (row * LABEL_ICON_COLS + col)) & 1 == 1;
                *cell = bit;
                any |= bit;
            }
        }
        if !any {
            cells[1][2] = true;
        }
        Self { cells }
    }
}

/// Strip matching outer double quotes from a query-bar label token.
pub fn unquote_label(raw: &str) -> &str {
    raw.strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(raw)
}

/// Return true for identifier tag types (`file_id`) always identiconized.
pub fn is_always_icon_type(tag_type: &str) -> bool {
    let name = tag_type.trim_end_matches(':');
    name.eq_ignore_ascii_case("file_id")
}

/// Return true when an identifier label should always render as an identicon.
pub fn is_always_icon_label(tag_type: &str, label: &str) -> bool {
    is_always_icon_type(tag_type) && !label.is_empty() && label != "*"
}

/// Split `file_id:<label>` tag text into `(prefix_with_colon, unquoted_label)`
/// when the label should always render as an identicon.
pub fn parse_always_icon_tag_text(text: &str) -> Option<(&str, &str)> {
    let (tag_type, raw_label) = text.split_once(':')?;
    let label = unquote_label(raw_label.trim());
    if !is_always_icon_label(tag_type, label) {
        return None;
    }
    Some((&text[..tag_type.len() + 1], label))
}

/// Return true for origin-scoped ID tag types (`item_id`, `filelink`).
pub fn is_origin_id_type(tag_type: &str) -> bool {
    let name = tag_type.trim_end_matches(':');
    name.eq_ignore_ascii_case("item_id")
        || name.eq_ignore_ascii_case("filelink")
}

/// Parse an `item_id` or `filelink` label into `(origin, local_offset)`.
pub fn parse_origin_id_label(
    tag_type: &str,
    label: &str,
) -> Option<(ttfm::Origin, i64)> {
    if !is_origin_id_type(tag_type) {
        return None;
    }
    // Wildcards and non-ID tokens fall back to plain text rendering.
    let raw = ttfm::db::identifier::parse(label).ok()?;
    let origin = ttfm::Origin::within(raw);
    Some((origin, raw - origin.block_lo()))
}

/// Return the bundled Adwaita symbolic icon name for an `Origin`.
pub fn origin_icon_name(origin: ttfm::Origin) -> &'static str {
    match origin {
        ttfm::Origin::File => "text-x-generic-symbolic",
        ttfm::Origin::User => "avatar-default-symbolic",
        ttfm::Origin::Builtin => "emblem-system-symbolic",
        ttfm::Origin::Plugin => "application-x-addon-symbolic",
    }
}

/// Width and label-length metrics for a single label compaction candidate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CompactSlot {
    pub full_width: i32,
    pub compact_width: i32,
    pub label_chars: usize,
    pub compactable: bool,
    pub always_compact: bool,
}

impl CompactSlot {
    /// Return true when switching to an identicon shrinks the width.
    pub fn can_compact(&self) -> bool {
        self.compactable && self.compact_width < self.full_width
    }
}

/// Decide which slots collapse their label to an identicon so the row fits
/// within `available`, keeping `always_compact` slots iconized and compacting
/// equal-length tiers simultaneously.
pub fn plan_label_compaction(
    slots: &[CompactSlot],
    spacing: i32,
    available: i32,
) -> Vec<bool> {
    let mut compacted: Vec<bool> =
        slots.iter().map(|s| s.always_compact).collect();
    if slots.is_empty() || available <= 0 {
        return compacted;
    }
    let gap_total =
        spacing.saturating_mul(slots.len().saturating_sub(1) as i32);
    let sum: i32 = slots
        .iter()
        .zip(&compacted)
        .map(|(s, &c)| if c { s.compact_width } else { s.full_width })
        .sum();
    let mut total = sum + gap_total;
    if total <= available {
        return compacted;
    }
    let mut lengths: Vec<usize> = slots
        .iter()
        .zip(&compacted)
        .filter(|(s, &c)| !c && s.can_compact())
        .map(|(s, _)| s.label_chars)
        .collect();
    lengths.sort_unstable_by(|a, b| b.cmp(a));
    lengths.dedup();
    for len in lengths {
        if total <= available {
            break;
        }
        for (slot, flag) in slots.iter().zip(&mut compacted) {
            if !*flag && slot.can_compact() && slot.label_chars == len {
                *flag = true;
                total -= slot.full_width - slot.compact_width;
            }
        }
    }
    compacted
}

/// Return true when a wrap-grid chip should display its identicon.
pub fn should_compact_single(slot: CompactSlot, max_width: i32) -> bool {
    slot.always_compact
        || (max_width > 0 && slot.can_compact() && slot.full_width > max_width)
}

#[cfg(test)]
mod tests;
