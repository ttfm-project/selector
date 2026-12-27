use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::prelude::*;
use relm4::gtk::{gdk, glib, pango};
use ttfm::types::ItemId;
use ttfm::Item;

use crate::browser::prefs::{
    clamp_thumb_text_font_size, target_bucket_px, THUMB_TEXT_FONT_SIZE_DEFAULT,
};
use crate::browser::thumbnail::{
    thumb_source_for, ThumbCache, ThumbData, ThumbRequest, ThumbResult,
    ThumbSource, ThumbWorker,
};
use crate::domain::tags::icon_name;
use crate::kit::clear;

const TEXTURE_CACHE_MAX_ENTRIES: usize = 128;

type TextureCacheKey = (ItemId, Option<i64>, i32, i32);

struct TextureCacheEntry {
    texture: gdk::Texture,
    last_used: u64,
}

#[derive(Default)]
struct TextureCache {
    entries: HashMap<TextureCacheKey, TextureCacheEntry>,
    tick: u64,
}

impl TextureCache {
    fn get_or_create(
        &mut self,
        key: TextureCacheKey,
        pixels: &[u8],
        rowstride: i32,
    ) -> gdk::Texture {
        self.tick = self.tick.wrapping_add(1);
        let tick = self.tick;
        if let Some(entry) = self.entries.get_mut(&key) {
            entry.last_used = tick;
            return entry.texture.clone();
        }
        let (_, _, width, height) = key;
        let bytes = glib::Bytes::from(pixels);
        let texture: gdk::Texture = gdk::MemoryTexture::new(
            width,
            height,
            gdk::MemoryFormat::R8g8b8a8,
            &bytes,
            rowstride as usize,
        )
        .upcast();
        while self.entries.len() >= TEXTURE_CACHE_MAX_ENTRIES {
            let Some(oldest_key) = self
                .entries
                .iter()
                .min_by_key(|(_, e)| e.last_used)
                .map(|(k, _)| *k)
            else {
                break;
            };
            self.entries.remove(&oldest_key);
        }
        self.entries.insert(
            key,
            TextureCacheEntry {
                texture: texture.clone(),
                last_used: tick,
            },
        );
        texture
    }

    fn invalidate(&mut self, id: ItemId) {
        self.entries.retain(|(item_id, _, _, _), _| *item_id != id);
    }
}

struct BoundSlot {
    item: Item,
    mtime: Option<i64>,
    container: gtk::Box,
    target_w: i32,
    target_h: i32,
}

pub(in crate::browser) struct ThumbController {
    cache: RefCell<ThumbCache>,
    textures: RefCell<TextureCache>,
    worker: ThumbWorker,
    generation: Cell<u64>,
    text_font_size: Cell<u16>,
    slots: RefCell<HashMap<u32, BoundSlot>>,
}

impl ThumbController {
    pub fn new() -> Rc<Self> {
        let (tx, rx) = relm4::channel::<ThumbResult>();
        let worker = ThumbWorker::with_sink(move |res| {
            tx.emit(res);
        });
        let ctrl = Rc::new(Self {
            cache: RefCell::new(ThumbCache::default()),
            textures: RefCell::new(TextureCache::default()),
            worker,
            generation: Cell::new(0),
            text_font_size: Cell::new(THUMB_TEXT_FONT_SIZE_DEFAULT),
            slots: RefCell::new(HashMap::new()),
        });
        let weak = Rc::downgrade(&ctrl);
        glib::MainContext::default().spawn_local(async move {
            while let Some(res) = rx.recv().await {
                let Some(ctrl) = weak.upgrade() else {
                    break;
                };
                ctrl.apply_result(res);
            }
        });
        ctrl
    }

