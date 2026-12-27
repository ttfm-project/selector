use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::prelude::*;
use ttfm::Item;

use super::super::super::overlay::WeakPanel;
use super::super::super::{set_class, Tx};
use super::super::{Items, OpenOverridesSync};
use super::actions::{action_button_parts, action_button_with_icon};
use crate::app::Msg;
use crate::model::open_apps::{
    discover_open_apps, open_app_key_for, resolve_gicon_image,
    resolve_open_app, split_button_icon, split_button_label, OpenAppPref,
    ResolvedOpenApp,
};
use crate::model::preview::{item_editability, Editability};

#[derive(Clone)]
struct OpenAppsMenuCtx {
    item: Item,
    can_inline_edit: bool,
    tx: Tx,
    panel: WeakPanel,
    overrides: Rc<RefCell<BTreeMap<String, OpenAppPref>>>,
    split_sync: Rc<RefCell<Option<OpenOverridesSync>>>,
    menu_sync: Rc<RefCell<Option<OpenOverridesSync>>>,
}

struct OpenAppMenuRow {
    resolved: ResolvedOpenApp,
    row: gtk::glib::WeakRef<gtk::Box>,
    radio: Option<gtk::glib::WeakRef<gtk::Button>>,
}

fn apply_open_apps_menu_state(
    rows: &[OpenAppMenuRow],
    effective: &ResolvedOpenApp,
) {
    for row in rows {
        let is_default = *effective == row.resolved;
        if let Some(row_box) = row.row.upgrade() {
            set_class(&row_box, "focus-open-app-row-default", is_default);
        }
        if let Some(radio) = row.radio.as_ref().and_then(|r| r.upgrade()) {
            let radio_icon = if is_default {
                "radio-checked-symbolic"
            } else {
                "radio-symbolic"
            };
            radio.set_icon_name(radio_icon);
            set_class(&radio, "focus-radio-active", is_default);
            set_class(&radio, "focus-edit-icon-idle", !is_default);
            let tip = if is_default {
                "現在の既定"
            } else {
                "この種別の既定として設定"
            };
            radio.set_tooltip_text(Some(tip));
        }
    }
}

fn build_open_apps_menu(
    ctx: &OpenAppsMenuCtx,
    overrides: &BTreeMap<String, OpenAppPref>,
) -> (gtk::Box, Vec<OpenAppMenuRow>) {
    let list = gtk::Box::new(gtk::Orientation::Vertical, 2);
    list.set_widget_name("focus-open-apps-menu");
    list.set_margin_top(4);
    list.set_margin_bottom(4);
    list.set_margin_start(4);
    list.set_margin_end(4);
    let key = open_app_key_for(&ctx.item);
    let effective = resolve_open_app(overrides, &ctx.item, ctx.can_inline_edit);
    let candidates = discover_open_apps(&ctx.item, ctx.can_inline_edit);
    if candidates.is_empty() {
        let empty = gtk::Label::new(Some("利用可能なアプリが見つかりません"));
        empty.add_css_class("dim-label");
        list.append(&empty);
        return (list, Vec::new());
    }
    let radio_group = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
    if key.is_some() {
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        header.add_css_class("focus-open-apps-header");
        let open_hdr = gtk::Label::new(Some("開く"));
        open_hdr.set_halign(gtk::Align::Start);
        open_hdr.set_xalign(0.0);
        open_hdr.set_hexpand(true);
        open_hdr.set_margin_start(8);
        let sep = gtk::Separator::new(gtk::Orientation::Vertical);
        sep.add_css_class("focus-open-apps-sep");
        let def_hdr = gtk::Label::new(Some("既定"));
        def_hdr.set_halign(gtk::Align::Center);
        radio_group.add_widget(&def_hdr);
        header.append(&open_hdr);
        header.append(&sep);
        header.append(&def_hdr);
        list.append(&header);

        let hsep = gtk::Separator::new(gtk::Orientation::Horizontal);
        hsep.add_css_class("focus-open-apps-sep");
        hsep.set_margin_top(2);
        hsep.set_margin_bottom(2);
        list.append(&hsep);
    }
    let mut rows = Vec::with_capacity(candidates.len());
    for cand in candidates {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        row.add_css_class("focus-open-app-row");

        let open = gtk::Button::new();
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let icon =
            resolve_gicon_image(cand.gicon.as_ref(), cand.fallback_icon, 16);
        let lbl = gtk::Label::new(Some(&cand.label));
        lbl.set_halign(gtk::Align::Start);
        lbl.set_xalign(0.0);
        lbl.set_hexpand(true);
        content.append(&icon);
        content.append(&lbl);
        open.set_child(Some(&content));
        if cand.resolved == ResolvedOpenApp::BuiltinEditor {
            open.set_widget_name("open-app-launch-selector");
        }
        open.add_css_class("flat");
        open.add_css_class("focus-open-app-btn");
        open.set_hexpand(true);
        if let Some(detail) = &cand.detail {
            open.set_tooltip_text(Some(detail));
        }
        let target_resolved = cand.resolved.clone();
        let (tx_open, panel_open) = (ctx.tx.clone(), ctx.panel.clone());
        open.connect_clicked(move |_| {
            if let Some(panel_open) = panel_open.upgrade() {
                panel_open.close();
            }
            tx_open.emit(Msg::OpenFocusedWith(target_resolved.clone()));
        });
        row.append(&open);

        let radio = key.as_ref().map(|key_name| {
            let vsep = gtk::Separator::new(gtk::Orientation::Vertical);
            vsep.add_css_class("focus-open-apps-sep");
            row.append(&vsep);

            let radio = gtk::Button::from_icon_name("radio-symbolic");
            if cand.resolved == ResolvedOpenApp::BuiltinEditor {
                radio.set_widget_name("open-app-radio-selector");
            }
            radio.add_css_class("flat");
            radio.add_css_class("focus-open-radio-btn");
            radio.set_halign(gtk::Align::Center);
            radio.set_valign(gtk::Align::Center);
            radio_group.add_widget(&radio);
            let (tx_pin, overrides_ref) =
                (ctx.tx.clone(), ctx.overrides.clone());
            let (split_slot, menu_slot) =
                (ctx.split_sync.clone(), ctx.menu_sync.clone());
            let (k, next_pref) = (key_name.clone(), cand.pref.clone());
            radio.connect_clicked(move |_| {
                let mut next_map = overrides_ref.borrow().clone();
                match &next_pref {
                    Some(pref) => {
                        next_map.insert(k.clone(), pref.clone());
                    }
                    None => {
                        next_map.remove(&k);
                    }
                }
                *overrides_ref.borrow_mut() = next_map.clone();
                if let Some(sync) = split_slot.borrow().clone() {
                    sync(&next_map);
                }
                if let Some(sync) = menu_slot.borrow().clone() {
                    sync(&next_map);
                }
                tx_pin.emit(Msg::SetOpenAppOverride {
                    key: k.clone(),
                    pref: next_pref.clone(),
                });
            });
            row.append(&radio);
            radio
        });
        list.append(&row);
        rows.push(OpenAppMenuRow {
            resolved: cand.resolved,
            row: row.downgrade(),
            radio: radio.as_ref().map(|r| r.downgrade()),
        });
    }
    apply_open_apps_menu_state(&rows, &effective);
    (list, rows)
}

