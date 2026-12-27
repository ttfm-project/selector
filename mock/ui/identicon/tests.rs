use relm4::gtk;
use relm4::gtk::prelude::*;
use relm4::gtk::{cairo, gdk};

use super::{
    favorite_icon_widget, identicon_texture, item_card_tab_content,
    item_id_badge_content, label_identicon_widget, paint_identicon,
    paint_label_identicon, symbol_font_px, CompactTagChip, IDENTICON_SIZE,
    LABEL_ICON_CELL, LABEL_ICON_HEIGHT, LABEL_ICON_WIDTH,
};
use crate::model::favorites::FavoriteIcon;
use crate::model::identicon::{
    Identicon, LabelIdenticon, GRID, LABEL_ICON_COLS, LABEL_ICON_ROWS,
};

fn render_pixels(
    w: i32,
    h: i32,
    draw: impl FnOnce(&cairo::Context),
) -> Vec<u8> {
    let mut surface =
        cairo::ImageSurface::create(cairo::Format::ARgb32, w, h).unwrap();
    let cr = cairo::Context::new(&surface).unwrap();
    draw(&cr);
    drop(cr);
    let bytes = surface.data().unwrap().to_vec();
    bytes
}

fn pixel_argb(
    data: &[u8],
    width: usize,
    px: usize,
    py: usize,
) -> (u8, u8, u8, u8) {
    let off = (py * width + px) * 4;
    let val = u32::from_ne_bytes([
        data[off],
        data[off + 1],
        data[off + 2],
        data[off + 3],
    ]);
    (
        (val >> 24) as u8,
        (val >> 16) as u8,
        (val >> 8) as u8,
        val as u8,
    )
}

fn cell_argb(
    data: &[u8],
    width: usize,
    cell: usize,
    row: usize,
    col: usize,
) -> (u8, u8, u8, u8) {
    let px = col * cell + cell / 2;
    let py = row * cell + cell / 2;
    pixel_argb(data, width, px, py)
}

fn assert_rgb_close(actual: (u8, u8, u8, u8), expected: (u8, u8, u8)) {
    assert_eq!(actual.0, 255);
    assert!((i16::from(actual.1) - i16::from(expected.0)).abs() <= 1);
    assert!((i16::from(actual.2) - i16::from(expected.1)).abs() <= 1);
    assert!((i16::from(actual.3) - i16::from(expected.2)).abs() <= 1);
}

fn assert_cell_pair(filled: bool, c1: (u8, u8, u8, u8), c2: (u8, u8, u8, u8)) {
    if filled {
        assert_rgb_close(c1, (51, 102, 153));
        assert_rgb_close(c2, (230, 204, 179));
        assert_ne!(c1, c2);
    } else {
        assert_eq!(c1, (0, 0, 0, 0));
        assert_eq!(c2, (0, 0, 0, 0));
    }
}

#[test]
fn paint_identicon_uses_foreground_color_on_transparent_background() {
    let icon = Identicon::for_query("status:todo");
    let fg1 = gdk::RGBA::new(0.2, 0.4, 0.6, 1.0);
    let fg2 = gdk::RGBA::new(0.9, 0.8, 0.7, 1.0);
    let px1 = render_pixels(IDENTICON_SIZE, IDENTICON_SIZE, |cr| {
        paint_identicon(cr, (IDENTICON_SIZE, IDENTICON_SIZE), fg1, icon)
    });
    let px2 = render_pixels(IDENTICON_SIZE, IDENTICON_SIZE, |cr| {
        paint_identicon(cr, (IDENTICON_SIZE, IDENTICON_SIZE), fg2, icon)
    });
    let cell = IDENTICON_SIZE as usize / GRID;
    for row in 0..GRID {
        for col in 0..GRID {
            let c1 = cell_argb(&px1, IDENTICON_SIZE as usize, cell, row, col);
            let c2 = cell_argb(&px2, IDENTICON_SIZE as usize, cell, row, col);
            assert_cell_pair(icon.cells[row][col], c1, c2);
        }
    }
}