    pub fn bind_thumb(
        &self,
        pos: u32,
        item: &Item,
        container: &gtk::Box,
        logical_w: i32,
        logical_h: i32,
        scale_factor: i32,
    ) {
        let source = thumb_source_for(item);
        let w = logical_w.max(32);
        let h = logical_h.max(24);
        container.set_size_request(w, h);
        container.set_overflow(gtk::Overflow::Hidden);

        if matches!(source, ThumbSource::None) {
            self.slots.borrow_mut().remove(&pos);
            self.worker.cancel(pos);
            render_thumb_data(
                container,
                item,
                &ThumbData::Unavailable,
                w,
                h,
                self.text_font_size.get(),
            );
            return;
        }

        let mtime = source.mtime();
        let target_px = target_bucket_px(w, h, scale_factor);
        if let Some(cached) = self
            .cache
            .borrow_mut()
            .get(item.id, mtime, target_px)
            .cloned()
        {
            self.slots.borrow_mut().remove(&pos);
            self.worker.cancel(pos);
            render_thumb_data_with_texture(
                container,
                item,
                mtime,
                &cached,
                w,
                h,
                self.text_font_size.get(),
                &mut self.textures.borrow_mut(),
            );
            return;
        }

        render_thumb_data(
            container,
            item,
            &ThumbData::Unavailable,
            w,
            h,
            self.text_font_size.get(),
        );
        self.slots.borrow_mut().insert(
            pos,
            BoundSlot {
                item: item.clone(),
                mtime,
                container: container.clone(),
                target_w: w,
                target_h: h,
            },
        );
        self.worker.enqueue(ThumbRequest {
            position: pos,
            item_id: item.id,
            mtime,
            generation: self.generation.get(),
            target_px,
            source,
        });
    }

    pub fn unbind_thumb(&self, pos: u32) {
        self.slots.borrow_mut().remove(&pos);
        self.worker.cancel(pos);
    }

    pub fn set_text_font_size(&self, size: u16) -> bool {
        let clamped = clamp_thumb_text_font_size(size);
        if self.text_font_size.get() == clamped {
            return false;
        }
        self.text_font_size.set(clamped);
        true
    }

    pub fn invalidate_items(&self, ids: &[ItemId]) {
        if ids.is_empty() {
            return;
        }
        {
            let mut cache = self.cache.borrow_mut();
            let mut textures = self.textures.borrow_mut();
            for id in ids {
                cache.invalidate(*id);
                textures.invalidate(*id);
            }
        }
        self.reset_generation();
    }

    pub fn reset_generation(&self) {
        let next = self.worker.bump_generation();
        self.generation.set(next);
        self.slots.borrow_mut().clear();
    }

    pub fn update_visible_range(&self, scroller: &gtk::ScrolledWindow) {
        let view_h = scroller.height() as f32;
        if view_h <= 0.0 {
            self.worker.set_visible_range(None);
            return;
        }
        let range = compute_visible_pos_range(
            &self.slots.borrow(),
            scroller.upcast_ref(),
            view_h,
        );
        self.worker.set_visible_range(range);
    }

    fn apply_result(&self, res: ThumbResult) {
        if res.generation != self.generation.get() {
            return;
        }
        if !matches!(res.data, ThumbData::Unavailable) {
            self.cache.borrow_mut().insert(
                res.item_id,
                res.mtime,
                res.data.clone(),
            );
        }
        let matched: Vec<u32> = {
            let slots = self.slots.borrow();
            let direct = slots.get(&res.position).is_some_and(|s| {
                s.item.id == res.item_id && s.mtime == res.mtime
            });
            if direct {
                vec![res.position]
            } else {
                slots
                    .iter()
                    .filter(|(_, s)| {
                        s.item.id == res.item_id && s.mtime == res.mtime
                    })
                    .map(|(pos, _)| *pos)
                    .collect()
            }
        };
        for pos in matched {
            if let Some(slot) = self.slots.borrow_mut().remove(&pos) {
                render_thumb_data_with_texture(
                    &slot.container,
                    &slot.item,
                    slot.mtime,
                    &res.data,
                    slot.target_w,
                    slot.target_h,
                    self.text_font_size.get(),
                    &mut self.textures.borrow_mut(),
                );
            }
        }
    }
}

fn compute_visible_pos_range(
    slots: &HashMap<u32, BoundSlot>,
    scroller: &gtk::Widget,
    view_h: f32,
) -> Option<(u32, u32)> {
    let mut bounds_range: Option<(u32, u32)> = None;
    for (&pos, slot) in slots {
        let Some(rect) = slot.container.compute_bounds(scroller) else {
            continue;
        };
        let visible = rect.y() + rect.height() >= 0.0 && rect.y() <= view_h;
        if !visible {
            continue;
        }
        bounds_range = Some(match bounds_range {
            Some((lo, hi)) => (lo.min(pos), hi.max(pos)),
            None => (pos, pos),
        });
    }
    bounds_range
}