impl Items {
    pub(super) fn build_open_split_button(
        &self,
        focused: &[Item],
    ) -> gtk::Widget {
        let tx = &self.shared.ctx.tx;
        let [only] = focused else {
            let b = action_button_with_icon(
                "document-open-symbolic",
                "開く",
                tx,
                Msg::OpenFocused,
            );
            b.set_widget_name("focus-open-btn");
            b.set_tooltip_text(Some("開く (Enter)"));
            return b.upcast();
        };
        let can_inline_edit = item_editability(only) == Editability::Editable;
        let overrides = self.open_app_overrides.borrow().clone();
        let resolved = resolve_open_app(&overrides, only, can_inline_edit);
        let split = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        split.add_css_class("linked");
        split.add_css_class("focus-open-split");

        let label = split_button_label(&resolved);
        let (main, main_icon, main_label) = action_button_parts(
            split_button_icon(&resolved),
            label,
            tx,
            Msg::OpenFocused,
        );
        main.set_widget_name("focus-open-btn");
        main.set_tooltip_text(Some(&format!("{label} (Enter)")));
        let item_sync = only.clone();
        let main_sync = main.clone();
        *self.open_split_sync.borrow_mut() = Some(Rc::new(move |next_map| {
            let next = resolve_open_app(next_map, &item_sync, can_inline_edit);
            let next_label = split_button_label(&next);
            main_icon.set_icon_name(Some(split_button_icon(&next)));
            main_label.set_label(next_label);
            main_sync.set_tooltip_text(Some(&format!("{next_label} (Enter)")));
        }));
        split.append(&main);

        let menu_btn = gtk::Button::with_label("▾");
        menu_btn.set_widget_name("focus-open-menu-btn");
        menu_btn.add_css_class("focus-open-menu-btn");
        menu_btn.set_tooltip_text(Some("別のアプリで開く / 既定を設定"));
        let menu_ctx = OpenAppsMenuCtx {
            item: only.clone(),
            can_inline_edit,
            tx: tx.clone(),
            panel: self.shared.ctx.panel.downgrade(),
            overrides: self.open_app_overrides.clone(),
            split_sync: self.open_split_sync.clone(),
            menu_sync: self.open_menu_sync.clone(),
        };
        menu_btn.connect_clicked(move |btn| {
            let (list, rows) =
                build_open_apps_menu(&menu_ctx, &menu_ctx.overrides.borrow());
            let list_sync = list.downgrade();
            let item_sync = menu_ctx.item.clone();
            let can_edit = menu_ctx.can_inline_edit;
            *menu_ctx.menu_sync.borrow_mut() = Some(Rc::new(move |next_map| {
                if list_sync.upgrade().is_none_or(|l| l.root().is_none()) {
                    return;
                }
                let effective =
                    resolve_open_app(next_map, &item_sync, can_edit);
                apply_open_apps_menu_state(&rows, &effective);
            }));
            if let Some(panel) = menu_ctx.panel.upgrade() {
                panel.open(btn, 0.0, f64::from(btn.height()), &list);
            }
        });
        split.append(&menu_btn);
        split.upcast()
    }
}
