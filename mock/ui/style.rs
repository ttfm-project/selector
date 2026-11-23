pub const MOCK_CSS: &str = "
.ttql-input-box {
    background-color: @view_bg_color;
    border: 1px solid alpha(currentColor, 0.28);
    border-radius: 8px;
    padding: 2px 6px;
    min-height: 38px;
}
.ttql-input-box:focus-within {
    border-color: #3584e4;
}
.block-type {
    opacity: 0.7;
}
.ttql-bar-error {
    border: 2px solid #e01b24;
    background-color: rgba(224, 27, 36, 0.08);
    border-radius: 8px;
}
.tag-chip {
    padding: 2px 8px;
    border-radius: 999px;
    background-color: rgba(53, 132, 228, 0.16);
    border: 1px solid rgba(53, 132, 228, 0.35);
    font-size: 13px;
}
.tag-chip:hover {
    background-color: rgba(53, 132, 228, 0.26);
}
.tag-chip-forbidden {
    padding: 2px 8px;
    border-radius: 999px;
    opacity: 0.55;
    background-color: rgba(120, 120, 120, 0.20);
    border: 1px solid rgba(120, 120, 120, 0.35);
    font-size: 13px;
}
.tag-chip-error {
    border: 2px solid #e01b24;
    background-color: rgba(224, 27, 36, 0.20);
}
.op-chip {
    padding: 2px 8px;
    border-radius: 6px;
    font-weight: bold;
    background-color: rgba(245, 194, 17, 0.22);
    border: 1px solid rgba(245, 194, 17, 0.45);
    font-size: 13px;
}
.query-block {
    padding: 0 4px;
}
.query-block > button {
    min-height: 0;
    min-width: 0;
    padding: 2px 0;
    border-width: 0;
}
.query-block > button.adder-slot {
    min-width: 26px;
    padding: 2px 3px;
    border: 1px solid alpha(white, 0.5);
    border-radius: 4px;
}
.query-blank {
    padding: 0 4px;
    font-size: 13px;
    opacity: 0.45;
}
.adder-join {
    min-height: 0;
    min-width: 22px;
    padding: 2px 4px;
    border: 1px solid alpha(white, 0.5);
    border-radius: 4px;
}
.adder-block {
    padding: 2px 8px;
    border-radius: 999px;
    background-color: rgba(120, 120, 120, 0.20);
    border: 1px solid rgba(160, 160, 160, 0.6);
    font-size: 13px;
}
.finder-box {
    background-color: @view_bg_color;
    border: 1px solid alpha(currentColor, 0.28);
    border-radius: 8px;
    padding: 2px 6px;
    min-height: 38px;
}
.finder-colon {
    font-size: 20px;
    font-weight: bold;
    margin: 0 8px;
}
.finder-lens {
    opacity: 0.6;
    margin: 0 2px;
}
.finder-entry {
    min-height: 30px;
}
.adder-faint {
    opacity: 0.55;
}
.adder-faint:hover {
    opacity: 0.9;
}
.floating-panel {
    padding: 8px;
    background-color: #2b2b2b;
    border: 1px solid alpha(white, 0.15);
    border-radius: 10px;
    box-shadow: 0 6px 18px rgba(0, 0, 0, 0.5);
}
.item-card {
    padding: 10px;
    border-radius: 10px;
    border: 1px solid alpha(currentColor, 0.15);
    background-color: alpha(currentColor, 0.03);
    min-width: 140px;
}
.item-card:hover {
    border-color: alpha(currentColor, 0.3);
    background-color: alpha(currentColor, 0.06);
}
gridview {
    padding: 12px;
}
gridview > child {
    padding: 10px;
    background: none;
}
gridview > child:selected .item-card {
    border: 2px solid #3584e4;
    background-color: rgba(53, 132, 228, 0.16);
}
columnview > listview > row > cell {
    padding: 0;
}
.item-row {
    padding: 6px 10px;
}
.paren-chip,
.paren-chip > button {
    padding: 2px 8px;
    border-radius: 6px;
    font-weight: bold;
    background-color: rgba(145, 65, 172, 0.22);
    border: 1px solid rgba(145, 65, 172, 0.5);
    font-size: 13px;
}
.block-selected {
    outline: 2px solid #3584e4;
    outline-offset: 1px;
}
.drag-badge {
    padding: 4px 10px;
    border-radius: 8px;
    background-color: #3584e4;
    color: white;
}
.dimmed-bg {
    opacity: 0.30;
}
.modal-backdrop {
    background-color: rgba(0, 0, 0, 0.55);
}
.focus-dimmer {
    background-color: rgba(0, 0, 0, 0.45);
}
.modal-card,
box.modal-card {
    background-image: none;
    background-color: #2b2b2b;
    color: #f6f5f4;
    border-radius: 12px;
    border: 1px solid rgba(255, 255, 255, 0.22);
    box-shadow: 0 16px 48px rgba(0, 0, 0, 0.7);
    padding: 24px;
}
.focus-card,
box.focus-card {
    background-image: none;
    background-color: #2b2b2b;
    color: #f6f5f4;
    border-radius: 14px;
    border: 2px solid #3584e4;
    box-shadow: 0 16px 48px rgba(0, 0, 0, 0.7);
    padding: 24px;
}
.floating-action-pill {
    background-color: @window_bg_color;
    border: 1px solid rgba(53, 132, 228, 0.6);
    border-radius: 999px;
    box-shadow: 0 4px 16px rgba(0, 0, 0, 0.25);
    padding: 4px 14px;
}
.trash-active {
    border: 2px solid #e01b24;
    background-color: rgba(224, 27, 36, 0.18);
    color: #e01b24;
}
.left-pane-toggle,
.left-pane-icon-btn {
    min-height: 0;
    min-width: 0;
    padding: 0;
}
.left-pane-row {
    min-height: 0;
    min-width: 0;
    padding: 0 4px;
    border-radius: 6px;
}
.left-pane-history-frame {
    min-width: 0;
    min-height: 0;
    padding: 1px;
    border: 2px solid transparent;
    border-radius: 3px;
}
.left-pane-history-current {
    border-color: #3584e4;
}
.left-pane-row-active {
    background-color: alpha(currentColor, 0.14);
    font-weight: bold;
}
.left-pane-row-flash {
    background-color: rgba(53, 132, 228, 0.45);
}
.left-pane-drop-active {
    outline: 2px dashed #3584e4;
    outline-offset: -2px;
    background-color: rgba(53, 132, 228, 0.10);
}
.left-pane-entry-error {
    border: 2px solid #e01b24;
    background-color: rgba(224, 27, 36, 0.08);
}
button.left-pane-header {
    min-height: 0;
    min-width: 0;
    padding: 0;
    border: none;
    border-radius: 0;
    background-color: transparent;
    font-size: 11px;
}
.left-pane-header-band {
    padding: 0 8px 0 5px;
}
button.left-pane-header image,
button.left-pane-header label {
    opacity: 0.72;
}
button.left-pane-header:hover image,
button.left-pane-header:hover label {
    opacity: 1;
}
button.left-pane-header-focused {
    font-weight: bold;
}
button.left-pane-header-focused image,
button.left-pane-header-focused label {
    opacity: 1;
}
button.left-pane-header-empty image,
button.left-pane-header-empty label {
    opacity: 0.45;
}
.left-pane-header-badge {
    font-size: 10px;
}
button.left-pane-header-arrow {
    min-height: 0;
    min-width: 0;
    padding: 0;
    border: none;
    border-radius: 0;
    background-color: transparent;
    font-size: 11px;
    line-height: 1;
    opacity: 0.72;
}
button.left-pane-header-arrow:hover {
    color: #ffffff;
    opacity: 1;
    background-color: transparent;
}
.left-pane-header-symbol {
    font-size: 13px;
    line-height: 1;
}
.left-pane-header-rename {
    padding: 0 6px 0 5px;
}
entry.left-pane-header-entry {
    min-height: 0;
    padding: 0 4px;
    font-size: 11px;
}
button.left-pane-marker {
    min-height: 0;
    min-width: 0;
    padding: 0 2px;
    font-size: 8px;
    line-height: 1;
    opacity: 0.85;
}
.icon-picker-grid {
    padding: 4px;
}
.icon-picker-grid > child {
    padding: 4px;
}
.icon-picker-emoji {
    font-size: 20px;
}
.icon-picker-group {
    min-width: 0;
    min-height: 0;
    padding: 2px 3px;
    font-size: 13px;
}
";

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
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use relm4::gtk::{self, CssProvider, CssSection};

    use super::MOCK_CSS;

    fn rule_body<'a>(css: &'a str, selector: &str) -> &'a str {
        let head = format!("{selector} {{");
        let after = css.split(&head).nth(1).expect("css rule start");
        after.split('}').next().expect("css rule end")
    }

    fn error_handler(
        sink: Rc<RefCell<Vec<String>>>,
    ) -> impl Fn(&CssProvider, &CssSection, &gtk::glib::Error) + 'static {
        move |_, sec, err| {
            let msg = format!("{sec:?}: {err}");
            let mut list = sink.borrow_mut();
            list.push(msg);
        }
    }

    fn assert_css_parses() {
        let log: Vec<String> = Vec::new();
        let cell = RefCell::new(log);
        let errors = Rc::new(cell);
        let handler = error_handler(errors.clone());
        let provider = CssProvider::new();
        provider.connect_parsing_error(handler);
        provider.load_from_string(MOCK_CSS);
        let found = errors.borrow();
        let empty = found.is_empty();
        assert!(empty, "{found:?}");
    }

    #[test]
    fn mock_css_parses_cleanly_and_styles_left_pane_header_bar() {
        let base = rule_body(MOCK_CSS, "button.left-pane-header");
        let no_border = base.contains("border: none");
        let no_pad = base.contains("padding: 0;");
        let no_radius = base.contains("border-radius: 0");
        let no_left = !base.contains("border-left:");
        assert!(no_border && no_pad && no_radius && no_left, "{base}");
        let focused = rule_body(MOCK_CSS, "button.left-pane-header-focused");
        let bold = focused.contains("font-weight: bold");
        let keeps_bg = !focused.contains("background-color:");
        let no_left_c = !focused.contains("border-left-color:");
        assert!(bold && keeps_bg && no_left_c, "{focused}");
        let band = rule_body(MOCK_CSS, ".left-pane-header-band");
        let pad = band.contains("padding: 0 8px 0 5px");
        let no_bg = !band.contains("background-color:");
        assert!(pad && no_bg, "{band}");
        assert!(MOCK_CSS.contains(".left-pane-header-arrow"));
        let arrow_hover =
            rule_body(MOCK_CSS, "button.left-pane-header-arrow:hover");
        assert!(arrow_hover.contains("color: #ffffff"));
        assert!(arrow_hover.contains("opacity: 1"));
        assert!(MOCK_CSS.contains(".left-pane-header-entry"));
        assert!(!MOCK_CSS.contains(".left-pane-sep-near"));
        crate::on_gtk_thread(assert_css_parses);
    }
}