#[test]
fn paint_label_identicon_draws_3x5_foreground_on_transparent() {
    let icon = LabelIdenticon::for_text("2305843009213693952");
    let fg1 = gdk::RGBA::new(0.2, 0.4, 0.6, 1.0);
    let fg2 = gdk::RGBA::new(0.9, 0.8, 0.7, 1.0);
    let (w, h) = (LABEL_ICON_WIDTH, LABEL_ICON_HEIGHT);
    let px1 =
        render_pixels(w, h, |cr| paint_label_identicon(cr, (w, h), fg1, icon));
    let px2 =
        render_pixels(w, h, |cr| paint_label_identicon(cr, (w, h), fg2, icon));
    let cell = LABEL_ICON_CELL as usize;
    for row in 0..LABEL_ICON_ROWS {
        for col in 0..LABEL_ICON_COLS {
            let c1 = cell_argb(&px1, w as usize, cell, row, col);
            let c2 = cell_argb(&px2, w as usize, cell, row, col);
            assert_cell_pair(icon.cells[row][col], c1, c2);
        }
    }
    let bottom_y = h as usize - 1;
    for px in 0..w as usize {
        let c1 = pixel_argb(&px1, w as usize, px, bottom_y);
        let c2 = pixel_argb(&px2, w as usize, px, bottom_y);
        assert_cell_pair(true, c1, c2);
    }
}

fn run_compact_tag_chip_unit() {
    let icon = label_identicon_widget("long_label_value");
    assert!(icon.has_css_class("label-identicon"));
    assert!(icon.has_css_class("identicon"));
    assert_eq!(icon.content_width(), LABEL_ICON_WIDTH);
    assert_eq!(icon.content_height(), LABEL_ICON_HEIGHT);

    let chip = CompactTagChip::new(
        Some("parentdir:"),
        "/very/long/directory/path/for/chip/test",
        None,
        "parentdir:/very/long/directory/path/for/chip/test",
        "parentdir:/very/long/directory/path/for/chip/test",
        "tag-chip",
    );
    assert!(chip.full_widget().is_visible());
    assert!(!chip.compact_box.is_visible());
    assert!(chip.slot.compact_width < chip.slot.full_width);

    chip.apply_max_width(chip.slot.full_width + 20);
    assert!(chip.full_widget().is_visible());
    assert!(!chip.compact_box.is_visible());

    chip.apply_max_width(chip.slot.full_width - 10);
    assert!(!chip.full_widget().is_visible());
    assert!(chip.compact_box.is_visible());

    let file_id_chip = CompactTagChip::new(
        Some("file_id:"),
        "12345",
        None,
        "file_id:12345",
        "file_id:12345",
        "tag-chip",
    );
    assert!(file_id_chip.slot.always_compact);
    assert!(!file_id_chip.full_widget().is_visible());
    assert!(file_id_chip.compact_box.is_visible());
    file_id_chip.apply_max_width(1000);
    assert!(!file_id_chip.full_widget().is_visible());
    assert!(file_id_chip.compact_box.is_visible());

    let wild_file_id = CompactTagChip::new(
        Some("file_id:"),
        "*",
        None,
        "file_id:*",
        "file_id:*",
        "tag-chip",
    );
    assert!(!wild_file_id.slot.always_compact);
    assert!(wild_file_id.full_widget().is_visible());
    assert!(!wild_file_id.compact_box.is_visible());

    let find_widgets = |root: &gtk::Widget| -> Vec<gtk::Widget> {
        let mut found = vec![root.clone()];
        let mut idx = 0;
        while idx < found.len() {
            let mut child = found[idx].first_child();
            while let Some(w) = child {
                child = w.next_sibling();
                found.push(w);
            }
            idx += 1;
        }
        found
    };

    for (prefix, label, expected_icon, expected_num) in [
        ("item_id:", "File(1)", "text-x-generic-symbolic", "1"),
        ("item_id:", "User(2)", "avatar-default-symbolic", "2"),
        ("item_id:", "Sys(3)", "emblem-system-symbolic", "3"),
        ("item_id:", "Plg(4)", "application-x-addon-symbolic", "4"),
        ("filelink:", "File(5)", "text-x-generic-symbolic", "5"),
    ] {
        let full = format!("{prefix}{label}");
        let id_chip = CompactTagChip::new(
            Some(prefix),
            label,
            None,
            &full,
            &full,
            "tag-chip",
        );
        assert!(!id_chip.slot.always_compact);
        assert!(id_chip.full_widget().is_visible());
        assert!(!id_chip.compact_box.is_visible());

        let all = find_widgets(id_chip.full_widget());
        let img = all
            .iter()
            .filter(|w| w.has_css_class("origin-id-icon"))
            .find_map(|w| w.downcast_ref::<gtk::Image>())
            .expect("origin-id-icon must exist");
        assert_eq!(img.icon_name().as_deref(), Some(expected_icon));
        let labels: Vec<String> = all
            .iter()
            .filter(|w| w.is_visible())
            .filter_map(|w| w.downcast_ref::<gtk::Label>())
            .map(|l| l.label().to_string())
            .collect();
        assert!(labels.contains(&expected_num.to_string()), "{labels:?}");

        if prefix == "item_id:" && label == "File(1)" {
            let wrapped = format!("n({full})");
            id_chip.set_display(&wrapped, &wrapped);
            let after = find_widgets(id_chip.full_widget());
            assert!(after.iter().any(|w| w.has_css_class("origin-id-icon")));
            let texts: Vec<String> = after
                .iter()
                .filter(|w| w.is_visible())
                .filter_map(|w| w.downcast_ref::<gtk::Label>())
                .map(|l| l.label().to_string())
                .collect();
            assert!(texts.contains(&"n(item_id:".to_string()), "{texts:?}");
            assert!(texts.contains(&")".to_string()), "{texts:?}");
            assert!(texts.contains(&"1".to_string()), "{texts:?}");
        }
    }

    for wild in ["*", "File(*)"] {
        let full = format!("item_id:{wild}");
        let wild_chip = CompactTagChip::new(
            Some("item_id:"),
            wild,
            None,
            &full,
            &full,
            "tag-chip",
        );
        assert!(!wild_chip.slot.always_compact);
        assert!(wild_chip.full_widget().is_visible());
        assert!(!wild_chip.compact_box.is_visible());
        let has_origin_icon = find_widgets(wild_chip.full_widget())
            .into_iter()
            .any(|w| w.has_css_class("origin-id-icon"));
        assert!(!has_origin_icon, "{wild} must stay plain text");
    }
}

