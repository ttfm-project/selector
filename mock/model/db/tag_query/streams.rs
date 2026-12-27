use std::collections::{HashSet, VecDeque};

use ttfm::TypedTag;

use super::super::filter::{TagFilter, TagSource};

#[derive(Default)]
pub(in crate::model::db) struct CrossDictCache {
    pub(super) exact: Option<(String, Vec<TypedTag>)>,
    pub(super) partial: Option<(String, Vec<TypedTag>, bool)>,
}

impl CrossDictCache {
    pub(in crate::model::db) fn clear(&mut self) {
        self.exact = None;
        self.partial = None;
    }
}

pub(super) struct SourceStream {
    pub(super) source: TagSource,
    pub(super) offset: usize,
    pub(super) exhausted: bool,
    pub(super) buffered: VecDeque<TypedTag>,
}

impl SourceStream {
    pub(super) fn from_source(source: TagSource, seed: Option<u64>) -> Self {
        match source {
            TagSource::Static(mut tags) => {
                if let Some(s) = seed {
                    seeded_shuffle(&mut tags, s);
                }
                Self {
                    source: TagSource::Static(Vec::new()),
                    offset: tags.len(),
                    exhausted: true,
                    buffered: tags.into(),
                }
            }
            other => Self {
                source: other,
                offset: 0,
                exhausted: false,
                buffered: VecDeque::new(),
            },
        }
    }
}

pub(in crate::model::db) fn seeded_shuffle<T>(items: &mut [T], mut seed: u64) {
    if items.len() <= 1 {
        return;
    }
    for i in (1..items.len()).rev() {
        seed = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = (seed ^ (seed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^= z >> 31;
        let j = (z as usize) % (i + 1);
        items.swap(i, j);
    }
}

pub(super) const RANDOM_MIX_WINDOW: usize = 4;

pub(super) fn active_window_len(streams_len: usize, random: bool) -> usize {
    if random {
        streams_len.min(RANDOM_MIX_WINDOW)
    } else {
        streams_len.min(1)
    }
}

pub(super) fn advance_stream_after_pop(
    streams: &mut Vec<SourceStream>,
    idx: usize,
    rr_idx: &mut usize,
    random: bool,
) {
    if !random || streams.is_empty() {
        return;
    }
    if streams[idx].buffered.is_empty() {
        if streams[idx].exhausted {
            streams.remove(idx);
            if !streams.is_empty() {
                *rr_idx = idx % active_window_len(streams.len(), true);
            }
            return;
        }
        if streams.len() > RANDOM_MIX_WINDOW {
            let drained = streams.remove(idx);
            streams.push(drained);
            *rr_idx = idx % RANDOM_MIX_WINDOW;
            return;
        }
    }
    *rr_idx = (idx + 1) % active_window_len(streams.len(), true);
}

pub(super) fn partition_broad_match_tags(
    loaded: &[TypedTag],
    filter: &TagFilter,
    random_seed: Option<u64>,
) -> Vec<TypedTag> {
    let mut exact = Vec::new();
    let mut rest = Vec::new();
    for tag in loaded.iter().filter(|t| filter.admits(t)) {
        if filter.is_exact_tag(tag) {
            exact.push(tag.clone());
        } else {
            rest.push(tag.clone());
        }
    }
    if let Some(seed) = random_seed {
        seeded_shuffle(&mut exact, seed ^ 0x1111);
        seeded_shuffle(&mut rest, seed ^ 0x2222);
    }
    exact.extend(rest);
    exact
}

pub(in crate::model::db) struct CachedTagQuery {
    pub(super) custom: bool,
    pub(super) filter: TagFilter,
    pub(super) random_seed: Option<u64>,
    pub(super) priority: Vec<SourceStream>,
    pub(super) general: Vec<SourceStream>,
    pub(super) rr_idx: usize,
    pub(super) loaded: Vec<TypedTag>,
    pub(super) seen: HashSet<String>,
    pub(super) done: bool,
}

impl CachedTagQuery {
    pub(super) fn push_unique(&mut self, tag: TypedTag) {
        if self.seen.insert(tag.to_string()) {
            self.loaded.push(tag);
        }
    }

    pub(super) fn is_done(&self) -> bool {
        self.done || (self.priority.is_empty() && self.general.is_empty())
    }
}
