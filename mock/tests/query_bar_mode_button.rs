use relm4::gtk;
use relm4::gtk::prelude::*;

use crate::app::Msg;
use crate::model::db::Db;
use crate::model::query::{QueryBar, STAR_QUERY};
use crate::ui::bar::Bar;
use crate::ui::overlay::Panel;
use crate::ui::Ctx;

#[test]
fn mode_button_uses_symbolic_icons_outside_left_of_query_bar() {
    crate::on_gtk_thread(run_query_bar_mode_button);
}

fn run_query_bar_mode_button() {
    let db = Db::shared_samples();
    let (tx, _rx) = relm4::channel::<Msg>();
    let overlay = gtk::Overlay::new();
    let ctx = Ctx {
        tx,
        db,
        panel: Panel::new(&overlay),
    };
    let bar = Bar::new(&ctx);
    let title = bar
        .header
        .title_widget()
        .and_downcast::<gtk::Box>()
        .unwrap();
    let mode = title.first_child().and_downcast::<gtk::Button>().unwrap();
    assert_eq!(mode.parent().as_ref(), Some(title.upcast_ref()));
    let frame = mode.next_sibling().unwrap();
    assert!(frame.has_css_class("ttql-input-box"));
    assert!(mode.label().is_none());
    assert_eq!(mode.icon_name().as_deref(), Some("input-keyboard-symbolic"));

    let mut query = QueryBar::new(STAR_QUERY);
    bar.show(&query, false);
    assert_eq!(mode.icon_name().as_deref(), Some("input-keyboard-symbolic"));

    query.raw_mode = true;
    bar.show(&query, false);
    assert!(mode.label().is_none());
    assert_eq!(mode.icon_name().as_deref(), Some("view-app-grid-symbolic"));

    let theme = gtk::IconTheme::for_display(&mode.display());
    assert!(theme.has_icon("input-keyboard-symbolic"));
    assert!(theme.has_icon("view-app-grid-symbolic"));
}
