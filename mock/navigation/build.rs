use std::cell::{Cell, RefCell};
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::prelude::*;

use super::areas::history_with_scale;
use super::chrome::{AreaHeader, BoundarySpec, PinSetRenameRow, Separator};
use super::favorites::{DEFAULT_PIN_SET_ICON, DEFAULT_PIN_SET_NAME};
use super::home::HomeSection;
use super::layout::PaneSplit;
use super::view_model::{
    COLLAPSED_WIDTH, DROP_STRIP, FAV_HEADER_ICON, HISTORY_HEADER_ICON,
};
use super::{area, HomeRow, Inner, LeftPane, ROW_HEIGHT};
use crate::domain::QueryCompleter;
use crate::kit::history_scale::history_scale_widget;
use crate::kit::{scrolled, UiShell};

impl LeftPane {
    pub fn new(shell: &UiShell, completer: Rc<dyn QueryCompleter>) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.add_css_class("left-pane");
        root.set_hexpand(false);
        root.set_size_request(COLLAPSED_WIDTH, -1);
        let toggle = gtk::Button::from_icon_name("go-next-symbolic");
        toggle.set_widget_name("left-pane-toggle");
        toggle.set_focus_on_click(false);
        toggle.add_css_class("flat");
        toggle.add_css_class("left-pane-toggle");
        toggle.set_size_request(-1, ROW_HEIGHT);
        toggle.set_tooltip_text(Some("左ペインを広げる"));
        let default_home = HomeRow {
            query: String::new(),
            current: String::new(),
            active: false,
            empty: true,
        };
        let home = HomeSection::build(default_home);
        let pinned_header = AreaHeader::new(
            "left-pane-header-pinned",
            DEFAULT_PIN_SET_ICON,
            DEFAULT_PIN_SET_NAME,
            true,
        );
        let pin_set_rename = PinSetRenameRow::new();
        let fav_header = AreaHeader::new(
            "left-pane-header-favorites",
            FAV_HEADER_ICON,
            "お気に入り",
            false,
        );
        let history_header = AreaHeader::new(
            "left-pane-header-history",
            HISTORY_HEADER_ICON,
            "履歴",
            false,
        );
        let top = Separator::new(BoundarySpec {
            name: "left-pane-sep-top",
            draggable: false,
            has_upper: false,
            has_lower: true,
            header: Some(&pinned_header),
            rename_row: Some(&pin_set_rename.root),
        });
        let middle = Separator::new(BoundarySpec {
            name: "left-pane-sep-middle",
            draggable: true,
            has_upper: true,
            has_lower: true,
            header: Some(&fav_header),
            rename_row: None,
        });
        let bottom = Separator::new(BoundarySpec {
            name: "left-pane-sep-bottom",
            draggable: true,
            has_upper: true,
            has_lower: true,
            header: Some(&history_header),
            rename_row: None,
        });
        let foot = Separator::new(BoundarySpec {
            name: "left-pane-sep-foot",
            draggable: false,
            has_upper: true,
            has_lower: false,
            header: None,
            rename_row: None,
        });
        let pinned = area("left-pane-pinned", DROP_STRIP);
        let favorites = area("left-pane-favorites", ROW_HEIGHT);
        let history = area("left-pane-history", ROW_HEIGHT);
        let history_ticks = Rc::new(RefCell::new(Vec::new()));
        let history_scale =
            history_scale_widget(&history, history_ticks.clone(), ROW_HEIGHT);
        let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
        content.append(&top.root);
        content.append(&pinned);
        content.append(&middle.root);
        content.append(&favorites);
        content.append(&bottom.root);
        content.append(&history_with_scale(&history, &history_scale));
        content.append(&foot.root);
        let scroller = scrolled(&content, false);
        scroller.set_widget_name("left-pane-scroller");
        scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::External);
        root.append(&toggle);
        root.append(&home.box_);
        root.append(&scroller);
        let inner = Inner {
            shell: shell.clone(),
            completer,
            root: root.clone(),
            toggle: toggle.clone(),
            home,
            scroller,
            pinned_header,
            pin_set_rename,
            fav_header,
            history_header,
            pinned,
            favorites,
            history,
            history_scale,
            history_ticks,
            top,
            middle,
            bottom,
            foot,
            focused: Cell::new(None),
            split: Cell::new(PaneSplit::default()),
            show_headers: Cell::new(true),
            drag: Cell::new(None),
            requested_history: Cell::new(None),
            expanded: Cell::new(false),
            pinned_offset: Cell::new(0),
            fav_offset: Cell::new(0),
            reveal: Cell::new(None),
            flash: Cell::new(None),
            renaming: Cell::new(None),
            rename_entry: RefCell::default(),
            pin_set_renaming: Cell::new(None),
            shown_pin_set: Cell::new(0),
            height: Cell::new(0),
            edge_scrolled: Cell::new(None),
            edge_target: Cell::new(None),
            edge_timer: Cell::new(false),
            snapshot: RefCell::default(),
            shown_home: RefCell::default(),
            shown_pinned: RefCell::default(),
            shown_favorites: RefCell::default(),
            shown_history: RefCell::default(),
        };
        let inner = Rc::new(inner);
        inner.connect(&toggle);
        Self { root, inner }
    }
}