#[test]
fn compact_tag_chip_switches_between_full_and_identicon_by_width() {
    crate::on_gtk_thread(run_compact_tag_chip_unit);
}

#[test]
fn favorite_icon_widget_renders_theme_symbol_and_auto_variants() {
    crate::on_gtk_thread(|| {
        let theme = favorite_icon_widget(
            &FavoriteIcon::Theme("starred-symbolic".into()),
            16,
        );
        let img = theme.downcast::<gtk::Image>().unwrap();
        assert_eq!(img.pixel_size(), 16);

        let sym = favorite_icon_widget(&FavoriteIcon::Symbol("★".into()), 16);
        let lbl = sym.downcast::<gtk::Label>().unwrap();
        assert_eq!(lbl.label(), "★");
        assert_eq!(lbl.size_request(), (16, 16));

        let auto = favorite_icon_widget(
            &FavoriteIcon::Auto(Identicon::for_query("status:todo")),
            16,
        );
        let area = auto.downcast::<gtk::DrawingArea>().unwrap();
        assert_eq!(area.content_width(), 16);
    });
}

#[test]
fn identicon_texture_paints_cells_and_transparent_background() {
    let icon = Identicon::for_query("status:todo");
    let fg = gdk::RGBA::new(0.2, 0.4, 0.6, 1.0);
    let tex = identicon_texture(icon, 15, fg);
    assert_eq!(tex.width(), 15);
    assert_eq!(tex.height(), 15);
    let mut buf = vec![0_u8; 15 * 15 * 4];
    tex.download(&mut buf, 15 * 4);
    for row in 0..GRID {
        for col in 0..GRID {
            let px = col * 3 + 1;
            let py = row * 3 + 1;
            let off = (py * 15 + px) * 4;
            let actual = [buf[off], buf[off + 1], buf[off + 2], buf[off + 3]];
            if icon.cells[row][col] {
                // Texture::download writes native ARGB32 (BGRA on LE).
                assert_eq!(actual, [153, 102, 51, 255]);
            } else {
                assert_eq!(actual, [0, 0, 0, 0]);
            }
        }
    }
}

