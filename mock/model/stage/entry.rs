use ttfm::types::ItemId;
use ttfm::{TagType, TypedTag};

use super::super::dnd::{Origin, Payload};
use super::super::tags::{format_tag_display, format_tag_label};

pub type StageId = u64;

#[derive(Clone, Debug, PartialEq)]
pub enum Staged {
    Items(Vec<(ItemId, String)>),
    Tags(Vec<TypedTag>),
    Types(Vec<TagType>),
}

impl Staged {
    #[cfg(test)]
    pub fn single_item(id: ItemId, title: String) -> Self {
        Self::Items(vec![(id, title)])
    }

    #[cfg(test)]
    pub fn single_tag(tag: TypedTag) -> Self {
        Self::Tags(vec![tag])
    }

    #[cfg(test)]
    pub fn single_type(tag_type: TagType) -> Self {
        Self::Types(vec![tag_type])
    }

    pub fn is_stack(&self) -> bool {
        self.len() >= 2
    }

    pub fn len(&self) -> usize {
        match self {
            Self::Items(items) => items.len(),
            Self::Tags(tags) => tags.len(),
            Self::Types(types) => types.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        match self {
            Self::Items(items) => items.is_empty(),
            Self::Tags(tags) => tags.is_empty(),
            Self::Types(types) => types.is_empty(),
        }
    }

    pub fn text(&self) -> String {
        match self {
            Self::Items(items) => match items.as_slice() {
                [] => String::new(),
                [(_, title)] => title.clone(),
                [(_, first), rest @ ..] => {
                    format!("{first} (+{})", rest.len())
                }
            },
            Self::Tags(tags) => match tags.as_slice() {
                [] => String::new(),
                [only] => format_tag_display(only),
                [first, rest @ ..] => {
                    format!("{} (+{})", format_tag_display(first), rest.len())
                }
            },
            Self::Types(types) => match types.as_slice() {
                [] => String::new(),
                [only] => format!("{only}:"),
                [first, rest @ ..] => format!("{first}: (+{})", rest.len()),
            },
        }
    }

    /// Return `(prefix, label_text, suffix)` for compact identicon rendering.
    pub fn compact_parts(
        &self,
    ) -> Option<(Option<String>, String, Option<String>)> {
        match self {
            Self::Items(items) => match items.as_slice() {
                [] => None,
                [(_, title)] => Some((None, title.clone(), None)),
                [(_, first), rest @ ..] => Some((
                    None,
                    first.clone(),
                    Some(format!(" (+{})", rest.len())),
                )),
            },
            Self::Tags(tags) => match tags.as_slice() {
                [] => None,
                [only] => Some((
                    Some(format!("{}:", only.tag_type())),
                    format_tag_label(only),
                    None,
                )),
                [first, rest @ ..] => Some((
                    Some(format!("{}:", first.tag_type())),
                    format_tag_label(first),
                    Some(format!(" (+{})", rest.len())),
                )),
            },
            Self::Types(_) => None,
        }
    }

    pub fn tooltip(&self) -> String {
        match self {
            Self::Items(items) => items
                .iter()
                .map(|(_, title)| title.as_str())
                .collect::<Vec<_>>()
                .join("\n"),
            Self::Tags(tags) => tags
                .iter()
                .map(format_tag_display)
                .collect::<Vec<_>>()
                .join("\n"),
            Self::Types(types) => types
                .iter()
                .map(|tag_type| format!("{tag_type}:"))
                .collect::<Vec<_>>()
                .join("\n"),
        }
    }

    pub fn matches_filter(&self, query: &str) -> bool {
        let needle = query.trim().to_ascii_lowercase();
        if needle.is_empty() {
            return true;
        }
        match self {
            Self::Items(items) => items
                .iter()
                .any(|(_, title)| title.to_ascii_lowercase().contains(&needle)),
            Self::Tags(tags) => tags.iter().any(|tag| {
                format_tag_display(tag)
                    .to_ascii_lowercase()
                    .contains(&needle)
                    || tag.to_string().to_ascii_lowercase().contains(&needle)
            }),
            Self::Types(types) => types.iter().any(|tag_type| {
                tag_type.to_string().to_ascii_lowercase().contains(&needle)
            }),
        }
    }

    pub fn payload(&self, id: StageId) -> Payload {
        let origin = Origin::Staged(id);
        match self {
            Self::Items(items) => {
                let ids = items.iter().map(|(item_id, _)| *item_id).collect();
                Payload::StagedItems(id, ids)
            }
            Self::Tags(tags) if tags.len() == 1 => {
                Payload::Tag(tags[0].clone(), origin)
            }
            Self::Tags(tags) => Payload::Tags(tags.clone(), origin),
            Self::Types(types) if types.len() == 1 => {
                Payload::Type(types[0].clone(), origin)
            }
            Self::Types(types) => Payload::Types(types.clone(), origin),
        }
    }
}

pub const STAGE_RANK_MAX: u8 = 15;
pub const STAGE_RANK_INITIAL: u8 = 10;
pub const STAGE_RANK_ADD: u8 = 10;
pub const STAGE_RANK_OPEN_THRESHOLD: u8 = 10;
pub const STAGE_RANK_RESCUE_TARGET: u8 = 13;
pub const STAGE_RANK_COLLAPSED_MIN: u8 = 7;

#[derive(Clone, Debug, PartialEq)]
pub struct StageEntry {
    pub id: StageId,
    pub staged: Staged,
    pub rank: u8,
    pub touched_seq: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StageClickOutcome {
    Missing,
    OpenPinned,
    BoostedOnly { new_rank: u8 },
    BoostedAndOpen { new_rank: u8 },
}
