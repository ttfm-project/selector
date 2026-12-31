mod dnd;
pub mod model;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::glib;
use relm4::gtk::pango;
use relm4::gtk::prelude::*;
use ttfm::{TagType, TypedTag};

use self::dnd::{
    attach_attach_drop, attach_main_drop, attach_stowed_bar_drop,
    attach_stowed_scroll_drop, attach_tag_drag_source, clear_ghost_preview,
    register_drag_listener, GhostZone,
};
use self::model::{
    cloud_font_size_px, compute_adaptive_type_col_width,
    compute_dragged_panel_width, compute_dragged_stowed_height,
    compute_filter_match_masks, format_highlighted_markup,
    is_drag_past_threshold, is_exact_filter_match, is_within_click_slop,
    parse_filter_tokens, parse_quick_add, partition_and_sort_focus_tags,
    resolve_stowed_drawer_height, resolve_tag_panel_width,
    step_focus_tag_selection, stowed_types_summary, FocusTagItem,
    FocusTagViewMode, GroupBound, StowedOverrides, CLOUD_MID_PX,
    COLOR_TAG_MATCH, COLOR_TAG_NORMAL, COLOR_TAG_UNMATCH, COLOR_TYPE_MATCH,
    COLOR_TYPE_NORMAL, COLOR_TYPE_UNMATCH, END_CAP_W, STOWED_BAR_HEIGHT,
    STOWED_DRAWER_MIN_H, STOWED_HANDLE_H, TAG_PANEL_MIN_WIDTH,
    TOGGLE_STRIP_WIDTH,
};
use crate::app::{ChipTarget, Msg, QueryApplyMode};
use crate::domain::dnd::{Origin, Payload, Zone};
use crate::domain::rank_adjust::format_rank_r;
use crate::domain::tags::{
    build_replace_new_tag, is_meta_wildcard_tag, tag_definition_query,
};
use crate::domain::{QueryCompleter, TagCatalog};
use crate::kit::icons::resource_icon_image;
use crate::kit::identicon::label_identicon_widget;
use crate::kit::tag_shape::{TagShape, TagShapeKind};
use crate::kit::wrap_box::WrapBox;
use crate::kit::{clear, set_class, style, UiShell};

pub(super) struct TagWidgetEntry {
    pub(super) key: String,
    pub(super) item: FocusTagItem,
    pub(super) in_stowed: bool,
    pub(super) group_idx: usize,
    pub(super) view_mode: FocusTagViewMode,
    pub(super) in_multi: bool,
    pub(super) widget: glib::WeakRef<gtk::Box>,
    pub(super) shape: glib::WeakRef<TagShape>,
}

pub(super) struct TagAreaState {
    pub(super) raw_tags: Vec<FocusTagItem>,
    pub(super) stowed_overrides: StowedOverrides,
    pub(super) view_mode: FocusTagViewMode,
    pub(super) area_collapsed: bool,
    pub(super) force_collapsed: bool,
    pub(super) manual_panel_width: Option<i32>,
    pub(super) manual_stowed_height: Option<i32>,
    pub(super) stowed_expanded: bool,
    pub(super) stowed_manual_override: Option<bool>,
    pub(super) filter: String,
    pub(super) selected_key: Option<String>,
    pub(super) flashed_key: Option<String>,
    pub(super) flash_gen: u64,
    pub(super) readonly: bool,
    pub(super) can_mutate: bool,
    pub(super) panel_height: i32,
    pub(super) max_panel_width: i32,
    pub(super) target_signature: Vec<(String, Option<String>, bool, bool)>,
}

impl Default for TagAreaState {
    fn default() -> Self {
        Self {
            raw_tags: Vec::new(),
            stowed_overrides: StowedOverrides::default(),
            view_mode: FocusTagViewMode::default(),
            area_collapsed: false,
            force_collapsed: false,
            manual_panel_width: None,
            manual_stowed_height: None,
            stowed_expanded: false,
            stowed_manual_override: None,
            filter: String::new(),
            selected_key: None,
            flashed_key: None,
            flash_gen: 0,
            readonly: false,
            can_mutate: false,
            panel_height: 440,
            max_panel_width: 320,
            target_signature: Vec::new(),
        }
    }
}

impl TagAreaState {
    pub(super) fn is_stowed(&self, tag_type: &str) -> bool {
        self.stowed_overrides.is_stowed(tag_type)
    }

    pub(super) fn is_effectively_collapsed(&self) -> bool {
        self.area_collapsed || self.force_collapsed
    }

    pub(super) fn effective_stowed_expanded(&self, stowed_len: usize) -> bool {
        if let Some(ov) = self.stowed_manual_override {
            return ov;
        }
        if !self.filter.trim().is_empty() && stowed_len > 0 {
            return true;
        }
        self.stowed_expanded
    }

    pub(super) fn partitioned(
        &self,
        catalog: &Rc<dyn TagCatalog>,
    ) -> (Vec<FocusTagItem>, Vec<FocusTagItem>) {
        partition_and_sort_focus_tags(
            &self.raw_tags,
            &self.stowed_overrides,
            |ty| catalog.type_rank(ty),
            |tag| catalog.tag_rank(tag),
            &self.filter,
        )
    }

    pub(super) fn unfiltered_main(
        &self,
        catalog: &Rc<dyn TagCatalog>,
    ) -> Vec<FocusTagItem> {
        partition_and_sort_focus_tags(
            &self.raw_tags,
            &self.stowed_overrides,
            |ty| catalog.type_rank(ty),
            |tag| catalog.tag_rank(tag),
            "",
        )
        .0
    }
}

pub(super) struct TagAreaRefs {
    pub(super) filter_entry: glib::WeakRef<gtk::Entry>,
    pub(super) view_mode_btn: glib::WeakRef<gtk::Button>,
    pub(super) view_mode_stack: glib::WeakRef<gtk::Stack>,
    pub(super) body_slot: glib::WeakRef<gtk::Box>,
    pub(super) stowed_slot: glib::WeakRef<gtk::Box>,
    pub(super) main_scroll: RefCell<Option<glib::WeakRef<gtk::ScrolledWindow>>>,
    pub(super) stowed_scroll:
        RefCell<Option<glib::WeakRef<gtk::ScrolledWindow>>>,
    pub(super) main_container: RefCell<Option<glib::WeakRef<gtk::Widget>>>,
    pub(super) stowed_container: RefCell<Option<glib::WeakRef<gtk::Widget>>>,
    pub(super) main_type_col_w: Cell<i32>,
    pub(super) stowed_type_col_w: Cell<i32>,
    pub(super) stowed_bar: RefCell<Option<glib::WeakRef<gtk::Box>>>,
    pub(super) stowed_drawer: RefCell<Option<glib::WeakRef<gtk::Box>>>,
    pub(super) tag_widgets: RefCell<Vec<TagWidgetEntry>>,
}

pub(super) struct FocusTagAreaInner {
    pub(super) root: gtk::Box,
    pub(super) shell: UiShell,
    pub(super) catalog: Rc<dyn TagCatalog>,
    pub(super) completer: RefCell<Option<Rc<dyn QueryCompleter>>>,
    pub(super) state: RefCell<TagAreaState>,
    pub(super) refs: RefCell<Option<TagAreaRefs>>,
    pub(super) panel_ref: RefCell<Option<glib::WeakRef<gtk::Box>>>,
    pub(super) panel_frame_ref:
        RefCell<Option<glib::WeakRef<gtk::ScrolledWindow>>>,
    pub(super) collapse_strip_ref: RefCell<Option<glib::WeakRef<gtk::Box>>>,
    pub(super) resize_handle_ref: RefCell<Option<glib::WeakRef<gtk::Box>>>,
    pub(super) collapsed_tab_ref: RefCell<Option<glib::WeakRef<gtk::Box>>>,
    pub(super) card_body_ref: RefCell<Option<glib::WeakRef<gtk::Box>>>,
    pub(super) drag_bounds_main: RefCell<Vec<GroupBound>>,
    pub(super) drag_bounds_stowed: RefCell<Vec<GroupBound>>,
    active_ghost:
        RefCell<Option<(GhostZone, usize, Vec<glib::WeakRef<gtk::Widget>>)>>,
    pub(super) editing_key: Rc<RefCell<Option<String>>>,
    pub(super) built_mode: Cell<Option<bool>>,
    pub(super) width_resizing: Cell<bool>,
    pub(super) on_layout_change: RefCell<Option<Rc<dyn Fn()>>>,
}

#[derive(Clone)]
pub struct FocusTagArea {
    pub root: gtk::Box,
    inner: Rc<FocusTagAreaInner>,
}

fn escape_markup_glib(s: &str) -> String {
    glib::markup_escape_text(s).to_string()
}

pub(super) fn disable_label_hyphens(label: &gtk::Label) {
    let attrs = label.attributes().unwrap_or_default();
    attrs.insert(pango::AttrInt::new_insert_hyphens(false));
    label.set_attributes(Some(&attrs));
}

#[allow(dead_code)]
pub(super) fn build_cloud_label_box(
    item: &FocusTagItem,
    font_px: f64,
    t: f64,
    masks: Option<&(Vec<bool>, Vec<bool>)>,
) -> gtk::Box {
    let bx = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    let ty_px = (font_px * 0.78).max(9.5);
    let lbl_pt = (font_px * 1024.0).round() as i32;
    let ty_pt = (ty_px * 1024.0).round() as i32;
    let weight = if t >= 0.70 { "bold" } else { "normal" };
    if item.tag_type == "file_id" {
        let pre = gtk::Label::new(None);
        if let Some((ty_m, _)) = masks {
            let inner = format_highlighted_markup(
                &item.tag_type,
                ty_m,
                COLOR_TYPE_MATCH,
                COLOR_TYPE_UNMATCH,
            );
            pre.set_markup(&format!(
                "<span size='{ty_pt}'>{inner}</span>\
                 <span size='{ty_pt}' foreground='{COLOR_TYPE_UNMATCH}'>:</span>"
            ));
        } else {
            pre.set_markup(&format!(
                "<span size='{ty_pt}' foreground='{COLOR_TYPE_NORMAL}'>\
                 file_id:</span>"
            ));
        }
        pre.set_valign(gtk::Align::Center);
        bx.append(&pre);
        bx.append(&label_identicon_widget(&item.label));
    } else {
        let lbl = gtk::Label::new(None);
        if let Some((ty_m, lbl_m)) = masks {
            let ty_in = format_highlighted_markup(
                &item.tag_type,
                ty_m,
                COLOR_TYPE_MATCH,
                COLOR_TYPE_UNMATCH,
            );
            let lbl_in = format_highlighted_markup(
                &item.display_label,
                lbl_m,
                COLOR_TAG_MATCH,
                COLOR_TAG_UNMATCH,
            );
            lbl.set_markup(&format!(
                "<span size='{ty_pt}'>{ty_in}</span>\
                 <span size='{ty_pt}' foreground='{COLOR_TYPE_UNMATCH}'>:</span>\u{200B}\
                 <span size='{lbl_pt}' weight='{weight}'>{lbl_in}</span>"
            ));
        } else {
            let ty_esc = escape_markup_glib(&item.tag_type);
            let lbl_esc = escape_markup_glib(&item.display_label);
            lbl.set_markup(&format!(
                "<span size='{ty_pt}' foreground='{COLOR_TYPE_NORMAL}'>\
                 {ty_esc}:\u{200B}</span>\
                 <span size='{lbl_pt}' foreground='{COLOR_TAG_NORMAL}' \
                 weight='{weight}'>{lbl_esc}</span>"
            ));
        }
        disable_label_hyphens(&lbl);
        lbl.set_wrap(true);
        lbl.set_wrap_mode(pango::WrapMode::WordChar);
        lbl.set_xalign(0.0);
        bx.append(&lbl);
    }
    bx
}

fn is_editable_focused(panel_w: &glib::WeakRef<gtk::Box>) -> bool {
    let Some(panel) = panel_w.upgrade() else {
        return false;
    };
    let Some(win) = panel.root().and_then(|r| r.downcast::<gtk::Window>().ok())
    else {
        return false;
    };
    gtk::prelude::GtkWindowExt::focus(&win)
        .is_some_and(|w| w.is::<gtk::Entry>() || w.is::<gtk::Text>())
}