fn mount_fixed_thumb(
    container: &gtk::Box,
    w: i32,
    h: i32,
    content: &impl IsA<gtk::Widget>,
) {
    clear(container);
    container.set_size_request(w, h);
    container.set_overflow(gtk::Overflow::Hidden);

    let spacer = gtk::Box::new(gtk::Orientation::Vertical, 0);
    spacer.set_size_request(w, h);

    let overlay = gtk::Overlay::new();
    overlay.set_overflow(gtk::Overflow::Hidden);
    overlay.set_child(Some(&spacer));
    overlay.add_overlay(content);
    overlay.set_measure_overlay(content, false);
    overlay.set_clip_overlay(content, true);
    container.append(&overlay);
}

fn build_image_picture(texture: &gdk::Texture) -> gtk::Picture {
    let picture = gtk::Picture::for_paintable(texture);
    picture.set_content_fit(gtk::ContentFit::Contain);
    picture.set_can_shrink(true);
    picture.set_hexpand(true);
    picture.set_vexpand(true);
    picture.set_halign(gtk::Align::Fill);
    picture.set_valign(gtk::Align::Fill);
    picture
}

pub(in crate::browser) fn visible_text_lines(
    frame_h: i32,
    font_size: u16,
) -> usize {
    let size = clamp_thumb_text_font_size(font_size);
    let line_h = ((f32::from(size) * 1.4).round() as i32).max(8);
    let inner_h = (frame_h - 24).max(line_h);
    ((inner_h / line_h) as usize).max(1)
}

fn configure_text_thumb_label(label: &gtk::Label) {
    label.add_css_class("thumb-text-line");
    label.set_halign(gtk::Align::Fill);
    label.set_valign(gtk::Align::Start);
    label.set_xalign(0.0);
    label.set_yalign(0.0);
    label.set_hexpand(true);
    label.set_wrap(false);
    label.set_single_line_mode(false);
    label.set_ellipsize(pango::EllipsizeMode::None);
}

fn build_text_thumb(
    lines: &[String],
    truncated: bool,
    frame_h: i32,
    font_size: u16,
) -> gtk::Box {
    let size = clamp_thumb_text_font_size(font_size);
    let box_col = gtk::Box::new(gtk::Orientation::Vertical, 1);
    box_col.add_css_class("thumb-text-preview");
    box_col.add_css_class(&format!("thumb-font-{size}"));
    box_col.set_hexpand(true);
    box_col.set_vexpand(true);
    box_col.set_halign(gtk::Align::Fill);
    box_col.set_valign(gtk::Align::Fill);
    box_col.set_overflow(gtk::Overflow::Hidden);

    if lines.is_empty() {
        let empty = gtk::Label::new(Some("(空)"));
        configure_text_thumb_label(&empty);
        box_col.append(&empty);
        return box_col;
    }

    let max_lines = visible_text_lines(frame_h, size);
    let has_more = truncated || lines.len() > max_lines;
    let take = if has_more && max_lines > 1 {
        max_lines - 1
    } else {
        max_lines
    };
    let joined: String = lines
        .iter()
        .take(take)
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join("\n");
    let lbl = gtk::Label::new(Some(&joined));
    configure_text_thumb_label(&lbl);
    box_col.append(&lbl);
    if has_more {
        let more = gtk::Label::new(Some("…"));
        more.add_css_class("dim-label");
        more.set_single_line_mode(true);
        more.set_halign(gtk::Align::Start);
        box_col.append(&more);
    }
    box_col
}

