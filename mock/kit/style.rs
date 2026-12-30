pub const MOCK_CSS: &str = concat!(
    include_str!("style/tokens.css"),
    "\n",
    include_str!("style/base.css"),
    "\n",
    include_str!("style/chips.css"),
    "\n",
    include_str!("style/query_bar.css"),
    "\n",
    include_str!("style/left_pane.css"),
    "\n",
    include_str!("style/items.css"),
    "\n",
    include_str!("style/side_pane.css"),
    "\n",
    include_str!("style/stage.css"),
    "\n",
    include_str!("style/trash.css"),
    "\n",
    include_str!("style/overlays.css"),
    "\n",
    include_str!("style/path_card.css"),
    "\n",
    include_str!("style/focus.css"),
);

use relm4::gtk;

pub fn load_css() {
    let provider = gtk::CssProvider::new();
    provider.load_from_string(MOCK_CSS);
    if let Some(display) = gtk::gdk::Display::default() {
        gtk::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
}

#[cfg(test)]
mod tests;