fn build_end_cap_grip() -> gtk::Box {
    let grip = gtk::Box::new(gtk::Orientation::Vertical, 4);
    grip.set_widget_name("fc-end-cap-grip");
    grip.set_halign(gtk::Align::Center);
    grip.set_valign(gtk::Align::Center);
    grip.set_vexpand(true);
    grip.set_can_target(false);
    for _ in 0..3 {
        let dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        dot.add_css_class("fc-end-cap-grip-dot");
        dot.set_halign(gtk::Align::Center);
        dot.set_valign(gtk::Align::Center);
        dot.set_can_target(false);
        grip.append(&dot);
    }
    grip
}

fn build_toggle_strip_content(collapsed: bool) -> gtk::Overlay {
    let base = gtk::Box::new(gtk::Orientation::Vertical, 0);
    base.set_halign(gtk::Align::Fill);
    base.set_valign(gtk::Align::Fill);
    base.set_vexpand(true);
    base.set_can_target(false);

    let tag_icon =
        resource_icon_image("typedtag-symbolic.svg", "fc-strip-tag-icon", 16);
    tag_icon.add_css_class("fc-strip-tag-icon");
    tag_icon.set_halign(gtk::Align::Start);
    tag_icon.set_valign(gtk::Align::Start);
    tag_icon.set_margin_top(27);
    tag_icon.set_can_target(false);
    base.append(&tag_icon);

    let ov = gtk::Overlay::new();
    ov.set_halign(gtk::Align::Fill);
    ov.set_valign(gtk::Align::Fill);
    ov.set_vexpand(true);
    ov.set_can_target(false);
    ov.set_child(Some(&base));

    let chevron = gtk::Image::from_icon_name(if collapsed {
        "go-next-symbolic"
    } else {
        "go-previous-symbolic"
    });
    chevron.set_widget_name("fc-strip-chevron");
    chevron.add_css_class("fc-strip-chevron");
    chevron.set_pixel_size(11);
    chevron.set_halign(gtk::Align::Center);
    chevron.set_valign(gtk::Align::Center);
    chevron.set_can_target(false);
    ov.add_overlay(&chevron);
    ov.set_measure_overlay(&chevron, false);
    ov
}

impl FocusTagArea {
    pub fn new(shell: &UiShell, catalog: Rc<dyn TagCatalog>) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        root.set_widget_name("fc-attach-slot");
        root.add_css_class("fc-attach-slot");
        root.set_vexpand(true);
        root.set_valign(gtk::Align::Fill);
        let inner = Rc::new(FocusTagAreaInner {
            root: root.clone(),
            shell: shell.clone(),
            catalog,
            completer: RefCell::new(None),
            state: RefCell::new(TagAreaState::default()),
            refs: RefCell::new(None),
            panel_ref: RefCell::new(None),
            panel_frame_ref: RefCell::new(None),
            collapse_strip_ref: RefCell::new(None),
            resize_handle_ref: RefCell::new(None),
            collapsed_tab_ref: RefCell::new(None),
            card_body_ref: RefCell::new(None),
            drag_bounds_main: RefCell::new(Vec::new()),
            drag_bounds_stowed: RefCell::new(Vec::new()),
            active_ghost: RefCell::new(None),
            editing_key: Rc::new(RefCell::new(None)),
            built_mode: Cell::new(None),
            width_resizing: Cell::new(false),
            on_layout_change: RefCell::new(None),
        });
        register_drag_listener(&inner);
        Self { root, inner }
    }

    pub fn set_completer(&self, completer: Rc<dyn QueryCompleter>) {
        self.inner.completer.replace(Some(completer));
    }

    pub fn bind_card_body(&self, card: &gtk::Box) {
        self.inner.card_body_ref.replace(Some(card.downgrade()));
        attach_attach_drop(card, &self.inner);
    }

    pub fn set_on_layout_change(&self, cb: Rc<dyn Fn()>) {
        self.inner.on_layout_change.replace(Some(cb));
    }

    pub fn sync_prefs(
        &self,
        view_mode: FocusTagViewMode,
        collapsed: bool,
        manual_width: Option<i32>,
        manual_stowed_height: Option<i32>,
        stowed_overrides: StowedOverrides,
    ) {
        let mut st = self.inner.state.borrow_mut();
        st.view_mode = view_mode;
        st.area_collapsed = collapsed;
        st.manual_panel_width = manual_width;
        st.manual_stowed_height = manual_stowed_height;
        st.stowed_overrides = stowed_overrides;
    }

    pub fn sync_tags(
        &self,
        tags: &[(TypedTag, usize)],
        target_count: usize,
        readonly: bool,
        can_mutate: bool,
    ) {
        let items: Vec<FocusTagItem> = tags
            .iter()
            .map(|(t, c)| {
                FocusTagItem::from_typed_tag(t.clone(), *c, target_count)
            })
            .collect();
        let sig: Vec<_> = items
            .iter()
            .map(|i| (i.key(), i.suffix.clone(), i.editable, i.removable))
            .collect();
        let (changed_tags, changed_mode) = {
            let mut st = self.inner.state.borrow_mut();
            let ch = st.target_signature != sig
                || st.readonly != readonly
                || st.can_mutate != can_mutate;
            st.raw_tags = items;
            st.target_signature = sig;
            st.readonly = readonly;
            st.can_mutate = can_mutate;
            if let Some(sel) = st.selected_key.as_deref() {
                if !st.raw_tags.iter().any(|t| t.key() == sel) {
                    st.selected_key = None;
                }
            }
            (ch, st.is_effectively_collapsed())
        };
        if self.inner.built_mode.get() != Some(changed_mode) {
            self.rebuild();
        } else if changed_tags || self.inner.refs.borrow().is_some() {
            self.inner.refresh_slots();
        }
    }

    pub fn set_panel_geometry(
        &self,
        force_collapsed: bool,
        max_panel_width: i32,
        panel_height: i32,
    ) -> i32 {
        let (collapsed_changed, panel_w, eff_collapsed) = {
            let mut st = self.inner.state.borrow_mut();
            st.force_collapsed = force_collapsed;
            st.max_panel_width = max_panel_width.max(TAG_PANEL_MIN_WIDTH);
            st.panel_height = panel_height.max(120);
            let eff = st.is_effectively_collapsed();
            let changed = self.inner.built_mode.get() != Some(eff);
            let main = st.unfiltered_main(&self.inner.catalog);
            let pw = if eff {
                0
            } else {
                resolve_tag_panel_width(
                    &main,
                    st.view_mode,
                    st.manual_panel_width,
                    st.max_panel_width,
                )
            };
            (changed, pw, eff)
        };
        if collapsed_changed {
            self.rebuild();
        } else if !eff_collapsed {
            self.inner.apply_panel_size(panel_w, panel_height);
        }
        let strip_total = TOGGLE_STRIP_WIDTH + END_CAP_W;
        if eff_collapsed {
            strip_total
        } else {
            strip_total + panel_w
        }
    }

    pub fn is_width_resizing(&self) -> bool {
        self.inner.width_resizing.get()
    }

    pub fn desired_panel_width(&self, max_allowed: i32) -> i32 {
        let st = self.inner.state.borrow();
        let main = st.unfiltered_main(&self.inner.catalog);
        resolve_tag_panel_width(
            &main,
            st.view_mode,
            st.manual_panel_width,
            max_allowed,
        )
    }

    pub fn rebuild(&self) {
        let collapsed = self.inner.state.borrow().is_effectively_collapsed();
        clear(&self.root);
        self.inner.refs.replace(None);
        self.inner.panel_ref.replace(None);
        self.inner.panel_frame_ref.replace(None);
        self.inner.collapse_strip_ref.replace(None);
        self.inner.resize_handle_ref.replace(None);
        self.inner.collapsed_tab_ref.replace(None);
        self.inner.editing_key.replace(None);
        self.inner.width_resizing.set(false);
        self.inner.built_mode.set(Some(collapsed));
        set_class(&self.root, "fc-attach-slot-bordered", true);
        if collapsed {
            let tab = self.inner.build_collapsed_tab();
            self.inner.collapsed_tab_ref.replace(Some(tab.downgrade()));
            self.root.append(&tab);
            return;
        }
        let (panel_w, panel_h) = {
            let st = self.inner.state.borrow();
            let main = st.unfiltered_main(&self.inner.catalog);
            let pw = resolve_tag_panel_width(
                &main,
                st.view_mode,
                st.manual_panel_width,
                st.max_panel_width,
            );
            (pw, st.panel_height)
        };
        let strip = self.inner.build_collapse_strip();
        let panel = self.inner.build_tag_area(panel_h);
        let frame = gtk::ScrolledWindow::new();
        frame.set_widget_name("fc-tag-panel-frame");
        frame.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Never);
        frame.set_propagate_natural_width(false);
        frame.set_size_request(panel_w, panel_h);
        frame.set_child(Some(&panel));
        let handle = self.inner.build_width_resize_handle();
        self.inner
            .collapse_strip_ref
            .replace(Some(strip.downgrade()));
        self.inner.panel_ref.replace(Some(panel.downgrade()));
        self.inner.panel_frame_ref.replace(Some(frame.downgrade()));
        self.inner
            .resize_handle_ref
            .replace(Some(handle.downgrade()));
        self.root.append(&strip);
        self.root.append(&frame);
        self.root.append(&handle);
    }

    pub fn step_selection(&self, delta: isize) -> bool {
        let next = {
            let mut st = self.inner.state.borrow_mut();
            let (main, stowed) = st.partitioned(&self.inner.catalog);
            let expanded = st.effective_stowed_expanded(stowed.len());
            let key = step_focus_tag_selection(
                &main,
                &stowed,
                expanded,
                st.selected_key.as_deref(),
                delta,
            );
            if let Some(k) = &key {
                st.selected_key = Some(k.clone());
                st.flashed_key = None;
            }
            key
        };
        let Some(key) = next else {
            return false;
        };
        self.inner.sync_selection_and_flash_in_place();
        self.inner.scroll_to_tag_key(key);
        true
    }

    pub fn selected_focus_tag(&self) -> Option<FocusTagItem> {
        let st = self.inner.state.borrow();
        let key = st.selected_key.as_deref()?;
        st.raw_tags.iter().find(|t| t.key() == key).cloned()
    }

    pub fn selected_tag(&self) -> Option<TypedTag> {
        self.selected_focus_tag().map(|t| t.tag)
    }

    pub fn clear_selection(&self) -> bool {
        let had = self.inner.state.borrow_mut().selected_key.take().is_some();
        if had {
            self.inner.sync_selection_and_flash_in_place();
        }
        had
    }

    pub fn clear_filter_if_nonempty(&self) -> bool {
        let had = {
            let mut st = self.inner.state.borrow_mut();
            if st.filter.is_empty() {
                false
            } else {
                st.filter.clear();
                st.stowed_manual_override = None;
                true
            }
        };
        if !had {
            return false;
        }
        if let Some(entry) = self
            .inner
            .refs
            .borrow()
            .as_ref()
            .and_then(|r| r.filter_entry.upgrade())
        {
            entry.set_text("");
        } else {
            self.inner.refresh_slots();
        }
        true
    }

    pub fn is_editing(&self) -> bool {
        self.inner.editing_key.borrow().is_some()
    }

    pub fn cancel_inline_edit(&self) {
        if self.inner.editing_key.borrow_mut().take().is_some() {
            self.inner.refresh_slots();
        }
    }

    pub fn start_edit_selected(&self) -> bool {
        let Some(item) = self.selected_focus_tag() else {
            return false;
        };
        if !item.editable {
            return false;
        }
        let label_only = self.inner.state.borrow().view_mode.is_label_only();
        if crate::operations::path_card::is_relocate_tag(&item.tag.tag_type()) {
            self.inner.shell.tx.emit(Msg::StartEditTag {
                tag: item.tag,
                origin: Origin::Inspector,
                label_only,
            });
            return true;
        }
        let key = item.key();
        let row = self.inner.refs.borrow().as_ref().and_then(|r| {
            r.tag_widgets.borrow().iter().find_map(|e| {
                if e.key == key {
                    e.widget.upgrade()
                } else {
                    None
                }
            })
        });
        let Some(row) = row else {
            return false;
        };
        self.inner.start_inline_edit(&row, &item, label_only);
        true
    }

    pub fn flash_and_scroll(&self, key: String) {
        let gen = {
            let mut st = self.inner.state.borrow_mut();
            st.flash_gen = st.flash_gen.wrapping_add(1);
            st.flashed_key = Some(key.clone());
            st.flash_gen
        };
        self.inner.sync_selection_and_flash_in_place();
        self.inner.scroll_to_tag_key(key);
        let weak = Rc::downgrade(&self.inner);
        glib::timeout_add_local_once(Duration::from_millis(1800), move || {
            let Some(inner) = weak.upgrade() else {
                return;
            };
            let cleared = {
                let mut st = inner.state.borrow_mut();
                if st.flash_gen == gen {
                    st.flashed_key = None;
                    true
                } else {
                    false
                }
            };
            if cleared {
                inner.sync_selection_and_flash_in_place();
            }
        });
    }

    #[cfg(test)]
    pub fn visible_tag_keys_for_test(&self) -> Vec<String> {
        let Some(refs) = self.inner.refs.borrow().clone_opt_keys() else {
            return Vec::new();
        };
        refs
    }

    pub fn ordered_types_in(&self, in_stowed: bool) -> Vec<TagType> {
        let st = self.inner.state.borrow();
        let (main, stowed) = st.partitioned(&self.inner.catalog);
        let list = if in_stowed { &stowed } else { &main };
        let mut out: Vec<TagType> = Vec::new();
        for item in list {
            let ty = item.tag.tag_type();
            if !out.contains(&ty) {
                out.push(ty);
            }
        }
        out
    }

    #[cfg(test)]
    pub fn is_stowed_for_test(&self, tag_type: &str) -> bool {
        self.inner.state.borrow().is_stowed(tag_type)
    }

    #[cfg(test)]
    pub fn select_key_for_test(&self, key: &str) {
        self.inner.state.borrow_mut().selected_key = Some(key.to_string());
        self.inner.sync_selection_and_flash_in_place();
    }
}