fn build_dir_thumb(
    entries: &[crate::focus::preview::DirEntryPreview],
    truncated: bool,
) -> gtk::Box {
    let box_col = gtk::Box::new(gtk::Orientation::Vertical, 2);
    box_col.add_css_class("thumb-dir-preview");
    box_col.set_hexpand(true);
    box_col.set_vexpand(true);
    box_col.set_halign(gtk::Align::Fill);
    box_col.set_valign(gtk::Align::Fill);
    box_col.set_overflow(gtk::Overflow::Hidden);

    if entries.is_empty() {
        let empty = gtk::Label::new(Some("空のフォルダ"));
        empty.add_css_class("dim-label");
        empty.set_halign(gtk::Align::Start);
        box_col.append(&empty);
        return box_col;
    }

    for entry in entries {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        let icon = if entry.is_dir {
            "folder-symbolic"
        } else {
            "text-x-generic-symbolic"
        };
        let img = gtk::Image::from_icon_name(icon);
        img.set_pixel_size(12);
        let lbl = gtk::Label::new(Some(&entry.name));
        lbl.set_halign(gtk::Align::Start);
        lbl.set_ellipsize(pango::EllipsizeMode::End);
        row.append(&img);
        row.append(&lbl);
        box_col.append(&row);
    }
    if truncated {
        let more = gtk::Label::new(Some("…"));
        more.add_css_class("dim-label");
        more.set_halign(gtk::Align::Start);
        box_col.append(&more);
    }
    box_col
}

fn render_thumb_data_with_texture(
    container: &gtk::Box,
    item: &Item,
    mtime: Option<i64>,
    data: &ThumbData,
    w: i32,
    h: i32,
    text_font_size: u16,
    textures: &mut TextureCache,
) {
    match data {
        ThumbData::RgbaImage {
            width,
            height,
            pixels,
            rowstride,
            ..
        } => {
            let key = (item.id, mtime, *width, *height);
            let texture = textures.get_or_create(key, pixels, *rowstride);
            let pic = build_image_picture(&texture);
            mount_fixed_thumb(container, w, h, &pic);
        }
        _ => render_thumb_data(container, item, data, w, h, text_font_size),
    }
}

pub(in crate::browser) fn render_thumb_data(
    container: &gtk::Box,
    item: &Item,
    data: &ThumbData,
    w: i32,
    h: i32,
    text_font_size: u16,
) {
    match data {
        ThumbData::RgbaImage {
            width,
            height,
            pixels,
            rowstride,
            ..
        } => {
            let bytes = glib::Bytes::from(pixels);
            let texture: gdk::Texture = gdk::MemoryTexture::new(
                *width,
                *height,
                gdk::MemoryFormat::R8g8b8a8,
                &bytes,
                *rowstride as usize,
            )
            .upcast();
            let pic = build_image_picture(&texture);
            mount_fixed_thumb(container, w, h, &pic);
        }
        ThumbData::TextSnippet { lines, truncated } => {
            let box_col =
                build_text_thumb(lines, *truncated, h, text_font_size);
            mount_fixed_thumb(container, w, h, &box_col);
        }
        ThumbData::DirSnippet { entries, truncated } => {
            let box_col = build_dir_thumb(entries, *truncated);
            mount_fixed_thumb(container, w, h, &box_col);
        }
        ThumbData::Unavailable => {
            let img = gtk::Image::from_icon_name(icon_name(item));
            img.set_pixel_size((w.min(h) / 2).clamp(24, 48));
            img.set_halign(gtk::Align::Center);
            img.set_valign(gtk::Align::Center);
            mount_fixed_thumb(container, w, h, &img);
        }
    }
}

#[cfg(test)]
mod tests {
    use relm4::gtk::prelude::*;
    use relm4::gtk::{self, pango};
    use ttfm::types::ItemId;
    use ttfm::{Item, ItemKind};

    use super::{render_thumb_data, visible_text_lines};
    use crate::browser::prefs::THUMB_TEXT_FONT_SIZE_DEFAULT;
    use crate::browser::thumbnail::ThumbData;
    use crate::focus::preview::DirEntryPreview;

    fn find_descendant(
        root: &gtk::Widget,
        pred: impl Fn(&gtk::Widget) -> bool,
    ) -> Option<gtk::Widget> {
        let mut stack = vec![root.clone()];
        while let Some(w) = stack.pop() {
            if pred(&w) {
                return Some(w);
            }
            let mut child = w.first_child();
            while let Some(c) = child {
                child = c.next_sibling();
                stack.push(c);
            }
        }
        None
    }

