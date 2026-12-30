use std::cell::Cell;

use relm4::gtk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;
use relm4::gtk::subclass::prelude::*;

fn wrap_row_items(
    sizes: &[(i32, i32)],
    max_width: i32,
    col_spacing: i32,
    single_per_row: bool,
) -> Vec<(i32, Vec<(i32, i32, i32)>)> {
    if sizes.is_empty() {
        return Vec::new();
    }
    let mut rows = Vec::new();
    let mut row: Vec<(i32, i32, i32)> = Vec::new();
    let mut x = 0;
    let mut row_h = 0;

    for &(w, h) in sizes {
        let next_x = if row.is_empty() { 0 } else { x + col_spacing };
        let wraps = !row.is_empty()
            && (single_per_row || (max_width > 0 && next_x + w > max_width));
        if wraps {
            rows.push((row_h, std::mem::take(&mut row)));
            row_h = 0;
            x = 0;
        }
        let item_x = if row.is_empty() { 0 } else { x + col_spacing };
        row.push((item_x, w, h));
        x = item_x + w;
        row_h = row_h.max(h);
    }
    if !row.is_empty() {
        rows.push((row_h, row));
    }
    rows
}

fn layout_wrap_items_with_align(
    sizes: &[(i32, i32)],
    max_width: i32,
    col_spacing: i32,
    row_spacing: i32,
    center_rows: bool,
    single_per_row: bool,
) -> (Vec<(i32, i32, i32, i32)>, i32) {
    let rows = wrap_row_items(sizes, max_width, col_spacing, single_per_row);
    if rows.is_empty() {
        return (Vec::new(), 0);
    }
    let mut placed = Vec::with_capacity(sizes.len());
    let mut y = 0;
    for (idx, (row_h, row)) in rows.into_iter().enumerate() {
        if idx > 0 {
            y += row_spacing;
        }
        flush_row(&row, y, row_h, max_width, center_rows, &mut placed);
        y += row_h;
    }
    (placed, y)
}

/// Compute wrapped `(x, y, w, h)` positions and total height for items.
#[cfg(test)]
pub fn layout_wrap_items(
    sizes: &[(i32, i32)],
    max_width: i32,
    col_spacing: i32,
    row_spacing: i32,
) -> (Vec<(i32, i32, i32, i32)>, i32) {
    layout_wrap_items_with_align(
        sizes,
        max_width,
        col_spacing,
        row_spacing,
        false,
        false,
    )
}

/// Compute wrapped `(x, y, w, h)` positions with each row centered.
#[cfg(test)]
pub fn layout_wrap_items_centered(
    sizes: &[(i32, i32)],
    max_width: i32,
    col_spacing: i32,
    row_spacing: i32,
) -> (Vec<(i32, i32, i32, i32)>, i32) {
    layout_wrap_items_with_align(
        sizes,
        max_width,
        col_spacing,
        row_spacing,
        true,
        false,
    )
}

/// Count how many wrapped items fit within `max_height` (at least 1 row).
#[cfg(test)]
pub fn visible_count_within_height(
    sizes: &[(i32, i32)],
    max_width: i32,
    max_height: i32,
    col_spacing: i32,
    row_spacing: i32,
) -> usize {
    visible_count_within_height_mode(
        sizes,
        max_width,
        max_height,
        col_spacing,
        row_spacing,
        false,
    )
}

fn visible_count_within_height_mode(
    sizes: &[(i32, i32)],
    max_width: i32,
    max_height: i32,
    col_spacing: i32,
    row_spacing: i32,
    single_per_row: bool,
) -> usize {
    let mut count = 0;
    let mut y = 0;
    let rows = wrap_row_items(sizes, max_width, col_spacing, single_per_row);
    for (idx, (row_h, row)) in rows.into_iter().enumerate() {
        let next_y = if idx == 0 {
            row_h
        } else {
            y + row_spacing + row_h
        };
        if idx > 0 && next_y > max_height {
            break;
        }
        count += row.len();
        y = next_y;
    }
    count
}

fn flush_row(
    row: &[(i32, i32, i32)],
    row_y: i32,
    row_h: i32,
    max_width: i32,
    center_rows: bool,
    out: &mut Vec<(i32, i32, i32, i32)>,
) {
    let row_w = row.last().map_or(0, |&(x, w, _)| x + w);
    let offset_x = if center_rows && max_width > 0 {
        ((max_width - row_w) / 2).max(0)
    } else {
        0
    };
    for &(x, w, h) in row {
        let item_y = row_y + (row_h - h).max(0) / 2;
        out.push((offset_x + x, item_y, w, h));
    }
}