#[test]
fn symbol_font_px_scales_with_icon_size_and_applies_pango_attr() {
    assert_eq!(symbol_font_px(16), 12);
    assert_eq!(symbol_font_px(24), 19);
    assert_eq!(symbol_font_px(32), 25);
    assert_eq!(symbol_font_px(40), 32);
    assert_eq!(symbol_font_px(64), 51);

    crate::on_gtk_thread(|| {
        let size_of = |px: i32| -> (i32, bool) {
            let w =
                favorite_icon_widget(&FavoriteIcon::Symbol("🔥".into()), px);
            let lbl = w.downcast::<gtk::Label>().unwrap();
            let attrs = lbl.attributes().expect("symbol must set attrs");
            let iter = attrs.iterator();
            iter.attrs()
                .into_iter()
                .find_map(|attr| {
                    let sz = attr.downcast_ref::<gtk::pango::AttrSize>()?;
                    Some((sz.size(), sz.absolute()))
                })
                .expect("symbol label must carry AttrSize")
        };

        let (small_sz, small_abs) = size_of(16);
        let (large_sz, large_abs) = size_of(40);
        assert!(small_abs && large_abs);
        assert_eq!(small_sz, 12 * gtk::pango::SCALE);
        assert_eq!(large_sz, 32 * gtk::pango::SCALE);
        assert!(large_sz > small_sz);
    });
}

#[test]
fn item_id_badge_content_overrides_icons_and_styles_origin_offset() {
    use ttfm::types::{ItemId, SType};
    use ttfm::{Item, ItemKind, Origin, TypedTag};

    crate::on_gtk_thread(|| {
        let mk = |origin: Origin, off: i64, kind: ItemKind| {
            Item::new_empty(ItemId::Stored(origin.block_lo() + off), kind)
        };
        let vol = Item::new_empty(ItemId::Volatile(0), ItemKind::Tag);
        let vol_w = item_id_badge_content(&vol, false, 15);
        assert!(vol_w.has_css_class("origin-id-volatile"));
        let vol_img = vol_w.first_child().and_downcast::<gtk::Image>().unwrap();
        assert!(vol_img.gicon().is_some());
        assert_eq!(vol_img.pixel_size(), 15);
        let vol_num =
            vol_img.next_sibling().and_downcast::<gtk::Label>().unwrap();
        assert_eq!(vol_num.text(), "~");
        assert!(vol_num.has_css_class("origin-id-num"));
        assert!(vol_num.next_sibling().is_none());

        let vol_stack_w = item_id_badge_content(&vol, true, 15);
        assert!(vol_stack_w.has_css_class("origin-id-volatile"));
        let vol_ell = vol_stack_w
            .first_child()
            .unwrap()
            .next_sibling()
            .unwrap()
            .next_sibling()
            .and_downcast::<gtk::Label>()
            .unwrap();
        assert!(vol_ell.has_css_class("origin-id-ellipsis"));
        assert_eq!(vol_ell.text(), "...");

        let mut vol_search_tag =
            Item::new_empty(ItemId::Volatile(1), ItemKind::Volatile);
        vol_search_tag
            .tags
            .push(TypedTag::new(SType::Type, "tag"), Origin::Builtin);
        let vst_w = item_id_badge_content(&vol_search_tag, false, 15);
        assert!(vst_w.has_css_class("origin-id-volatile"));
        let vst_img = vst_w.first_child().and_downcast::<gtk::Image>().unwrap();
        assert!(vst_img.gicon().is_some());

        let mut vol_search_type =
            Item::new_empty(ItemId::Volatile(2), ItemKind::Volatile);
        vol_search_type
            .tags
            .push(TypedTag::new(SType::Type, "type"), Origin::Builtin);
        let vsy_w = item_id_badge_content(&vol_search_type, false, 15);
        assert!(vsy_w.has_css_class("origin-id-volatile"));
        let vsy_img = vsy_w.first_child().and_downcast::<gtk::Image>().unwrap();
        assert!(vsy_img.gicon().is_some());

        let vol_plain =
            Item::new_empty(ItemId::Volatile(3), ItemKind::Volatile);
        let vp_w = item_id_badge_content(&vol_plain, false, 15);
        assert!(vp_w.has_css_class("origin-id-volatile"));
        let vp_img = vp_w.first_child().and_downcast::<gtk::Image>().unwrap();
        assert_eq!(
            vp_img.icon_name().as_deref(),
            Some("text-x-generic-symbolic")
        );

        let mut dir = mk(Origin::File, 1, ItemKind::File);
        dir.tags
            .push(TypedTag::new(SType::IsDir, "true"), Origin::Builtin);
        let dir_w = item_id_badge_content(&dir, false, 12);
        assert!(!dir_w.has_css_class("origin-id-volatile"));
        let dir_img = dir_w.first_child().and_downcast::<gtk::Image>().unwrap();
        assert_eq!(dir_img.icon_name().as_deref(), Some("folder-symbolic"));
        assert_eq!(dir_img.pixel_size(), 12);

        let tag = mk(Origin::User, 3, ItemKind::Tag);
        let tag_w = item_id_badge_content(&tag, true, 13);
        let tag_img = tag_w.first_child().and_downcast::<gtk::Image>().unwrap();
        assert!(tag_img.gicon().is_some());
        let tag_num =
            tag_img.next_sibling().and_downcast::<gtk::Label>().unwrap();
        assert_eq!(tag_num.text(), "3");
        assert!(tag_num.has_css_class("origin-id-num"));
        assert!(tag_num.has_css_class("origin-id-num-user"));
        let ell = tag_num.next_sibling().and_downcast::<gtk::Label>().unwrap();
        assert!(ell.has_css_class("origin-id-ellipsis"));
        assert_eq!(ell.text(), "...");

        let ty = mk(Origin::Plugin, 4, ItemKind::Type);
        let ty_w = item_id_badge_content(&ty, false, 12);
        let ty_num = ty_w
            .first_child()
            .unwrap()
            .next_sibling()
            .and_downcast::<gtk::Label>()
            .unwrap();
        assert!(ty_num.has_css_class("origin-id-num-plugin"));
        assert!(ty_num.next_sibling().is_none());

        let sys = mk(Origin::Builtin, 5, ItemKind::Item);
        let sys_w = item_id_badge_content(&sys, false, 12);
        let sys_num = sys_w
            .first_child()
            .unwrap()
            .next_sibling()
            .and_downcast::<gtk::Label>()
            .unwrap();
        assert!(sys_num.has_css_class("origin-id-num-builtin"));
    });
}