#[cfg(test)]
trait OptKeys {
    fn clone_opt_keys(&self) -> Option<Vec<String>>;
}

#[cfg(test)]
impl OptKeys for Option<TagAreaRefs> {
    fn clone_opt_keys(&self) -> Option<Vec<String>> {
        let refs = self.as_ref()?;
        Some(
            refs.tag_widgets
                .borrow()
                .iter()
                .map(|e| e.key.clone())
                .collect(),
        )
    }
}

impl FocusTagAreaInner {
    fn set_collapse_strip_linked_hover(&self, active: bool) {
        let strip = self
            .collapse_strip_ref
            .borrow()
            .as_ref()
            .and_then(|w| w.upgrade());
        if let Some(strip) = strip {
            set_class(&strip, "fc-strip-linked-hover", active);
        }
    }

    fn apply_panel_size(&self, panel_w: i32, panel_h: i32) {
        if let Some(frame) = self
            .panel_frame_ref
            .borrow()
            .as_ref()
            .and_then(|w| w.upgrade())
        {
            if frame.width_request() != panel_w
                || frame.height_request() != panel_h
            {
                frame.set_size_request(panel_w, panel_h);
            }
        }
        if let Some(panel) =
            self.panel_ref.borrow().as_ref().and_then(|w| w.upgrade())
        {
            if panel.width_request() != panel_w
                || panel.height_request() != panel_h
            {
                panel.set_size_request(panel_w, panel_h);
            }
        }
    }

