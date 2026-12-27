//! Generic multi-selection and axis-aligned rectangle hit-test helpers.

use ttfm::{TagType, TypedTag};

/// Multi-selection state for rubberband drag selection on Tag or Type chips.
#[derive(Clone, Debug, PartialEq)]
pub struct ChipSelection<T> {
    selected: Vec<T>,
}

impl<T> Default for ChipSelection<T> {
    fn default() -> Self {
        Self {
            selected: Vec::new(),
        }
    }
}

pub type TagSelection = ChipSelection<TypedTag>;
pub type TypeSelection = ChipSelection<TagType>;

impl<T: Clone + PartialEq> ChipSelection<T> {
    pub fn items(&self) -> &[T] {
        &self.selected
    }

    pub fn is_empty(&self) -> bool {
        self.selected.is_empty()
    }

    pub fn contains(&self, item: &T) -> bool {
        self.selected.contains(item)
    }

    pub fn clear(&mut self) {
        self.selected.clear();
    }

    pub fn select_single(&mut self, item: T) {
        self.selected = vec![item];
    }

    pub fn set_items(&mut self, items: Vec<T>) {
        let mut unique = Vec::with_capacity(items.len());
        for item in items {
            if !unique.contains(&item) {
                unique.push(item);
            }
        }
        self.selected = unique;
    }

    pub fn remove(&mut self, item: &T) -> bool {
        let before = self.selected.len();
        self.selected.retain(|existing| existing != item);
        self.selected.len() != before
    }

    pub fn set_from_drag(&mut self, base: &[T], hits: &[T]) {
        let mut next = base.to_vec();
        for item in hits {
            if !next.contains(item) {
                next.push(item.clone());
            }
        }
        self.selected = next;
    }

    pub fn drag_targets(&self, dragged: &T) -> Vec<T> {
        if self.contains(dragged) {
            self.selected.clone()
        } else {
            vec![dragged.clone()]
        }
    }

    pub fn retain_in(&mut self, visible: &[T]) {
        self.selected.retain(|item| visible.contains(item));
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

pub fn rects_overlap(a: Rect, b: Rect) -> bool {
    a.left <= b.right
        && a.right >= b.left
        && a.top <= b.bottom
        && a.bottom >= b.top
}

#[cfg(test)]
mod tests {
    use super::{rects_overlap, Rect, TagSelection};
    use crate::domain::tags::parse_tag;

    fn tag(text: &str) -> ttfm::TypedTag {
        parse_tag(text).unwrap()
    }

    #[test]
    fn tag_selection_handles_rubberband_drag_targets_retain_and_clear() {
        let mut sel = TagSelection::default();
        assert!(sel.is_empty());

        sel.set_from_drag(&[tag("a:1")], &[tag("c:3"), tag("d:4")]);
        assert_eq!(sel.items(), &[tag("a:1"), tag("c:3"), tag("d:4")]);
        assert!(sel.contains(&tag("c:3")));
        assert_eq!(
            sel.drag_targets(&tag("a:1")),
            &[tag("a:1"), tag("c:3"), tag("d:4")]
        );
        assert_eq!(sel.drag_targets(&tag("b:2")), &[tag("b:2")]);

        sel.retain_in(&[tag("a:1"), tag("c:3")]);
        assert_eq!(sel.items(), &[tag("a:1"), tag("c:3")]);

        sel.set_items(vec![
            tag("project:selector"),
            tag("status:todo"),
            tag("project:selector"),
        ]);
        assert_eq!(sel.items(), &[tag("project:selector"), tag("status:todo")]);
        assert!(sel.remove(&tag("project:selector")));
        assert!(!sel.remove(&tag("project:selector")));
        assert_eq!(sel.items(), &[tag("status:todo")]);

        sel.select_single(tag("b:2"));
        assert_eq!(sel.items(), &[tag("b:2")]);

        sel.clear();
        assert!(sel.is_empty());
    }

    #[test]
    fn rects_overlap_detects_intersection() {
        let a = Rect {
            left: 10.0,
            top: 20.0,
            right: 50.0,
            bottom: 40.0,
        };
        let b = Rect {
            left: 45.0,
            top: 35.0,
            right: 80.0,
            bottom: 60.0,
        };
        let far = Rect {
            left: 100.0,
            top: 100.0,
            right: 120.0,
            bottom: 120.0,
        };
        assert!(rects_overlap(a, b));
        assert!(!rects_overlap(a, far));
    }
}