    fn assert_fixed_measure(box_w: &gtk::Box, w: i32, h: i32) {
        let (min_w, nat_w, _, _) =
            box_w.measure(gtk::Orientation::Horizontal, -1);
        let (min_h, nat_h, _, _) =
            box_w.measure(gtk::Orientation::Vertical, -1);
        assert_eq!((min_w, nat_w), (w, w));
        assert_eq!((min_h, nat_h), (h, h));
    }

    #[test]
    fn render_thumb_data_builds_widgets_for_all_variants() {
        crate::on_gtk_thread(|| {
            let item = Item::new_empty(ItemId::Stored(1), ItemKind::File);
            let box_w = gtk::Box::new(gtk::Orientation::Vertical, 0);

            render_thumb_data(
                &box_w,
                &item,
                &ThumbData::RgbaImage {
                    width: 1000,
                    height: 800,
                    pixels: vec![255; 1000 * 800 * 4],
                    rowstride: 4000,
                    max_dim: 1000,
                    is_original: false,
                },
                120,
                90,
                THUMB_TEXT_FONT_SIZE_DEFAULT,
            );
            let pic =
                find_descendant(box_w.upcast_ref(), |w| w.is::<gtk::Picture>())
                    .and_downcast::<gtk::Picture>()
                    .expect("image thumb must render a picture");
            assert_eq!(pic.content_fit(), gtk::ContentFit::Contain);
            assert_fixed_measure(&box_w, 120, 90);

            let long_lines: Vec<String> = (1..=20)
                .map(|i| format!("line {i}: very long preview content text"))
                .collect();
            render_thumb_data(
                &box_w,
                &item,
                &ThumbData::TextSnippet {
                    lines: long_lines,
                    truncated: true,
                },
                120,
                90,
                THUMB_TEXT_FONT_SIZE_DEFAULT,
            );
            assert!(find_descendant(box_w.upcast_ref(), |w| {
                w.has_css_class("thumb-text-preview")
            })
            .is_some());
            assert_fixed_measure(&box_w, 120, 90);

            let dir_entries: Vec<DirEntryPreview> = (1..=8)
                .map(|i| DirEntryPreview {
                    name: format!("subdir_or_file_with_long_name_{i}.txt"),
                    is_dir: i % 2 == 1,
                })
                .collect();
            render_thumb_data(
                &box_w,
                &item,
                &ThumbData::DirSnippet {
                    entries: dir_entries,
                    truncated: true,
                },
                120,
                90,
                THUMB_TEXT_FONT_SIZE_DEFAULT,
            );
            assert!(find_descendant(box_w.upcast_ref(), |w| {
                w.has_css_class("thumb-dir-preview")
            })
            .is_some());
            assert_fixed_measure(&box_w, 120, 90);

            render_thumb_data(
                &box_w,
                &item,
                &ThumbData::Unavailable,
                120,
                90,
                THUMB_TEXT_FONT_SIZE_DEFAULT,
            );
            assert!(find_descendant(box_w.upcast_ref(), |w| {
                w.is::<gtk::Image>()
            })
            .is_some());
            assert_fixed_measure(&box_w, 120, 90);
        });
    }

    fn text_thumb_line_count_with_font_class(
        root: &gtk::Widget,
        expected_px: u16,
    ) -> usize {
        let preview =
            find_descendant(root, |w| w.has_css_class("thumb-text-preview"))
                .expect("thumb-text-preview must exist");
        let cls = format!("thumb-font-{expected_px}");
        assert!(
            preview.has_css_class(&cls),
            "expected CSS class {cls} on thumb-text-preview"
        );
        let lbl =
            find_descendant(&preview, |w| w.has_css_class("thumb-text-line"))
                .and_downcast::<gtk::Label>()
                .expect("single thumb-text-line label must exist");
        assert!(!lbl.is_single_line_mode());
        assert!(!lbl.wraps());
        assert_eq!(lbl.ellipsize(), pango::EllipsizeMode::None);
        assert!(lbl.attributes().is_none());
        lbl.text().lines().count()
    }