    fn build_collapse_strip(self: &Rc<Self>) -> gtk::Box {
        let btn = gtk::Box::new(gtk::Orientation::Vertical, 0);
        btn.set_widget_name("fc-collapse-btn");
        btn.add_css_class("fc-toggle-strip");
        btn.set_focusable(true);
        btn.set_size_request(TOGGLE_STRIP_WIDTH, -1);
        btn.set_vexpand(true);
        btn.set_cursor_from_name(Some("pointer"));
        btn.append(&build_toggle_strip_content(false));
        btn.set_tooltip_text(Some("タグエリアを折りたたむ"));

        let click = gtk::GestureClick::new();
        click.set_button(gdk::BUTTON_PRIMARY);
        let (tx, btn_w) = (self.shell.tx.clone(), btn.downgrade());
        click.connect_released(move |_, _, x, y| {
            let Some(w) = btn_w.upgrade() else {
                return;
            };
            if is_within_click_slop(x, y, w.width(), w.height()) {
                tx.emit(Msg::SetFocusTagCollapsed(true));
            }
        });
        btn.add_controller(click);

        let key_ctrl = gtk::EventControllerKey::new();
        let tx_k = self.shell.tx.clone();
        key_ctrl.connect_key_pressed(move |_, keyval, _, _| match keyval {
            gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::space => {
                tx_k.emit(Msg::SetFocusTagCollapsed(true));
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        });
        btn.add_controller(key_ctrl);

        let motion = gtk::EventControllerMotion::new();
        let (me, ml) = (Rc::downgrade(self), Rc::downgrade(self));
        motion.connect_enter(move |_, _, _| {
            if let Some(i) = me.upgrade() {
                if let Some(h) = i
                    .resize_handle_ref
                    .borrow()
                    .as_ref()
                    .and_then(|w| w.upgrade())
                {
                    h.add_css_class("fc-end-cap-linked-hover");
                }
            }
        });
        motion.connect_leave(move |_| {
            if let Some(i) = ml.upgrade() {
                if let Some(h) = i
                    .resize_handle_ref
                    .borrow()
                    .as_ref()
                    .and_then(|w| w.upgrade())
                {
                    h.remove_css_class("fc-end-cap-linked-hover");
                }
            }
        });
        btn.add_controller(motion);
        btn
    }

    fn build_collapsed_tab(self: &Rc<Self>) -> gtk::Box {
        let tab = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        tab.set_widget_name("fc-collapsed-tab");
        tab.add_css_class("fc-collapsed-tab");
        tab.set_focusable(true);
        tab.set_size_request(TOGGLE_STRIP_WIDTH + END_CAP_W, -1);
        tab.set_vexpand(true);
        tab.set_cursor_from_name(Some("pointer"));
        tab.set_tooltip_text(Some("タグエリアを展開"));

        let strip = gtk::Box::new(gtk::Orientation::Vertical, 0);
        strip.set_widget_name("fc-collapsed-strip");
        strip.add_css_class("fc-collapsed-strip");
        strip.set_size_request(TOGGLE_STRIP_WIDTH, -1);
        strip.set_vexpand(true);
        strip.set_can_target(false);
        strip.append(&build_toggle_strip_content(true));

        let end_cap = gtk::Box::new(gtk::Orientation::Vertical, 0);
        end_cap.set_widget_name("fc-collapsed-end-cap");
        end_cap.add_css_class("fc-collapsed-end-cap");
        end_cap.set_size_request(END_CAP_W, -1);
        end_cap.set_vexpand(true);
        end_cap.set_can_target(false);
        end_cap.append(&build_end_cap_grip());

        tab.append(&strip);
        tab.append(&end_cap);

        let click = gtk::GestureClick::new();
        click.set_button(gdk::BUTTON_PRIMARY);
        let (tx, tab_w) = (self.shell.tx.clone(), tab.downgrade());
        click.connect_released(move |_, _, x, y| {
            let Some(w) = tab_w.upgrade() else {
                return;
            };
            if is_within_click_slop(x, y, w.width(), w.height()) {
                tx.emit(Msg::SetFocusTagCollapsed(false));
            }
        });
        tab.add_controller(click);

        let key_ctrl = gtk::EventControllerKey::new();
        let tx_k = self.shell.tx.clone();
        key_ctrl.connect_key_pressed(move |_, keyval, _, _| match keyval {
            gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::space => {
                tx_k.emit(Msg::SetFocusTagCollapsed(false));
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        });
        tab.add_controller(key_ctrl);

        attach_attach_drop(&tab, self);
        tab
    }

    fn build_width_resize_handle(self: &Rc<Self>) -> gtk::Box {
        let handle = gtk::Box::new(gtk::Orientation::Vertical, 0);
        handle.set_widget_name("fc-resize-handle");
        handle.add_css_class("fc-resize-handle");
        handle.set_size_request(END_CAP_W, -1);
        handle.set_vexpand(true);
        handle.set_cursor_from_name(Some("pointer"));
        handle.set_tooltip_text(Some(
            "クリックで折りたたむ / ドラッグで幅を変更 / \
             右クリックで自動幅に戻す",
        ));
        handle.append(&build_end_cap_grip());

        let drag_state: Rc<Cell<Option<(f64, f64, f32, i32, bool)>>> =
            Rc::new(Cell::new(None));
        let drag = gtk::GestureDrag::new();
        drag.set_button(gdk::BUTTON_PRIMARY);

        let (i_b, h_b, ds_b) =
            (Rc::clone(self), handle.downgrade(), Rc::clone(&drag_state));
        drag.connect_drag_begin(move |_, x, y| {
            let (Some(h), Some(root)) = (h_b.upgrade(), i_b.root.root()) else {
                return;
            };
            h.set_cursor_from_name(Some("col-resize"));
            let pt = gtk::graphene::Point::new(x as f32, y as f32);
            let Some(sp) = h.compute_point(&root, &pt) else {
                return;
            };
            let start_w = i_b
                .panel_frame_ref
                .borrow()
                .as_ref()
                .and_then(|w| w.upgrade())
                .map(|f| f.width())
                .filter(|&w| w > 0)
                .unwrap_or_else(|| {
                    let st = i_b.state.borrow();
                    resolve_tag_panel_width(
                        &st.unfiltered_main(&i_b.catalog),
                        st.view_mode,
                        st.manual_panel_width,
                        st.max_panel_width,
                    )
                });
            ds_b.set(Some((x, y, sp.x(), start_w, false)));
        });

        let (i_u, h_u, ds_u) =
            (Rc::clone(self), handle.downgrade(), Rc::clone(&drag_state));
        drag.connect_drag_update(move |_, off_x, off_y| {
            let Some((sx, sy, start_x, start_w, started)) = ds_u.get() else {
                return;
            };
            if !started {
                if !is_drag_past_threshold(off_x, off_y) {
                    return;
                }
                ds_u.set(Some((sx, sy, start_x, start_w, true)));
                i_u.width_resizing.set(true);
                if let Some(h) = h_u.upgrade() {
                    h.add_css_class("fc-resizing");
                }
                i_u.set_collapse_strip_linked_hover(false);
            }
            let (Some(h), Some(root)) = (h_u.upgrade(), i_u.root.root()) else {
                return;
            };
            let pt = gtk::graphene::Point::new(
                (sx + off_x) as f32,
                (sy + off_y) as f32,
            );
            let Some(sp) = h.compute_point(&root, &pt) else {
                return;
            };
            let delta_x = f64::from(sp.x() - start_x);
            let (max_w, h_px) = {
                let st = i_u.state.borrow();
                (st.max_panel_width, st.panel_height)
            };
            let next_w = compute_dragged_panel_width(start_w, delta_x, max_w);
            i_u.state.borrow_mut().manual_panel_width = Some(next_w);
            i_u.apply_panel_size(next_w, h_px);
            if let Some(cb) = i_u.on_layout_change.borrow().clone() {
                cb();
            }
        });

        let (i_e, h_e, ds_e) =
            (Rc::clone(self), handle.downgrade(), Rc::clone(&drag_state));
        drag.connect_drag_end(move |_, off_x, off_y| {
            let state = ds_e.replace(None);
            let was_resizing = i_e.width_resizing.replace(false);
            let Some(h) = h_e.upgrade() else {
                return;
            };
            h.remove_css_class("fc-resizing");
            h.set_cursor_from_name(Some("pointer"));
            let keep_hover =
                h.state_flags().contains(gtk::StateFlags::PRELIGHT);
            i_e.set_collapse_strip_linked_hover(keep_hover);
            if was_resizing {
                if let Some(cb) = i_e.on_layout_change.borrow().clone() {
                    cb();
                }
            }
            match state {
                Some((_, _, _, _, true)) => {
                    let w = i_e.state.borrow().manual_panel_width;
                    i_e.shell.tx.emit(Msg::SetFocusTagWidth(w));
                }
                Some((sx, sy, _, _, false))
                    if is_within_click_slop(
                        sx + off_x,
                        sy + off_y,
                        h.width(),
                        h.height(),
                    ) =>
                {
                    i_e.shell.tx.emit(Msg::SetFocusTagCollapsed(true));
                }
                _ => {}
            }
        });
        handle.add_controller(drag);

        let rclick = gtk::GestureClick::new();
        rclick.set_button(gdk::BUTTON_SECONDARY);
        let tx_r = self.shell.tx.clone();
        rclick.connect_pressed(move |gesture, _, _, _| {
            gesture.set_state(gtk::EventSequenceState::Claimed);
            tx_r.emit(Msg::SetFocusTagWidth(None));
        });
        handle.add_controller(rclick);

        let motion = gtk::EventControllerMotion::new();
        let (me, ml, hm) =
            (Rc::downgrade(self), Rc::downgrade(self), handle.downgrade());
        motion.connect_enter(move |_, _, _| {
            let (Some(i), Some(h)) = (me.upgrade(), hm.upgrade()) else {
                return;
            };
            if !h.has_css_class("fc-resizing") {
                i.set_collapse_strip_linked_hover(true);
            }
        });
        motion.connect_leave(move |_| {
            if let Some(i) = ml.upgrade() {
                i.set_collapse_strip_linked_hover(false);
            }
        });
        handle.add_controller(motion);
        handle
    }

    fn build_tag_area(self: &Rc<Self>, height: i32) -> gtk::Box {
        let panel = gtk::Box::new(gtk::Orientation::Vertical, 0);
        panel.set_widget_name("fc-tag-panel");
        panel.add_css_class("fc-tag-panel");
        panel.set_focusable(true);
        panel.set_size_request(-1, height);
        panel.set_hexpand(true);
        panel.set_vexpand(true);

        let (header, entry, view_btn, stack) = self.build_tag_header();
        panel.append(&header);

        let body_slot = gtk::Box::new(gtk::Orientation::Vertical, 0);
        body_slot.set_vexpand(true);
        body_slot.set_hexpand(true);

        let stowed_slot = gtk::Box::new(gtk::Orientation::Vertical, 0);
        stowed_slot.set_valign(gtk::Align::End);
        stowed_slot.set_hexpand(true);

        let overlay = gtk::Overlay::new();
        overlay.set_vexpand(true);
        overlay.set_hexpand(true);
        overlay.set_child(Some(&body_slot));
        overlay.add_overlay(&stowed_slot);
        overlay.set_measure_overlay(&stowed_slot, false);

        self.refs.replace(Some(TagAreaRefs {
            filter_entry: entry.downgrade(),
            view_mode_btn: view_btn.downgrade(),
            view_mode_stack: stack.downgrade(),
            body_slot: body_slot.downgrade(),
            stowed_slot: stowed_slot.downgrade(),
            main_scroll: RefCell::new(None),
            stowed_scroll: RefCell::new(None),
            main_container: RefCell::new(None),
            stowed_container: RefCell::new(None),
            main_type_col_w: Cell::new(40),
            stowed_type_col_w: Cell::new(40),
            stowed_bar: RefCell::new(None),
            stowed_drawer: RefCell::new(None),
            tag_widgets: RefCell::new(Vec::new()),
        }));

        self.attach_panel_shortcuts(&panel);
        self.fill_slots(&body_slot, &stowed_slot);
        self.sync_view_mode_button();
        panel.append(&overlay);
        panel
    }

    fn attach_panel_shortcuts(self: &Rc<Self>, panel: &gtk::Box) {
        let key_ctrl = gtk::EventControllerKey::new();
        key_ctrl.set_propagation_phase(gtk::PropagationPhase::Capture);
        let (inner, panel_w) = (Rc::clone(self), panel.downgrade());
        key_ctrl.connect_key_pressed(move |_, keyval, _, mods| {
            if inner.editing_key.borrow().is_some()
                || is_editable_focused(&panel_w)
            {
                return glib::Propagation::Proceed;
            }
            if mods.contains(gdk::ModifierType::ALT_MASK) {
                let delta = match keyval {
                    gdk::Key::Up => Some(-1),
                    gdk::Key::Down => Some(1),
                    _ => None,
                };
                if let Some(d) = delta {
                    let selected = inner.state.borrow().selected_key.clone();
                    if let Some(key) = selected {
                        if let Some((ty, _)) = key.split_once(':') {
                            let in_stowed = inner.state.borrow().is_stowed(ty);
                            inner.shell.tx.emit(Msg::FocusTagMoveTypeStep {
                                tag_type: TagType::from(ty),
                                in_stowed,
                                delta: d,
                            });
                            return glib::Propagation::Stop;
                        }
                    }
                }
            }
            if !mods.intersects(
                gdk::ModifierType::CONTROL_MASK
                    | gdk::ModifierType::ALT_MASK
                    | gdk::ModifierType::SUPER_MASK,
            ) {
                match keyval {
                    gdk::Key::Up => {
                        inner.shell.tx.emit(Msg::FocusTagStepSelection(-1));
                        return glib::Propagation::Stop;
                    }
                    gdk::Key::Down => {
                        inner.shell.tx.emit(Msg::FocusTagStepSelection(1));
                        return glib::Propagation::Stop;
                    }
                    gdk::Key::F2 => {
                        inner.shell.tx.emit(Msg::EditSelectedTag);
                        return glib::Propagation::Stop;
                    }
                    gdk::Key::Delete => {
                        if inner.state.borrow().selected_key.is_some() {
                            inner.shell.tx.emit(Msg::DeleteSelectedFocusTag);
                            return glib::Propagation::Stop;
                        }
                    }
                    gdk::Key::Escape => {
                        let had = inner
                            .state
                            .borrow_mut()
                            .selected_key
                            .take()
                            .is_some();
                        if had {
                            inner.sync_selection_and_flash_in_place();
                            return glib::Propagation::Stop;
                        }
                    }
                    _ => {}
                }
            }
            glib::Propagation::Proceed
        });
        panel.add_controller(key_ctrl);
    }

    fn build_tag_header(
        self: &Rc<Self>,
    ) -> (gtk::Box, gtk::Entry, gtk::Button, gtk::Stack) {
        let (view_mode, filter_text) = {
            let st = self.state.borrow();
            (st.view_mode, st.filter.clone())
        };
        let header = gtk::Box::new(gtk::Orientation::Vertical, 0);
        header.add_css_class("fc-tag-header");

        let row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        let entry = gtk::Entry::new();
        entry.set_widget_name("fc-filter-entry");
        entry.add_css_class("fc-filter-entry");
        entry.set_width_chars(3);
        entry.set_max_width_chars(8);
        entry.set_hexpand(true);
        entry.set_icon_from_icon_name(
            gtk::EntryIconPosition::Primary,
            Some("system-search-symbolic"),
        );
        entry.set_text(&filter_text);
        if !filter_text.is_empty() {
            entry.set_icon_from_icon_name(
                gtk::EntryIconPosition::Secondary,
                Some("window-close-symbolic"),
            );
        }

        let view_btn = gtk::Button::new();
        view_btn.set_widget_name("fc-view-mode-btn");
        view_btn.add_css_class("fc-view-mode-btn");
        view_btn.set_valign(gtk::Align::Center);
        view_btn.set_cursor_from_name(Some("pointer"));

        let stack = gtk::Stack::new();
        stack.set_hhomogeneous(true);
        stack.set_vhomogeneous(true);
        stack.set_transition_type(gtk::StackTransitionType::None);
        stack.add_named(
            &resource_icon_image(
                "typedtag-label-symbolic.svg",
                "fc-mode-label",
                16,
            ),
            Some(FocusTagViewMode::LabelList.stack_name()),
        );
        stack.add_named(
            &resource_icon_image("typedtag-symbolic.svg", "fc-mode-tag", 16),
            Some(FocusTagViewMode::TagList.stack_name()),
        );
        let cloud = gtk::Image::from_icon_name("weather-overcast-symbolic");
        cloud.set_pixel_size(16);
        stack.add_named(&cloud, Some(FocusTagViewMode::TagCloud.stack_name()));
        stack.set_visible_child_name(view_mode.stack_name());
        view_btn.set_child(Some(&stack));

        row.append(&entry);
        row.append(&view_btn);
        header.append(&row);

        let i_f = Rc::clone(self);
        entry.connect_changed(move |e| {
            let txt = e.text().to_string();
            let icon = (!txt.is_empty()).then_some("window-close-symbolic");
            e.set_icon_from_icon_name(gtk::EntryIconPosition::Secondary, icon);
            {
                let mut st = i_f.state.borrow_mut();
                st.filter = txt;
                st.stowed_manual_override = None;
            }
            i_f.refresh_slots();
        });
        entry.connect_icon_press(|e, pos| {
            if pos == gtk::EntryIconPosition::Secondary {
                e.set_text("");
            }
        });
        let i_act = Rc::clone(self);
        entry.connect_activate(move |e| {
            let qa = {
                let st = i_act.state.borrow();
                if st.readonly || !st.can_mutate {
                    None
                } else {
                    parse_quick_add(&e.text(), &st.raw_tags)
                }
            };
            if let Some(tag) = qa {
                e.set_text("");
                i_act.shell.tx.emit(Msg::AttachTagWithRank {
                    tag,
                    ordered_types: Vec::new(),
                    insert_before: None,
                    stow: false,
                });
            }
        });

        let (entry_esc, i_nav) = (entry.downgrade(), Rc::clone(self));
        let key_ctrl = gtk::EventControllerKey::new();
        key_ctrl.connect_key_pressed(move |_, keyval, _, mods| {
            if keyval == gdk::Key::Escape {
                if let Some(e) = entry_esc.upgrade() {
                    if !e.text().is_empty() {
                        e.set_text("");
                        return glib::Propagation::Stop;
                    }
                }
            }
            if !mods.intersects(
                gdk::ModifierType::CONTROL_MASK
                    | gdk::ModifierType::ALT_MASK
                    | gdk::ModifierType::SUPER_MASK,
            ) {
                let delta = match keyval {
                    gdk::Key::Down => Some(1),
                    gdk::Key::Up => Some(-1),
                    _ => None,
                };
                if let Some(d) = delta {
                    i_nav.shell.tx.emit(Msg::FocusTagStepSelection(d));
                    if let Some(p) = i_nav
                        .panel_ref
                        .borrow()
                        .as_ref()
                        .and_then(|w| w.upgrade())
                    {
                        p.grab_focus();
                    }
                    return glib::Propagation::Stop;
                }
            }
            glib::Propagation::Proceed
        });
        entry.add_controller(key_ctrl);

        let i_cyc = Rc::clone(self);
        view_btn.connect_clicked(move |_| {
            let next = i_cyc.state.borrow().view_mode.next();
            i_cyc.shell.tx.emit(Msg::SetFocusTagViewMode(next));
        });

        let rclick = gtk::GestureClick::new();
        rclick.set_button(gdk::BUTTON_SECONDARY);
        let (i_menu, btn_w) = (Rc::clone(self), view_btn.downgrade());
        rclick.connect_pressed(move |gesture, _, x, y| {
            gesture.set_state(gtk::EventSequenceState::Claimed);
            let Some(anchor) = btn_w.upgrade() else {
                return;
            };
            let current = i_menu.state.borrow().view_mode;
            let menu = gtk::Box::new(gtk::Orientation::Vertical, 2);
            for mode in FocusTagViewMode::ALL {
                let btn = gtk::Button::new();
                btn.add_css_class("flat");
                btn.set_cursor_from_name(Some("pointer"));
                let r = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                let icon = gtk::Image::from_icon_name(if mode == current {
                    "object-select-symbolic"
                } else {
                    ""
                });
                icon.set_pixel_size(14);
                let lbl = gtk::Label::new(Some(mode.label()));
                lbl.set_xalign(0.0);
                r.append(&icon);
                r.append(&lbl);
                btn.set_child(Some(&r));
                let (tx, panel) =
                    (i_menu.shell.tx.clone(), i_menu.shell.panel.clone());
                btn.connect_clicked(move |_| {
                    panel.close();
                    tx.emit(Msg::SetFocusTagViewMode(mode));
                });
                menu.append(&btn);
            }
            i_menu.shell.panel.open(&anchor, x, y, &menu);
        });
        view_btn.add_controller(rclick);
        (header, entry, view_btn, stack)
    }

    fn sync_view_mode_button(&self) {
        let mode = self.state.borrow().view_mode;
        let refs_b = self.refs.borrow();
        let Some(refs) = refs_b.as_ref() else {
            return;
        };
        if let Some(stack) = refs.view_mode_stack.upgrade() {
            stack.set_visible_child_name(mode.stack_name());
        }
        if let Some(btn) = refs.view_mode_btn.upgrade() {
            let next = mode.next();
            let tip = format!(
                "現在: {} (クリックで {} / 右クリックで選択)",
                mode.label(),
                next.label()
            );
            btn.set_tooltip_text(Some(&tip));
        }
    }

    fn refresh_slots(self: &Rc<Self>) {
        clear_ghost_preview(self);
        self.editing_key.replace(None);
        let saved = self.refs.borrow().as_ref().and_then(|r| {
            let main_y = r
                .main_scroll
                .borrow()
                .as_ref()
                .and_then(|w| w.upgrade())
                .map(|s| s.vadjustment().value())
                .unwrap_or(0.0);
            let stowed_y = r
                .stowed_scroll
                .borrow()
                .as_ref()
                .and_then(|w| w.upgrade())
                .map(|s| s.vadjustment().value())
                .unwrap_or(0.0);
            Some((
                r.body_slot.upgrade()?,
                r.stowed_slot.upgrade()?,
                main_y,
                stowed_y,
            ))
        });
        if let Some((body_slot, stowed_slot, main_y, stowed_y)) = saved {
            self.fill_slots(&body_slot, &stowed_slot);
            if main_y > 0.0 || stowed_y > 0.0 {
                let weak = Rc::downgrade(self);
                glib::idle_add_local_once(move || {
                    let Some(inner) = weak.upgrade() else {
                        return;
                    };
                    let refs_b = inner.refs.borrow();
                    let Some(refs) = refs_b.as_ref() else {
                        return;
                    };
                    if main_y > 0.0 {
                        if let Some(s) = refs
                            .main_scroll
                            .borrow()
                            .as_ref()
                            .and_then(|w| w.upgrade())
                        {
                            s.vadjustment().set_value(main_y);
                        }
                    }
                    if stowed_y > 0.0 {
                        if let Some(s) = refs
                            .stowed_scroll
                            .borrow()
                            .as_ref()
                            .and_then(|w| w.upgrade())
                        {
                            s.vadjustment().set_value(stowed_y);
                        }
                    }
                });
            }
        }
        self.sync_view_mode_button();
    }

    fn max_stowed_height(&self) -> i32 {
        let avail_h = self
            .refs
            .borrow()
            .as_ref()
            .and_then(|r| r.body_slot.upgrade())
            .map(|b| b.height())
            .unwrap_or(0);
        let fallback = self.state.borrow().panel_height - 60;
        ((if avail_h > 0 { avail_h } else { fallback }) - 60)
            .max(STOWED_DRAWER_MIN_H)
    }

    fn fill_slots(
        self: &Rc<Self>,
        body_slot: &gtk::Box,
        stowed_slot: &gtk::Box,
    ) {
        clear(body_slot);
        clear(stowed_slot);
        if let Some(refs) = self.refs.borrow().as_ref() {
            refs.tag_widgets.borrow_mut().clear();
            refs.main_scroll.replace(None);
            refs.stowed_scroll.replace(None);
            refs.main_container.replace(None);
            refs.stowed_container.replace(None);
            refs.main_type_col_w.set(40);
            refs.stowed_type_col_w.set(40);
            refs.stowed_bar.replace(None);
            refs.stowed_drawer.replace(None);
        }
        let (main, stowed, view_mode, expanded, manual_h, qa, has_filter) = {
            let st = self.state.borrow();
            let (m, s) = st.partitioned(&self.catalog);
            let exp = st.effective_stowed_expanded(s.len());
            let qa = if st.readonly || !st.can_mutate {
                None
            } else {
                parse_quick_add(&st.filter, &st.raw_tags)
            };
            (
                m,
                s,
                st.view_mode,
                exp,
                st.manual_stowed_height,
                qa,
                !st.filter.trim().is_empty(),
            )
        };
        let drawer_h = if expanded {
            resolve_stowed_drawer_height(
                stowed.len(),
                view_mode,
                manual_h,
                self.max_stowed_height(),
            )
        } else {
            STOWED_BAR_HEIGHT
        };
        let scroll = gtk::ScrolledWindow::new();
        scroll.set_widget_name("fc-main-scroll");
        scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        scroll.set_overlay_scrolling(false);
        scroll.set_vexpand(true);
        scroll.set_margin_bottom(drawer_h);
        scroll.add_css_class("fc-main-drop");
        let empty_hint = (has_filter && stowed.is_empty() && qa.is_none())
            .then_some("type:label 形式で入力し Enter で新規付与");
        self.populate_container(
            &scroll,
            &main,
            false,
            view_mode,
            qa.as_ref(),
            "メインに一致するタグがありません",
            empty_hint,
        );
        attach_main_drop(&scroll, self);
        if let Some(refs) = self.refs.borrow().as_ref() {
            refs.main_scroll.replace(Some(scroll.downgrade()));
        }
        body_slot.append(&scroll);

        let stowed_w = if expanded {
            self.build_stowed_drawer(&stowed, view_mode, drawer_h)
        } else {
            self.build_stowed_bar(&stowed)
        };
        stowed_slot.append(&stowed_w);
    }

    fn build_quick_add_button(self: &Rc<Self>, tag: &TypedTag) -> gtk::Button {
        let is_stowed = self.state.borrow().is_stowed(tag.tag_type().as_str());
        let btn = gtk::Button::new();
        btn.set_widget_name("fc-quick-add-btn");
        btn.add_css_class("fc-quick-add-btn");
        btn.add_css_class("tag-shape-hit");
        btn.set_cursor_from_name(Some("pointer"));
        let pal = style::tag_palette();
        let shape = TagShape::new(TagShapeKind::Tag, 26.0);
        shape.add_css_class("tag-shape-md");
        shape.set_style(pal.ghost());
        let plus = gtk::Image::from_icon_name("list-add-symbolic");
        plus.set_pixel_size(12);
        shape.set_head_child(Some(&plus));
        let ty = gtk::Label::new(Some(tag.tag_type().as_str()));
        ty.add_css_class("tag-shape-type");
        shape.set_type_child(Some(&ty));
        let lbl_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        lbl_row.set_valign(gtk::Align::Center);
        let dest = if is_stowed {
            "収納へ付与"
        } else {
            "付与"
        };
        let text = gtk::Label::new(Some(&format!("{} ({dest})", tag.label)));
        text.add_css_class("tag-shape-label");
        text.set_ellipsize(pango::EllipsizeMode::End);
        let kbd = gtk::Label::new(Some("Enter"));
        kbd.add_css_class("fc-kbd-hint");
        lbl_row.append(&text);
        lbl_row.append(&kbd);
        shape.set_label_child(Some(&lbl_row));
        btn.set_child(Some(&shape));
        let (i_c, tag_c) = (Rc::clone(self), tag.clone());
        btn.connect_clicked(move |_| {
            if let Some(entry) = i_c
                .refs
                .borrow()
                .as_ref()
                .and_then(|r| r.filter_entry.upgrade())
            {
                entry.set_text("");
            }
            i_c.shell.tx.emit(Msg::AttachTagWithRank {
                tag: tag_c.clone(),
                ordered_types: Vec::new(),
                insert_before: None,
                stow: false,
            });
        });
        btn
    }

    #[allow(clippy::too_many_arguments)]
    fn populate_container(
        self: &Rc<Self>,
        scroll: &gtk::ScrolledWindow,
        tags: &[FocusTagItem],
        in_stowed: bool,
        view_mode: FocusTagViewMode,
        quick_add: Option<&TypedTag>,
        empty_text: &str,
        empty_hint: Option<&str>,
    ) {
        let mut group_order: Vec<String> = Vec::new();
        let mut group_idx_for = |ty: &str| -> usize {
            if let Some(pos) = group_order.iter().position(|s| s == ty) {
                pos
            } else {
                group_order.push(ty.to_string());
                group_order.len() - 1
            }
        };
        let type_col_w = if view_mode == FocusTagViewMode::TagList {
            compute_adaptive_type_col_width(tags)
        } else {
            40
        };
        if let Some(refs) = self.refs.borrow().as_ref() {
            if in_stowed {
                refs.stowed_type_col_w.set(type_col_w);
            } else {
                refs.main_type_col_w.set(type_col_w);
            }
        }
        if view_mode.is_list() {
            let list_box = gtk::Box::new(gtk::Orientation::Vertical, 1);
            list_box.add_css_class("fc-list-box");
            if let Some(qa) = quick_add {
                list_box.append(&self.build_quick_add_button(qa));
            }
            if tags.is_empty() && quick_add.is_none() {
                append_empty(&list_box, empty_text, empty_hint);
            } else if view_mode == FocusTagViewMode::TagList {
                let mut i = 0;
                while i < tags.len() {
                    let ty = tags[i].tag_type.as_str();
                    let mut end = i + 1;
                    while end < tags.len() && tags[end].tag_type == ty {
                        end += 1;
                    }
                    let g_idx = group_idx_for(ty);
                    let is_sep = i > 0;
                    if end - i >= 2 {
                        list_box.append(&self.build_multi_label_group(
                            &tags[i..end],
                            in_stowed,
                            g_idx,
                            is_sep,
                            type_col_w,
                        ));
                    } else {
                        list_box.append(&self.build_tag_item(
                            &tags[i],
                            in_stowed,
                            g_idx,
                            view_mode,
                            false,
                            is_sep,
                            type_col_w,
                            CLOUD_MID_PX,
                            0.5,
                        ));
                    }
                    i = end;
                }
            } else {
                let mut prev: Option<&str> = None;
                for tag in tags {
                    let g_idx = group_idx_for(&tag.tag_type);
                    let is_cont = prev == Some(tag.tag_type.as_str());
                    let is_sep = !is_cont && prev.is_some();
                    prev = Some(tag.tag_type.as_str());
                    list_box.append(&self.build_tag_item(
                        tag,
                        in_stowed,
                        g_idx,
                        view_mode,
                        is_cont,
                        is_sep,
                        type_col_w,
                        CLOUD_MID_PX,
                        0.5,
                    ));
                }
            }
            if let Some(refs) = self.refs.borrow().as_ref() {
                let w = list_box.clone().upcast::<gtk::Widget>().downgrade();
                if in_stowed {
                    refs.stowed_container.replace(Some(w));
                } else {
                    refs.main_container.replace(Some(w));
                }
            }
            scroll.set_child(Some(&list_box));
            return;
        }
        let wrap = WrapBox::new_centered(6, 4);
        wrap.add_css_class("fc-wrap-pad");
        let (min_r, max_r) = rank_range(tags, &self.catalog);
        if tags.is_empty() && quick_add.is_none() {
            let col = gtk::Box::new(gtk::Orientation::Vertical, 2);
            append_empty(&col, empty_text, empty_hint);
            wrap.append(&col);
        } else {
            for tag in tags {
                let g_idx = group_idx_for(&tag.tag_type);
                let r = self.catalog.type_rank(&tag.tag.tag_type());
                let sz = cloud_font_size_px(r, min_r, max_r);
                let t = if max_r > min_r {
                    ((r - min_r) as f64 / (max_r - min_r) as f64)
                        .clamp(0.0, 1.0)
                } else {
                    0.5
                };
                wrap.append(&self.build_tag_item(
                    tag, in_stowed, g_idx, view_mode, false, false, 40, sz, t,
                ));
            }
        }
        if let Some(refs) = self.refs.borrow().as_ref() {
            let w = wrap.clone().upcast::<gtk::Widget>().downgrade();
            if in_stowed {
                refs.stowed_container.replace(Some(w));
            } else {
                refs.main_container.replace(Some(w));
            }
        }
        if let Some(qa) = quick_add {
            let outer = gtk::Box::new(gtk::Orientation::Vertical, 4);
            let btn = self.build_quick_add_button(qa);
            btn.set_margin_start(4);
            btn.set_margin_end(4);
            btn.set_margin_top(4);
            outer.append(&btn);
            outer.append(&wrap);
            scroll.set_child(Some(&outer));
        } else {
            scroll.set_child(Some(&wrap));
        }
    }

    fn build_stowed_bar(self: &Rc<Self>, stowed: &[FocusTagItem]) -> gtk::Box {
        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        bar.set_widget_name("fc-stowed-bar");
        bar.add_css_class("fc-stowed-bar");
        bar.set_size_request(-1, STOWED_BAR_HEIGHT);
        bar.set_cursor_from_name(Some("pointer"));
        bar.set_tooltip_text(Some("クリックで展開 / メインからドロップで収納"));

        let icon = gtk::Image::from_icon_name("pan-up-symbolic");
        icon.set_pixel_size(14);
        let title = gtk::Label::new(Some("収納"));
        title.add_css_class("fc-stowed-title");
        title.set_valign(gtk::Align::Center);
        let count = gtk::Label::new(Some(&stowed.len().to_string()));
        count.add_css_class("fc-stowed-count");
        count.set_valign(gtk::Align::Center);
        let summary_text = stowed_types_summary(stowed);
        let summary = gtk::Label::new(Some(&summary_text));
        summary.set_widget_name("fc-stowed-summary");
        summary.add_css_class("fc-stowed-summary");
        summary.set_hexpand(true);
        summary.set_halign(gtk::Align::Fill);
        summary.set_width_chars(0);
        summary.set_xalign(0.0);
        summary.set_ellipsize(pango::EllipsizeMode::End);

        bar.append(&icon);
        bar.append(&title);
        bar.append(&count);
        bar.append(&summary);

        let click = gtk::GestureClick::new();
        click.set_button(gdk::BUTTON_PRIMARY);
        let (i_c, bar_w) = (Rc::clone(self), bar.downgrade());
        click.connect_released(move |_, _, x, y| {
            let Some(w) = bar_w.upgrade() else {
                return;
            };
            if is_within_click_slop(x, y, w.width(), w.height()) {
                toggle_stowed(&i_c);
            }
        });
        bar.add_controller(click);
        attach_stowed_bar_drop(&bar, self);
        if let Some(refs) = self.refs.borrow().as_ref() {
            refs.stowed_bar.replace(Some(bar.downgrade()));
        }
        bar
    }

    fn build_stowed_height_handle(
        self: &Rc<Self>,
        drawer: &gtk::Box,
    ) -> gtk::Box {
        let handle = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        handle.set_widget_name("fc-stowed-resize-handle");
        handle.add_css_class("fc-stowed-resize-handle");
        handle.set_size_request(-1, STOWED_HANDLE_H);
        handle.set_hexpand(true);
        handle.set_cursor_from_name(Some("row-resize"));
        handle.set_tooltip_text(Some(
            "ドラッグで高さを変更 / ダブルクリック・右クリックで自動高さに戻す",
        ));
        let ds: Rc<Cell<Option<(f64, f64, f32, i32)>>> =
            Rc::new(Cell::new(None));
        let drag = gtk::GestureDrag::new();
        drag.set_button(gdk::BUTTON_PRIMARY);
        let (i_b, h_b, d_b, ds_b) = (
            Rc::clone(self),
            handle.downgrade(),
            drawer.downgrade(),
            Rc::clone(&ds),
        );
        drag.connect_drag_begin(move |_, x, y| {
            let (Some(h), Some(d), Some(p)) = (
                h_b.upgrade(),
                d_b.upgrade(),
                i_b.panel_ref.borrow().as_ref().and_then(|w| w.upgrade()),
            ) else {
                return;
            };
            let pt = gtk::graphene::Point::new(x as f32, y as f32);
            let Some(sp) = h.compute_point(&p, &pt) else {
                return;
            };
            let start_h = if d.height() > 0 {
                d.height()
            } else {
                let st = i_b.state.borrow();
                let (_, stowed) = st.partitioned(&i_b.catalog);
                resolve_stowed_drawer_height(
                    stowed.len(),
                    st.view_mode,
                    st.manual_stowed_height,
                    i_b.max_stowed_height(),
                )
            };
            ds_b.set(Some((x, y, sp.y(), start_h)));
            h.add_css_class("fc-resizing");
        });
        let (i_u, h_u, d_u, ds_u) = (
            Rc::clone(self),
            handle.downgrade(),
            drawer.downgrade(),
            Rc::clone(&ds),
        );
        drag.connect_drag_update(move |_, ox, oy| {
            let Some((sx, sy, start_y, start_h)) = ds_u.get() else {
                return;
            };
            let (Some(h), Some(d), Some(p)) = (
                h_u.upgrade(),
                d_u.upgrade(),
                i_u.panel_ref.borrow().as_ref().and_then(|w| w.upgrade()),
            ) else {
                return;
            };
            let pt =
                gtk::graphene::Point::new((sx + ox) as f32, (sy + oy) as f32);
            let Some(sp) = h.compute_point(&p, &pt) else {
                return;
            };
            let delta = f64::from(sp.y() - start_y);
            let next_h = compute_dragged_stowed_height(
                start_h,
                delta,
                i_u.max_stowed_height(),
            );
            i_u.state.borrow_mut().manual_stowed_height = Some(next_h);
            d.set_size_request(-1, next_h);
            if let Some(s) = i_u
                .refs
                .borrow()
                .as_ref()
                .and_then(|r| r.main_scroll.borrow().clone())
                .and_then(|w| w.upgrade())
            {
                s.set_margin_bottom(next_h);
            }
        });
        let (i_e, h_e, ds_e) =
            (Rc::clone(self), handle.downgrade(), Rc::clone(&ds));
        drag.connect_drag_end(move |_, _, _| {
            if ds_e.replace(None).is_some() {
                let h = i_e.state.borrow().manual_stowed_height;
                i_e.shell.tx.emit(Msg::SetFocusStowedHeight(h));
            }
            if let Some(h) = h_e.upgrade() {
                h.remove_css_class("fc-resizing");
            }
        });
        handle.add_controller(drag);

        let reset = {
            let (i_r, d_r) = (Rc::clone(self), drawer.downgrade());
            Rc::new(move || {
                let auto_h = {
                    let mut st = i_r.state.borrow_mut();
                    st.manual_stowed_height = None;
                    let (_, stowed) = st.partitioned(&i_r.catalog);
                    model::stowed_drawer_height(stowed.len(), st.view_mode)
                };
                if let Some(d) = d_r.upgrade() {
                    d.set_size_request(-1, auto_h);
                }
                if let Some(s) = i_r
                    .refs
                    .borrow()
                    .as_ref()
                    .and_then(|r| r.main_scroll.borrow().clone())
                    .and_then(|w| w.upgrade())
                {
                    s.set_margin_bottom(auto_h);
                }
                i_r.shell.tx.emit(Msg::SetFocusStowedHeight(None));
            })
        };
        let dbl = gtk::GestureClick::new();
        dbl.set_button(gdk::BUTTON_PRIMARY);
        let r_dbl = Rc::clone(&reset);
        dbl.connect_pressed(move |_, n, _, _| {
            if n == 2 {
                r_dbl();
            }
        });
        handle.add_controller(dbl);
        let rc = gtk::GestureClick::new();
        rc.set_button(gdk::BUTTON_SECONDARY);
        rc.connect_pressed(move |g, _, _, _| {
            g.set_state(gtk::EventSequenceState::Claimed);
            reset();
        });
        handle.add_controller(rc);
        handle
    }

    fn build_stowed_drawer(
        self: &Rc<Self>,
        stowed: &[FocusTagItem],
        view_mode: FocusTagViewMode,
        height: i32,
    ) -> gtk::Box {
        let drawer = gtk::Box::new(gtk::Orientation::Vertical, 0);
        drawer.set_widget_name("fc-stowed-drawer");
        drawer.add_css_class("fc-stowed-drawer");
        drawer.set_size_request(-1, height);
        drawer.append(&self.build_stowed_height_handle(&drawer));

        let header = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        header.set_widget_name("fc-stowed-drawer-header");
        header.add_css_class("fc-stowed-drawer-header");
        header.set_cursor_from_name(Some("pointer"));
        header.set_tooltip_text(Some("クリックで折りたたむ"));
        let icon = gtk::Image::from_icon_name("pan-down-symbolic");
        icon.set_pixel_size(14);
        let title = gtk::Label::new(Some("収納"));
        title.add_css_class("fc-stowed-title");
        title.set_valign(gtk::Align::Center);
        let count = gtk::Label::new(Some(&stowed.len().to_string()));
        count.add_css_class("fc-stowed-count");
        count.set_valign(gtk::Align::Center);
        header.append(&icon);
        header.append(&title);
        header.append(&count);

        let click = gtk::GestureClick::new();
        click.set_button(gdk::BUTTON_PRIMARY);
        let (i_c, hdr_w) = (Rc::clone(self), header.downgrade());
        click.connect_released(move |_, _, x, y| {
            let Some(w) = hdr_w.upgrade() else {
                return;
            };
            if is_within_click_slop(x, y, w.width(), w.height()) {
                toggle_stowed(&i_c);
            }
        });
        header.add_controller(click);
        drawer.append(&header);

        let scroll = gtk::ScrolledWindow::new();
        scroll.set_widget_name("fc-stowed-scroll");
        scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        scroll.set_overlay_scrolling(false);
        scroll.set_vexpand(true);
        self.populate_container(
            &scroll,
            stowed,
            true,
            view_mode,
            None,
            "収納されたタグはありません",
            None,
        );
        attach_stowed_scroll_drop(&scroll, self);
        if let Some(refs) = self.refs.borrow().as_ref() {
            refs.stowed_scroll.replace(Some(scroll.downgrade()));
            refs.stowed_drawer.replace(Some(drawer.downgrade()));
        }
        drawer.append(&scroll);
        drawer
    }

    fn build_multi_label_group(
        self: &Rc<Self>,
        items: &[FocusTagItem],
        in_stowed: bool,
        group_idx: usize,
        is_sep: bool,
        type_col_w: i32,
    ) -> gtk::Box {
        let group_row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        group_row.add_css_class("fc-list-row");
        group_row.set_hexpand(true);
        set_class(&group_row, "fc-list-group-sep", is_sep);

        let pal = style::tag_palette();
        let sh = TagShape::new(TagShapeKind::MultiLabelTag, 25.0);
        sh.add_css_class("tag-shape-md");
        sh.set_style(pal.focus_card());
        sh.set_type_min_width(type_col_w);
        sh.set_type_align(gtk::Align::Start);
        sh.set_hexpand(true);
        sh.set_halign(gtk::Align::Fill);

        let first = &items[0];
        let (needle, tokens) = {
            let st = self.state.borrow();
            (
                st.filter.trim().to_lowercase(),
                parse_filter_tokens(&st.filter),
            )
        };
        let first_masks = (!tokens.is_empty()).then(|| {
            compute_filter_match_masks(
                &first.tag_type,
                &first.display_label,
                &tokens,
            )
        });
        let ty_box = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        ty_box.set_valign(gtk::Align::Center);
        ty_box.set_hexpand(true);
        let ty_lbl = gtk::Label::new(Some(first.tag_type.as_str()));
        ty_lbl.set_widget_name("fc-row-type-col");
        ty_lbl.add_css_class("fc-row-type-col");
        ty_lbl.add_css_class("tag-shape-type");
        if let Some((ty_m, _)) = &first_masks {
            ty_lbl.set_markup(&format_highlighted_markup(
                &first.tag_type,
                ty_m,
                COLOR_TYPE_MATCH,
                COLOR_TYPE_UNMATCH,
            ));
        }
        ty_lbl.set_xalign(0.0);
        ty_lbl.set_halign(gtk::Align::Fill);
        ty_lbl.set_hexpand(true);
        ty_lbl.set_valign(gtk::Align::Center);
        disable_label_hyphens(&ty_lbl);
        ty_lbl.set_wrap(true);
        ty_lbl.set_wrap_mode(pango::WrapMode::WordChar);
        ty_lbl.set_max_width_chars(1);
        ty_box.append(&ty_lbl);
        attach_tag_drag_source(&ty_box, first, false, self);
        sh.set_type_child(Some(&ty_box));

        let zone = if in_stowed { "stowed" } else { "main" };
        let type_rank = self.catalog.type_rank(&first.tag.tag_type());
        let mut label_widgets: Vec<gtk::Widget> =
            Vec::with_capacity(items.len());
        for item in items {
            let key = item.key();
            let (selected, flashed) = {
                let st = self.state.borrow();
                (
                    st.selected_key.as_deref() == Some(key.as_str()),
                    st.flashed_key.as_deref() == Some(key.as_str()),
                )
            };
            let exact = is_exact_filter_match(item, &needle);
            let masks = (!tokens.is_empty()).then(|| {
                compute_filter_match_masks(
                    &item.tag_type,
                    &item.display_label,
                    &tokens,
                )
            });
            let slot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            slot.set_widget_name(&format!("fc-tag-{zone}-{key}"));
            slot.add_css_class("fc-multi-label-slot");
            set_class(&slot, "fc-list-row-selected", selected);
            set_class(&slot, "fc-list-row-exact", exact);
            set_class(&slot, "fc-row-flash", flashed);
            slot.set_hexpand(true);
            slot.set_vexpand(true);
            slot.set_valign(gtk::Align::Fill);
            let tip = format!(
                "{}\nType rank: {}{}",
                item.display_text(),
                format_rank_r(type_rank),
                if item.removable {
                    ""
                } else {
                    " (解除不可)"
                }
            );
            slot.set_tooltip_text(Some(&tip));

            let lbl_box = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            lbl_box.set_valign(gtk::Align::Center);
            lbl_box.set_hexpand(true);
            append_label_widget(&lbl_box, item, masks.as_ref());
            if let Some(suf) = &item.suffix {
                let sl = gtk::Label::new(Some(suf));
                sl.add_css_class("fc-row-suffix");
                sl.add_css_class("tag-shape-suffix");
                sl.set_valign(gtk::Align::Center);
                lbl_box.append(&sl);
            }
            slot.append(&lbl_box);
            self.attach_tag_click(&slot, item, false);
            attach_tag_drag_source(&slot, item, false, self);
            self.attach_tag_context_menu(&slot, item, in_stowed, false);
            if let Some(refs) = self.refs.borrow().as_ref() {
                refs.tag_widgets.borrow_mut().push(TagWidgetEntry {
                    key,
                    item: item.clone(),
                    in_stowed,
                    group_idx,
                    view_mode: FocusTagViewMode::TagList,
                    in_multi: true,
                    widget: slot.downgrade(),
                    shape: sh.downgrade(),
                });
            }
            label_widgets.push(slot.upcast());
        }
        sh.set_label_children(label_widgets);
        group_row.append(&sh);
        group_row
    }

    #[allow(clippy::too_many_arguments)]
    fn build_tag_item(
        self: &Rc<Self>,
        item: &FocusTagItem,
        in_stowed: bool,
        group_idx: usize,
        view_mode: FocusTagViewMode,
        is_cont: bool,
        is_sep: bool,
        type_col_w: i32,
        cloud_sz: f64,
        cloud_t: f64,
    ) -> gtk::Box {
        let key = item.key();
        let label_only = view_mode.is_label_only();
        let (type_rank, exact, selected, flashed, tokens) = {
            let st = self.state.borrow();
            let needle = st.filter.trim().to_lowercase();
            (
                self.catalog.type_rank(&item.tag.tag_type()),
                is_exact_filter_match(item, &needle),
                st.selected_key.as_deref() == Some(key.as_str()),
                st.flashed_key.as_deref() == Some(key.as_str()),
                parse_filter_tokens(&st.filter),
            )
        };
        let masks = (!tokens.is_empty()).then(|| {
            compute_filter_match_masks(
                &item.tag_type,
                &item.display_label,
                &tokens,
            )
        });
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let zone = if in_stowed { "stowed" } else { "main" };
        row.set_widget_name(&format!("fc-tag-{zone}-{key}"));
        match view_mode {
            FocusTagViewMode::TagCloud => {
                row.add_css_class("fc-cloud-item");
                set_class(&row, "fc-cloud-item-selected", selected);
                set_class(&row, "fc-cloud-item-exact", exact);
                set_class(&row, "fc-cloud-item-flash", flashed);
            }
            FocusTagViewMode::LabelList | FocusTagViewMode::TagList => {
                row.add_css_class("fc-list-row");
                row.set_hexpand(true);
                set_class(&row, "fc-list-group-sep", is_sep);
                set_class(&row, "fc-list-row-cont", is_cont);
                set_class(&row, "fc-list-row-selected", selected);
                set_class(&row, "fc-list-row-exact", exact);
                set_class(&row, "fc-row-flash", flashed);
            }
        }
        let tip = format!(
            "{}\nType rank: {}{}",
            item.display_text(),
            format_rank_r(type_rank),
            if item.removable {
                ""
            } else {
                " (解除不可)"
            }
        );
        row.set_tooltip_text(Some(&tip));

        let pal = style::tag_palette();
        let shape = match view_mode {
            FocusTagViewMode::TagList => {
                let sh = TagShape::new(TagShapeKind::Tag, 25.0);
                sh.add_css_class("tag-shape-md");
                sh.set_style(pal.focus_card());
                sh.set_type_min_width(type_col_w);
                sh.set_type_align(gtk::Align::Start);
                sh.set_hexpand(true);
                sh.set_halign(gtk::Align::Fill);
                let ty_text = if is_cont { "" } else { item.tag_type.as_str() };
                let ty_lbl = gtk::Label::new(Some(ty_text));
                ty_lbl.set_widget_name("fc-row-type-col");
                ty_lbl.add_css_class("fc-row-type-col");
                ty_lbl.add_css_class("tag-shape-type");
                if !is_cont {
                    if let Some((ty_m, _)) = &masks {
                        ty_lbl.set_markup(&format_highlighted_markup(
                            &item.tag_type,
                            ty_m,
                            COLOR_TYPE_MATCH,
                            COLOR_TYPE_UNMATCH,
                        ));
                    }
                }
                ty_lbl.set_xalign(0.0);
                ty_lbl.set_halign(gtk::Align::Fill);
                ty_lbl.set_valign(gtk::Align::Center);
                disable_label_hyphens(&ty_lbl);
                ty_lbl.set_wrap(true);
                ty_lbl.set_wrap_mode(pango::WrapMode::WordChar);
                ty_lbl.set_max_width_chars(1);
                sh.set_type_child(Some(&ty_lbl));

                let lbl_box = gtk::Box::new(gtk::Orientation::Horizontal, 0);
                lbl_box.set_valign(gtk::Align::Center);
                lbl_box.set_hexpand(true);
                append_label_widget(&lbl_box, item, masks.as_ref());
                if let Some(suf) = &item.suffix {
                    let sl = gtk::Label::new(Some(suf));
                    sl.add_css_class("fc-row-suffix");
                    sl.add_css_class("tag-shape-suffix");
                    sl.set_valign(gtk::Align::Center);
                    lbl_box.append(&sl);
                }
                sh.set_label_child(Some(&lbl_box));
                sh
            }
            FocusTagViewMode::LabelList => {
                let sh = TagShape::new(TagShapeKind::Label, 25.0);
                sh.add_css_class("tag-shape-md");
                sh.set_style(pal.focus_card());
                sh.set_hexpand(true);
                sh.set_halign(gtk::Align::Fill);
                let lbl_box = gtk::Box::new(gtk::Orientation::Horizontal, 0);
                lbl_box.set_valign(gtk::Align::Center);
                lbl_box.set_hexpand(true);
                append_label_widget(&lbl_box, item, masks.as_ref());
                if let Some(suf) = &item.suffix {
                    let sl = gtk::Label::new(Some(suf));
                    sl.add_css_class("fc-row-suffix");
                    sl.add_css_class("tag-shape-suffix");
                    sl.set_valign(gtk::Align::Center);
                    lbl_box.append(&sl);
                }
                sh.set_single_child(Some(&lbl_box));
                sh
            }
            FocusTagViewMode::TagCloud => {
                let base_h = (cloud_sz * 1.9).clamp(20.0, 34.0);
                let sh = TagShape::new(TagShapeKind::Tag, base_h);
                sh.set_style(pal.focus_card());
                let ty_px = (cloud_sz * 0.78).max(9.5);
                let ty_pt = (ty_px * 1024.0).round() as i32;
                let lbl_pt = (cloud_sz * 1024.0).round() as i32;
                let weight = if cloud_t >= 0.70 { "bold" } else { "normal" };
                let ty_lbl = gtk::Label::new(None);
                ty_lbl.add_css_class("tag-shape-type");
                if let Some((ty_m, _)) = &masks {
                    let inner = format_highlighted_markup(
                        &item.tag_type,
                        ty_m,
                        COLOR_TYPE_MATCH,
                        COLOR_TYPE_UNMATCH,
                    );
                    ty_lbl.set_markup(&format!(
                        "<span size='{ty_pt}'>{inner}</span>"
                    ));
                } else {
                    let ty_esc = escape_markup_glib(&item.tag_type);
                    ty_lbl.set_markup(&format!(
                        "<span size='{ty_pt}' \
                         foreground='{COLOR_TYPE_NORMAL}'>{ty_esc}</span>"
                    ));
                }
                sh.set_type_child(Some(&ty_lbl));

                let lbl_box = gtk::Box::new(gtk::Orientation::Horizontal, 0);
                lbl_box.set_valign(gtk::Align::Center);
                if item.tag_type == "file_id" {
                    lbl_box.append(&label_identicon_widget(&item.label));
                } else {
                    let lbl = gtk::Label::new(None);
                    lbl.add_css_class("tag-shape-label");
                    if let Some((_, lbl_m)) = &masks {
                        let lbl_in = format_highlighted_markup(
                            &item.display_label,
                            lbl_m,
                            COLOR_TAG_MATCH,
                            COLOR_TAG_UNMATCH,
                        );
                        lbl.set_markup(&format!(
                            "<span size='{lbl_pt}' \
                             weight='{weight}'>{lbl_in}</span>"
                        ));
                    } else {
                        let lbl_esc = escape_markup_glib(&item.display_label);
                        lbl.set_markup(&format!(
                            "<span size='{lbl_pt}' \
                             foreground='{COLOR_TAG_NORMAL}' \
                             weight='{weight}'>{lbl_esc}</span>"
                        ));
                    }
                    disable_label_hyphens(&lbl);
                    lbl.set_wrap(true);
                    lbl.set_wrap_mode(pango::WrapMode::WordChar);
                    lbl.set_xalign(0.0);
                    lbl_box.append(&lbl);
                }
                if let Some(suf) = &item.suffix {
                    let sl = gtk::Label::new(Some(suf));
                    sl.add_css_class("fc-row-suffix");
                    sl.add_css_class("tag-shape-suffix");
                    lbl_box.append(&sl);
                }
                sh.set_label_child(Some(&lbl_box));
                sh
            }
        };
        set_class(&shape, "tag-shape-underline", selected || flashed);
        set_class(&shape, "tag-shape-bold", exact);

        if view_mode == FocusTagViewMode::LabelList {
            let ov = gtk::Overlay::new();
            ov.set_hexpand(true);
            ov.set_child(Some(&shape));
            let hint = gtk::Label::new(Some(&item.tag_type));
            hint.add_css_class("fc-row-type-hint");
            hint.set_halign(gtk::Align::End);
            hint.set_valign(gtk::Align::Center);
            hint.set_can_target(false);
            ov.add_overlay(&hint);
            ov.set_measure_overlay(&hint, false);
            row.append(&ov);
        } else {
            row.append(&shape);
        }
        if let Some(refs) = self.refs.borrow().as_ref() {
            refs.tag_widgets.borrow_mut().push(TagWidgetEntry {
                key,
                item: item.clone(),
                in_stowed,
                group_idx,
                view_mode,
                in_multi: false,
                widget: row.downgrade(),
                shape: shape.downgrade(),
            });
        }
        self.attach_tag_click(&row, item, label_only);
        attach_tag_drag_source(&row, item, label_only, self);
        self.attach_tag_context_menu(&row, item, in_stowed, label_only);
        row
    }

    fn attach_tag_click(
        self: &Rc<Self>,
        row: &gtk::Box,
        item: &FocusTagItem,
        label_only: bool,
    ) {
        let click = gtk::GestureClick::new();
        click.set_button(gdk::BUTTON_PRIMARY);
        let (i_p, item_p, row_w) =
            (Rc::clone(self), item.clone(), row.downgrade());
        click.connect_pressed(move |gesture, n_press, _, _| {
            let key = item_p.key();
            if i_p.editing_key.borrow().as_deref() == Some(key.as_str()) {
                return;
            }
            if n_press == 2
                && item_p.editable
                && !i_p.state.borrow().readonly
                && i_p.state.borrow().can_mutate
            {
                gesture.set_state(gtk::EventSequenceState::Claimed);
                if crate::operations::path_card::is_relocate_tag(
                    &item_p.tag.tag_type(),
                ) {
                    i_p.shell.tx.emit(Msg::StartEditTag {
                        tag: item_p.tag.clone(),
                        origin: Origin::Inspector,
                        label_only,
                    });
                } else if let Some(w) = row_w.upgrade() {
                    i_p.start_inline_edit(&w, &item_p, label_only);
                }
                return;
            }
            if n_press == 1 {
                {
                    let mut st = i_p.state.borrow_mut();
                    st.selected_key = Some(key);
                    st.flashed_key = None;
                }
                i_p.sync_selection_and_flash_in_place();
                if let Some(p) =
                    i_p.panel_ref.borrow().as_ref().and_then(|w| w.upgrade())
                {
                    p.grab_focus();
                }
            }
        });
        row.add_controller(click);
    }

    fn attach_tag_context_menu(
        self: &Rc<Self>,
        row: &gtk::Box,
        item: &FocusTagItem,
        in_stowed: bool,
        label_only: bool,
    ) {
        let click = gtk::GestureClick::new();
        click.set_button(gdk::BUTTON_SECONDARY);
        let (i_m, item_m, row_w) =
            (Rc::clone(self), item.clone(), row.downgrade());
        click.connect_pressed(move |gesture, _, x, y| {
            gesture.set_state(gtk::EventSequenceState::Claimed);
            let Some(anchor) = row_w.upgrade() else {
                return;
            };
            let menu = i_m.build_context_menu(&item_m, in_stowed, label_only);
            i_m.shell.panel.open(&anchor, x, y, &menu);
        });
        row.add_controller(click);
    }

    fn build_context_menu(
        self: &Rc<Self>,
        item: &FocusTagItem,
        in_stowed: bool,
        label_only: bool,
    ) -> gtk::Box {
        let (tx, panel) = (&self.shell.tx, &self.shell.panel);
        let menu = gtk::Box::new(gtk::Orientation::Vertical, 4);
        let readonly = self.state.borrow().readonly;
        let can_mut = self.state.borrow().can_mutate;
        let tag = item.tag.clone();

        if !readonly && can_mut && item.editable {
            let lbl = if label_only {
                "Labelを編集"
            } else {
                "タグを編集"
            };
            let btn = panel.button(
                lbl,
                tx,
                Msg::StartEditTag {
                    tag: tag.clone(),
                    origin: Origin::Inspector,
                    label_only,
                },
            );
            menu.append(&btn);
        }
        let move_lbl = if in_stowed {
            "メインへ戻す"
        } else {
            "収納へ移す"
        };
        let move_msg = if in_stowed {
            Msg::RestoreFocusType {
                tag_type: tag.tag_type(),
                ordered_types: Vec::new(),
                insert_before: None,
            }
        } else {
            Msg::StowFocusType(tag.tag_type())
        };
        menu.append(&panel.button(move_lbl, tx, move_msg));
        menu.append(&panel.button(
            "クエリ入れ替え (↑)",
            tx,
            Msg::ApplyChipQuery {
                mode: QueryApplyMode::Replace,
                target: ChipTarget::Tags(vec![tag.clone()]),
            },
        ));
        menu.append(&panel.button(
            "クエリへ & 追加",
            tx,
            Msg::ApplyChipQuery {
                mode: QueryApplyMode::And,
                target: ChipTarget::Tags(vec![tag.clone()]),
            },
        ));
        menu.append(&panel.button(
            "下ペインへ仮置き",
            tx,
            Msg::Dropped(
                Payload::Tag(tag.clone(), Origin::Inspector),
                Zone::Stage,
            ),
        ));
        menu.append(&panel.button(
            "詳細を表示",
            tx,
            Msg::FocusTag(tag.clone()),
        ));
        if !is_meta_wildcard_tag(&tag) {
            menu.append(&panel.button(
                "アイテムとして表示",
                tx,
                Msg::SetQuery(tag_definition_query(&tag)),
            ));
        }
        menu.append(&panel.button(
            "コピー",
            tx,
            Msg::CopyText(tag.to_string()),
        ));
        if !readonly && can_mut && item.removable {
            menu.append(&panel.button(
                "タグを外す",
                tx,
                Msg::Dropped(Payload::Tag(tag, Origin::Inspector), Zone::Trash),
            ));
        }
        menu
    }

    fn sync_selection_and_flash_in_place(&self) {
        let (sel, flash) = {
            let st = self.state.borrow();
            (st.selected_key.clone(), st.flashed_key.clone())
        };
        let refs_b = self.refs.borrow();
        let Some(refs) = refs_b.as_ref() else {
            return;
        };
        for entry in refs.tag_widgets.borrow().iter() {
            let Some(w) = entry.widget.upgrade() else {
                continue;
            };
            let is_sel = sel.as_deref() == Some(entry.key.as_str());
            let is_fl = flash.as_deref() == Some(entry.key.as_str());
            match entry.view_mode {
                FocusTagViewMode::TagCloud => {
                    set_class(&w, "fc-cloud-item-selected", is_sel);
                    set_class(&w, "fc-cloud-item-flash", is_fl);
                }
                FocusTagViewMode::LabelList | FocusTagViewMode::TagList => {
                    set_class(&w, "fc-list-row-selected", is_sel);
                    set_class(&w, "fc-row-flash", is_fl);
                }
            }
            if !entry.in_multi {
                if let Some(sh) = entry.shape.upgrade() {
                    set_class(&sh, "tag-shape-underline", is_sel || is_fl);
                }
            }
        }
    }

    fn scroll_to_tag_key(self: &Rc<Self>, target_key: String) {
        let weak = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            let Some(inner) = weak.upgrade() else {
                return;
            };
            let refs_b = inner.refs.borrow();
            let Some(refs) = refs_b.as_ref() else {
                return;
            };
            let target = refs.tag_widgets.borrow().iter().find_map(|e| {
                (e.key == target_key).then(|| e.widget.upgrade()).flatten()
            });
            let Some(row) = target else {
                return;
            };
            let scroll = [
                refs.main_scroll.borrow().as_ref().and_then(|w| w.upgrade()),
                refs.stowed_scroll
                    .borrow()
                    .as_ref()
                    .and_then(|w| w.upgrade()),
            ]
            .into_iter()
            .flatten()
            .find(|s| row.is_ancestor(s));
            let Some(scroll) = scroll else {
                return;
            };
            let Some(content) = scroll.child() else {
                return;
            };
            let Some(b) = row.compute_bounds(&content) else {
                return;
            };
            let adj = scroll.vadjustment();
            let page = adj.page_size();
            if page <= 0.0 {
                return;
            }
            let top = f64::from(b.y()) - 6.0;
            let bot = f64::from(b.y() + b.height()) + 6.0;
            let cur = adj.value();
            if top < cur {
                adj.set_value(top.max(0.0));
            } else if bot > cur + page {
                let max_val = (adj.upper() - page).max(0.0);
                adj.set_value((bot - page).min(max_val));
            }
        });
    }