#[test]
fn item_card_tab_content_renders_icon_only_without_numeric_offset() {
    use ttfm::types::{ItemId, SType};
    use ttfm::{Item, ItemKind, Origin, TypedTag};

    crate::on_gtk_thread(|| {
        let mk = |origin: Origin, off: i64, kind: ItemKind| {
            Item::new_empty(ItemId::Stored(origin.block_lo() + off), kind)
        };
        let vol = Item::new_empty(ItemId::Volatile(0), ItemKind::Tag);
        let vol_row = item_card_tab_content(&vol, 14);
        assert!(vol_row.has_css_class("origin-id-volatile"));
        let vol_img = vol_row
            .first_child()
            .and_downcast::<gtk::Image>()
            .expect("volatile tab must have icon");
        assert!(vol_img.gicon().is_some());
        assert_eq!(vol_img.pixel_size(), 14);
        assert!(vol_img.next_sibling().is_none());

        let mut dir = mk(Origin::File, 1, ItemKind::File);
        dir.tags
            .push(TypedTag::new(SType::IsDir, "true"), Origin::Builtin);
        let file = mk(Origin::File, 2, ItemKind::File);
        let user = mk(Origin::User, 3, ItemKind::Item);
        let tag = mk(Origin::User, 4, ItemKind::Tag);
        let ty = mk(Origin::User, 5, ItemKind::Type);

        for (item, px, expected_theme) in [
            (&dir, 14, Some("folder-symbolic")),
            (&file, 12, Some("text-x-generic-symbolic")),
            (&user, 14, Some("avatar-default-symbolic")),
            (&tag, 14, None),
            (&ty, 14, None),
        ] {
            let row = item_card_tab_content(item, px);
            assert!(!row.has_css_class("origin-id-volatile"));
            let img = row
                .first_child()
                .and_downcast::<gtk::Image>()
                .expect("first child must be icon");
            assert!(img.has_css_class("origin-id-icon"));
            assert_eq!(img.pixel_size(), px);
            assert_eq!(img.icon_name().as_deref(), expected_theme);
            assert!(
                img.next_sibling().is_none(),
                "item card tab must omit numeric label"
            );
        }
    });
}