    #[test]
    fn text_thumbnail_renders_more_lines_for_taller_frames() {
        assert!(visible_text_lines(90, 12) < visible_text_lines(320, 12));
        assert!(visible_text_lines(220, 6) > visible_text_lines(220, 12));
        assert!(visible_text_lines(220, 12) > visible_text_lines(220, 24));
        crate::on_gtk_thread(|| {
            let item = Item::new_empty(ItemId::Stored(2), ItemKind::File);
            let lines: Vec<String> = (1..=40)
                .map(|i| format!("line {i}: long text preview line"))
                .collect();
            let snippet = ThumbData::TextSnippet {
                lines,
                truncated: false,
            };

            let small = gtk::Box::new(gtk::Orientation::Vertical, 0);
            render_thumb_data(&small, &item, &snippet, 120, 90, 12);
            assert_fixed_measure(&small, 120, 90);
            let small_count =
                text_thumb_line_count_with_font_class(small.upcast_ref(), 12);

            let large = gtk::Box::new(gtk::Orientation::Vertical, 0);
            render_thumb_data(&large, &item, &snippet, 420, 320, 12);
            assert_fixed_measure(&large, 420, 320);
            let large_count =
                text_thumb_line_count_with_font_class(large.upcast_ref(), 12);

            assert!(
                small_count >= 1 && large_count > small_count,
                "small={small_count} large={large_count}"
            );

            let tiny_font = gtk::Box::new(gtk::Orientation::Vertical, 0);
            render_thumb_data(&tiny_font, &item, &snippet, 300, 220, 6);
            assert_fixed_measure(&tiny_font, 300, 220);
            let tiny_count = text_thumb_line_count_with_font_class(
                tiny_font.upcast_ref(),
                6,
            );

            let big_font = gtk::Box::new(gtk::Orientation::Vertical, 0);
            render_thumb_data(&big_font, &item, &snippet, 300, 220, 24);
            assert_fixed_measure(&big_font, 300, 220);
            let big_count = text_thumb_line_count_with_font_class(
                big_font.upcast_ref(),
                24,
            );
            assert!(
                tiny_count > big_count,
                "tiny={tiny_count} big={big_count}"
            );
        });
    }

    #[test]
    fn text_thumbnail_short_lines_never_measure_min_exceeding_natural() {
        crate::on_gtk_thread(|| {
            let display = gtk::gdk::Display::default().unwrap();
            let provider = gtk::CssProvider::new();
            provider.load_from_string(crate::kit::style::MOCK_CSS);
            gtk::style_context_add_provider_for_display(
                &display,
                &provider,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
            let item = Item::new_empty(ItemId::Stored(3), ItemKind::File);
            let snippet = ThumbData::TextSnippet {
                lines: vec!["".into(), "#".into(), "-".into(), "a".into()],
                truncated: false,
            };
            let box_w = gtk::Box::new(gtk::Orientation::Vertical, 0);
            render_thumb_data(&box_w, &item, &snippet, 738, 553, 6);
            let lbl = find_descendant(box_w.upcast_ref(), |w| {
                w.has_css_class("thumb-text-line")
            })
            .and_downcast::<gtk::Label>()
            .expect("thumb-text-line label must exist");
            for for_size in [553, -1] {
                let (min_w, nat_w, _, _) =
                    lbl.measure(gtk::Orientation::Horizontal, for_size);
                assert!(
                    nat_w >= min_w,
                    "for_size={for_size}: min_w={min_w} nat_w={nat_w}"
                );
            }
            gtk::style_context_remove_provider_for_display(&display, &provider);
        });
    }

    #[test]
    fn texture_cache_reuses_same_texture_and_clears_on_invalidate() {
        crate::on_gtk_thread(|| {
            let mut cache = super::TextureCache::default();
            let key = (ItemId::Stored(10), Some(100), 2, 2);
            let pixels = vec![255u8; 2 * 2 * 4];
            let t1 = cache.get_or_create(key, &pixels, 8);
            let t2 = cache.get_or_create(key, &pixels, 8);
            assert_eq!(t1, t2);

            cache.invalidate(ItemId::Stored(10));
            let t3 = cache.get_or_create(key, &pixels, 8);
            assert_ne!(t1, t3);
        });
    }
}