    fn start_inline_edit(
        self: &Rc<Self>,
        row: &gtk::Box,
        item: &FocusTagItem,
        label_only: bool,
    ) {
        self.editing_key.replace(Some(item.key()));
        if row.has_css_class("fc-list-row") {
            row.add_css_class("fc-list-row-editing");
        }
        clear(row);
        let col = gtk::Box::new(gtk::Orientation::Vertical, 2);
        col.set_hexpand(true);
        let entry = gtk::Entry::new();
        entry.set_widget_name("fc-inline-edit-entry");
        entry.add_css_class("fc-filter-entry");
        entry.set_hexpand(true);
        entry.set_text(&if label_only {
            item.label.clone()
        } else {
            item.key()
        });
        col.append(&entry);
        let err = gtk::Label::new(None);
        err.set_widget_name("fc-inline-edit-error");
        err.add_css_class("fc-inline-error");
        err.set_xalign(0.0);
        err.set_wrap(true);
        err.set_visible(false);
        col.append(&err);
        row.append(&col);
        entry.grab_focus();

        let (i_act, old_item, err_act) =
            (Rc::clone(self), item.clone(), err.downgrade());
        entry.connect_activate(move |e| {
            let raw = e.text().to_string();
            let parsed = if label_only {
                build_replace_new_tag(&old_item.tag_type, &raw)
            } else {
                match raw.split_once(':') {
                    Some((ty, lbl)) => build_replace_new_tag(ty, lbl),
                    None => Err("Type:Label 形式で入力してください"),
                }
            };
            match parsed {
                Ok(new_tag) => {
                    i_act.editing_key.replace(None);
                    i_act.shell.tx.emit(Msg::CommitEditTag {
                        old: old_item.tag.clone(),
                        new: new_tag,
                        origin: Origin::Inspector,
                    });
                }
                Err(msg) => {
                    e.add_css_class("fc-entry-error");
                    if let Some(l) = err_act.upgrade() {
                        l.set_text(msg);
                        l.set_visible(true);
                    }
                }
            }
        });
        let i_esc = Rc::clone(self);
        let key_ctrl = gtk::EventControllerKey::new();
        key_ctrl.connect_key_pressed(move |_, keyval, _, _| {
            if keyval == gdk::Key::Escape {
                i_esc.editing_key.replace(None);
                i_esc.refresh_slots();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        entry.add_controller(key_ctrl);
    }
}

fn toggle_stowed(inner: &Rc<FocusTagAreaInner>) {
    {
        let mut st = inner.state.borrow_mut();
        let (_, stowed) = st.partitioned(&inner.catalog);
        let cur = st.effective_stowed_expanded(stowed.len());
        let next = !cur;
        if !st.filter.trim().is_empty() {
            st.stowed_manual_override = Some(next);
        } else {
            st.stowed_expanded = next;
        }
    }
    inner.refresh_slots();
}

fn append_empty(container: &gtk::Box, text: &str, hint: Option<&str>) {
    let empty = gtk::Label::new(Some(text));
    empty.add_css_class("fc-main-empty");
    empty.set_halign(gtk::Align::Start);
    container.append(&empty);
    if let Some(h) = hint {
        let hl = gtk::Label::new(Some(h));
        hl.add_css_class("fc-empty-hint");
        hl.set_halign(gtk::Align::Start);
        hl.set_xalign(0.0);
        hl.set_wrap(true);
        container.append(&hl);
    }
}

fn append_label_widget(
    content: &gtk::Box,
    item: &FocusTagItem,
    masks: Option<&(Vec<bool>, Vec<bool>)>,
) {
    if item.tag_type == "file_id" {
        content.append(&label_identicon_widget(&item.label));
        return;
    }
    let lbl = gtk::Label::new(None);
    lbl.set_widget_name("fc-row-label-col");
    lbl.add_css_class("fc-row-label-col");
    if let Some((_, lbl_m)) = masks {
        lbl.set_markup(&format_highlighted_markup(
            &item.display_label,
            lbl_m,
            COLOR_TAG_MATCH,
            COLOR_TAG_UNMATCH,
        ));
    } else {
        lbl.set_text(&item.display_label);
    }
    lbl.set_hexpand(true);
    disable_label_hyphens(&lbl);
    lbl.set_wrap(true);
    lbl.set_wrap_mode(pango::WrapMode::WordChar);
    lbl.set_xalign(0.0);
    content.append(&lbl);
}

fn rank_range(
    tags: &[FocusTagItem],
    catalog: &Rc<dyn TagCatalog>,
) -> (i64, i64) {
    let mut mn = i64::MAX;
    let mut mx = i64::MIN;
    for t in tags {
        let r = catalog.type_rank(&t.tag.tag_type());
        mn = mn.min(r);
        mx = mx.max(r);
    }
    if mn > mx {
        (0, 0)
    } else {
        (mn, mx)
    }
}