fn visible_children(widget: &gtk::Widget) -> Vec<gtk::Widget> {
    let mut children = Vec::new();
    let mut cur = widget.first_child();
    while let Some(child) = cur {
        cur = child.next_sibling();
        if child.should_layout() {
            children.push(child);
        }
    }
    children
}

fn measure_wrapped_children(
    children: &[gtk::Widget],
    for_width: i32,
) -> Vec<(i32, i32)> {
    children
        .iter()
        .map(|child| {
            let (min_w, nat_w, _, _) =
                child.measure(gtk::Orientation::Horizontal, -1);
            let w = if for_width > 0 {
                nat_w.min(for_width.max(min_w))
            } else {
                nat_w
            };
            let (min_h, nat_h, _, _) =
                child.measure(gtk::Orientation::Vertical, w);
            (w, nat_h.max(min_h))
        })
        .collect()
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct WrapLayout {
        pub col_spacing: Cell<i32>,
        pub row_spacing: Cell<i32>,
        pub center_rows: Cell<bool>,
        pub single_per_row: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for WrapLayout {
        const NAME: &'static str = "SelectorWrapLayout";
        type Type = super::WrapLayout;
        type ParentType = gtk::LayoutManager;
    }

    impl ObjectImpl for WrapLayout {}

    impl LayoutManagerImpl for WrapLayout {
        fn request_mode(&self, _widget: &gtk::Widget) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(
            &self,
            widget: &gtk::Widget,
            orientation: gtk::Orientation,
            for_size: i32,
        ) -> (i32, i32, i32, i32) {
            let children = visible_children(widget);
            if children.is_empty() {
                return (0, 0, -1, -1);
            }
            let col_spacing = self.col_spacing.get();
            let row_spacing = self.row_spacing.get();
            if orientation == gtk::Orientation::Horizontal {
                let gaps = col_spacing * (children.len() as i32 - 1);
                let nat: i32 = children
                    .iter()
                    .map(|c| c.measure(gtk::Orientation::Horizontal, -1).1)
                    .sum();
                return (0, nat + gaps, -1, -1);
            }
            if for_size < 0 {
                let mut min_h = 0;
                let mut nat_h = 0;
                for child in &children {
                    let (c_min, c_nat, _, _) =
                        child.measure(gtk::Orientation::Vertical, -1);
                    min_h = min_h.max(c_min);
                    nat_h = nat_h.max(c_nat);
                }
                return (min_h, nat_h, -1, -1);
            }
            let sizes = measure_wrapped_children(&children, for_size);
            let (_, total_h) = layout_wrap_items_with_align(
                &sizes,
                for_size,
                col_spacing,
                row_spacing,
                false,
                self.single_per_row.get(),
            );
            (total_h, total_h, -1, -1)
        }

        fn allocate(
            &self,
            widget: &gtk::Widget,
            width: i32,
            _height: i32,
            _baseline: i32,
        ) {
            let children = visible_children(widget);
            if children.is_empty() {
                return;
            }
            let sizes = measure_wrapped_children(&children, width);
            let (rects, _) = layout_wrap_items_with_align(
                &sizes,
                width,
                self.col_spacing.get(),
                self.row_spacing.get(),
                self.center_rows.get(),
                self.single_per_row.get(),
            );
            for (child, (x, y, w, h)) in children.into_iter().zip(rects) {
                child.size_allocate(&gtk::Allocation::new(x, y, w, h), -1);
            }
        }
    }

    #[derive(Default)]
    pub struct WrapBox;

    #[glib::object_subclass]
    impl ObjectSubclass for WrapBox {
        const NAME: &'static str = "SelectorWrapBox";
        type Type = super::WrapBox;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for WrapBox {
        fn dispose(&self) {
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for WrapBox {}
}

glib::wrapper! {
    /// Layout manager that packs children horizontally and wraps lines.
    pub struct WrapLayout(ObjectSubclass<imp::WrapLayout>)
        @extends gtk::LayoutManager;
}

impl WrapLayout {
    pub fn new(col_spacing: i32, row_spacing: i32) -> Self {
        let obj: Self = glib::Object::new();
        obj.imp().col_spacing.set(col_spacing);
        obj.imp().row_spacing.set(row_spacing);
        obj
    }

    pub fn new_centered(col_spacing: i32, row_spacing: i32) -> Self {
        let obj = Self::new(col_spacing, row_spacing);
        obj.imp().center_rows.set(true);
        obj
    }
}

glib::wrapper! {
    /// Flow container packing variable-width children without uniform columns.
    pub struct WrapBox(ObjectSubclass<imp::WrapBox>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl WrapBox {
    pub fn new(col_spacing: i32, row_spacing: i32) -> Self {
        let obj: Self = glib::Object::new();
        obj.set_layout_manager(Some(WrapLayout::new(col_spacing, row_spacing)));
        obj.add_css_class("chip-wrap");
        obj.set_halign(gtk::Align::Fill);
        obj.set_hexpand(true);
        obj.set_valign(gtk::Align::Start);
        obj
    }

    pub fn new_centered(col_spacing: i32, row_spacing: i32) -> Self {
        let obj: Self = glib::Object::new();
        obj.set_layout_manager(Some(WrapLayout::new_centered(
            col_spacing,
            row_spacing,
        )));
        obj.add_css_class("chip-wrap");
        obj.set_halign(gtk::Align::Fill);
        obj.set_hexpand(true);
        obj.set_valign(gtk::Align::Start);
        obj
    }

    pub fn set_single_per_row(&self, single: bool) {
        if let Some(layout) = self
            .layout_manager()
            .and_then(|lm| lm.downcast::<WrapLayout>().ok())
        {
            if layout.imp().single_per_row.replace(single) != single {
                self.queue_resize();
            }
        }
    }

    pub fn append(&self, child: &impl IsA<gtk::Widget>) {
        child.set_parent(self);
    }

    pub fn remove_all(&self) {
        while let Some(child) = self.first_child() {
            child.unparent();
        }
    }

    /// Return all child widgets in insertion order regardless of visibility.
    pub fn all_children(&self) -> Vec<gtk::Widget> {
        let mut children = Vec::new();
        let mut cur = self.first_child();
        while let Some(child) = cur {
            cur = child.next_sibling();
            children.push(child);
        }
        children
    }

    /// Count items that fit within `max_height` rows at `max_width`.
    pub fn count_within_height(
        &self,
        max_width: i32,
        max_height: i32,
    ) -> usize {
        let children = self.all_children();
        if children.is_empty() {
            return 0;
        }
        let was_visible: Vec<bool> =
            children.iter().map(|c| c.is_visible()).collect();
        for child in &children {
            if !child.is_visible() {
                child.set_visible(true);
            }
        }
        let sizes = measure_wrapped_children(&children, max_width);
        for (child, vis) in children.iter().zip(was_visible) {
            if !vis {
                child.set_visible(false);
            }
        }
        let Some(layout) = self
            .layout_manager()
            .and_then(|lm| lm.downcast::<WrapLayout>().ok())
        else {
            return children.len();
        };
        visible_count_within_height_mode(
            &sizes,
            max_width,
            max_height,
            layout.imp().col_spacing.get(),
            layout.imp().row_spacing.get(),
            layout.imp().single_per_row.get(),
        )
    }
}

#[cfg(test)]
mod tests {
    use relm4::gtk;
    use relm4::gtk::prelude::*;

    use super::{layout_wrap_items, visible_count_within_height, WrapBox};

    #[test]
    fn layout_wrap_items_packs_variable_widths_and_centers_rows() {
        assert_eq!(layout_wrap_items(&[], 200, 6, 6), (Vec::new(), 0));

        let fits = [(30, 20), (40, 20), (25, 20), (35, 20)];
        let (rects, total_h) = layout_wrap_items(&fits, 200, 6, 6);
        assert_eq!(total_h, 20);
        assert_eq!(
            rects,
            vec![
                (0, 0, 30, 20),
                (36, 0, 40, 20),
                (82, 0, 25, 20),
                (113, 0, 35, 20)
            ]
        );

        let mixed = [(50, 16), (60, 24), (70, 20), (150, 20), (40, 20)];
        let (rects, total_h) = layout_wrap_items(&mixed, 130, 6, 8);
        assert_eq!(total_h, 24 + 8 + 20 + 8 + 20 + 8 + 20);
        assert_eq!(
            rects,
            vec![
                (0, 4, 50, 16),
                (56, 0, 60, 24),
                (0, 32, 70, 20),
                (0, 60, 150, 20),
                (0, 88, 40, 20),
            ]
        );
    }

    #[test]
    fn wrap_box_allocates_natural_widths_and_removes_children() {
        crate::on_gtk_thread(|| {
            let wrap = WrapBox::new(6, 6);
            assert!(wrap.has_css_class("chip-wrap"));

            let short_a = gtk::Label::new(Some("a"));
            let short_b = gtk::Label::new(Some("bb"));
            let short_c = gtk::Label::new(Some("ccc"));
            let long = gtk::Label::new(Some("very_long_chip_label_text_here"));
            for w in [&short_a, &short_b, &short_c, &long] {
                wrap.append(w);
            }

            let box_root = gtk::Box::new(gtk::Orientation::Vertical, 0);
            box_root.append(&wrap);
            let _win = crate::test_window(360, 240, &box_root);
            let ctx = gtk::glib::MainContext::default();
            while ctx.iteration(false) {}

            assert!(short_a.width() > 0);
            assert!(short_a.width() < long.width());
            assert!(short_b.width() < long.width());
            let y_of = |w: &gtk::Label| {
                w.compute_point(&wrap, &gtk::graphene::Point::zero())
                    .unwrap()
                    .y()
            };
            assert!((y_of(&short_a) - y_of(&short_b)).abs() < 1.0);
            assert!((y_of(&short_b) - y_of(&short_c)).abs() < 1.0);

            wrap.remove_all();
            assert!(wrap.first_child().is_none());
        });
    }

    #[test]
    fn visible_count_within_height_caps_rows_and_keeps_first_row() {
        assert_eq!(visible_count_within_height(&[], 200, 100, 6, 6), 0);

        let rows = [(60, 20), (60, 20), (60, 20), (60, 20), (60, 20), (60, 20)];
        // At max_width=130, col_spacing=6 -> 2 items/row (3 rows total).
        // Heights: row0=20, row1=46, row2=72.
        assert_eq!(visible_count_within_height(&rows, 130, 80, 6, 6), 6);
        assert_eq!(visible_count_within_height(&rows, 130, 72, 6, 6), 6);
        assert_eq!(visible_count_within_height(&rows, 130, 71, 6, 6), 4);
        assert_eq!(visible_count_within_height(&rows, 130, 45, 6, 6), 2);
        // Even if max_height < first row height, keep at least the first row.
        assert_eq!(visible_count_within_height(&rows, 130, 5, 6, 6), 2);
    }

    #[test]
    fn wrap_box_count_within_height_ignores_hidden_child_state() {
        crate::on_gtk_thread(|| {
            let wrap = WrapBox::new(6, 6);
            let labels: Vec<gtk::Label> = (0..12)
                .map(|i| gtk::Label::new(Some(&format!("chip_{i:02}_item"))))
                .collect();
            for label in &labels {
                wrap.append(label);
            }
            let box_root = gtk::Box::new(gtk::Orientation::Vertical, 0);
            box_root.append(&wrap);
            let _win = crate::test_window(220, 240, &box_root);
            let ctx = gtk::glib::MainContext::default();
            while ctx.iteration(false) {}

            assert_eq!(wrap.all_children().len(), 12);
            let row_h = labels[0].height().max(1);
            let cap_when_visible = wrap.count_within_height(200, row_h * 2 + 6);
            assert!(cap_when_visible > 0 && cap_when_visible < 12);

            for child in wrap.all_children().into_iter().skip(cap_when_visible)
            {
                child.set_visible(false);
            }
            let cap_when_hidden = wrap.count_within_height(200, row_h * 2 + 6);
            assert_eq!(cap_when_hidden, cap_when_visible);
        });
    }

    #[test]
    fn layout_wrap_items_centered_offsets_each_row_horizontally() {
        let sizes = [(60, 20), (40, 20), (120, 20)];
        let (left, h_left) = layout_wrap_items(&sizes, 200, 10, 8);
        assert_eq!(left[0], (0, 0, 60, 20));
        assert_eq!(left[1], (70, 0, 40, 20));
        assert_eq!(left[2], (0, 28, 120, 20));
        assert_eq!(h_left, 48);

        let (centered, h_center) =
            super::layout_wrap_items_centered(&sizes, 200, 10, 8);
        // Row 1 width = 60 + 10 + 40 = 110 -> offset = (200 - 110) / 2 = 45
        assert_eq!(centered[0], (45, 0, 60, 20));
        assert_eq!(centered[1], (115, 0, 40, 20));
        // Row 2 width = 120 -> offset = (200 - 120) / 2 = 40
        assert_eq!(centered[2], (40, 28, 120, 20));
        assert_eq!(h_center, 48);
    }

    #[test]
    fn wrap_box_single_per_row_places_each_child_on_its_own_row() {
        crate::on_gtk_thread(|| {
            let wrap = WrapBox::new(6, 6);
            wrap.set_single_per_row(true);
            let a = gtk::Label::new(Some("a:1"));
            let b = gtk::Label::new(Some("b:2"));
            let c = gtk::Label::new(Some("c:3"));
            for w in [&a, &b, &c] {
                wrap.append(w);
            }
            let box_root = gtk::Box::new(gtk::Orientation::Vertical, 0);
            box_root.append(&wrap);
            let _win = crate::test_window(360, 240, &box_root);
            let ctx = gtk::glib::MainContext::default();
            while ctx.iteration(false) {}

            let y_of = |w: &gtk::Label| {
                w.compute_point(&wrap, &gtk::graphene::Point::zero())
                    .unwrap()
                    .y()
            };
            assert!(y_of(&b) > y_of(&a) + 1.0);
            assert!(y_of(&c) > y_of(&b) + 1.0);
        });
    }
}
