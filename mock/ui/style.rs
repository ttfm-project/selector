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
paned.horizontal > separator:dir(ltr) {
    margin: 0 -4px;
    padding: 0 4px;
    background-position: center;
}
.tag-chip {
    padding: 3px 9px;
    border-radius: 999px;
    background-color: rgba(53, 132, 228, 0.16);
    border: 1px solid rgba(53, 132, 228, 0.35);
    font-size: 13px;
}
.tag-chip:hover {
    background-color: rgba(53, 132, 228, 0.26);
}
.tag-chip-selected {
    padding: 2px 8px;
    border-radius: 5px;
    border: 2px solid #3584e4;
    background-color: rgba(53, 132, 228, 0.22);
    font-size: 13px;
}
.stack-chip {
    padding: 3px 9px;
    border-radius: 8px;
    background-color: rgba(53, 132, 228, 0.18);
    border: 1px solid rgba(53, 132, 228, 0.55);
    font-size: 13px;
}
.stack-chip:hover {
    background-color: rgba(53, 132, 228, 0.30);
}
.tag-chip-forbidden {
    padding: 3px 9px;
    border-radius: 999px;
    opacity: 0.55;
    background-color: rgba(120, 120, 120, 0.20);
    border: 1px solid rgba(120, 120, 120, 0.35);
    font-size: 13px;
}
.tag-chip-query-and {
    border: 1px dashed rgba(104, 158, 132, 0.55);
    background-color: rgba(104, 158, 132, 0.08);
}
.tag-chip-query-and:hover {
    background-color: rgba(104, 158, 132, 0.15);
}
.tag-chip-query-not {
    border: 1px dotted rgba(176, 104, 108, 0.55);
    background-color: rgba(176, 104, 108, 0.07);
}
.tag-chip-query-not:hover {
    background-color: rgba(176, 104, 108, 0.14);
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
.selected-tags-frame {
    border: 2px dashed rgba(53, 132, 228, 0.85);
    border-radius: 8px;
    padding: 6px;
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
    background-image: none;
    background-color: #2b2b2b;
    color: #f6f5f4;
    border: 1px solid rgba(53, 132, 228, 0.65);
    border-radius: 999px;
    box-shadow: 0 4px 16px rgba(0, 0, 0, 0.45);
    padding: 4px 10px;
}
.rubberband-box {
    border: 1px solid #3584e4;
    background-color: rgba(53, 132, 228, 0.18);
    border-radius: 3px;
}
.compact-pill-btn {
    min-width: 0;
    min-height: 0;
    padding: 3px 7px;
}
.stage-temp {
    border-style: dashed;
    transition: border-color 350ms ease-out, box-shadow 350ms ease-out,
        opacity 350ms ease-out;
}
.stage-temp-rank-7 {
    opacity: 0.10;
}
.stage-temp-rank-8 {
    opacity: 0.21;
}
.stage-temp-rank-9 {
    opacity: 0.33;
}
.stage-temp-rank-10 {
    opacity: 0.44;
}
.stage-temp-rank-11 {
    opacity: 0.55;
}
.stage-temp-rank-12 {
    opacity: 0.66;
}
.stage-temp-rank-13 {
    opacity: 0.78;
}
.stage-temp-rank-14 {
    opacity: 0.89;
}
.stage-temp-rank-15 {
    opacity: 1.00;
}
.stage-pane:not(.stage-hover-muted) .stage-temp:hover {
    opacity: 1.0;
}
.stage-rank-boost {
    border-color: #3584e4;
    box-shadow: 0 0 6px rgba(53, 132, 228, 0.75);
    opacity: 1.0;
}
.stage-pin-icon {
    opacity: 0.85;
}
.stage-pinned {
    font-weight: bold;
    border: 2px solid #3584e4;
    background-color: rgba(53, 132, 228, 0.24);
    padding: 2px 8px;
}
.stage-pinned:hover {
    background-color: rgba(53, 132, 228, 0.34);
}
.stage-pane.stage-hover-muted .tag-chip:hover {
    background-color: rgba(53, 132, 228, 0.16);
}
.stage-pane.stage-hover-muted .stack-chip:hover {
    background-color: rgba(53, 132, 228, 0.18);
}
.stage-pane.stage-hover-muted .stage-pinned:hover {
    background-color: rgba(53, 132, 228, 0.24);
}
.stage-section-label {
    font-size: 11px;
    opacity: 0.72;
    font-weight: bold;
}
.stage-search-box {
    background-color: @view_bg_color;
    border: 1px solid alpha(currentColor, 0.28);
    border-radius: 6px;
    padding: 0 6px;
    min-height: 28px;
}
.stage-resize-handle {
    background-color: transparent;
}
.stage-resize-handle:hover .stage-resize-grip {
    background-color: #3584e4;
}
.stage-resize-grip {
    min-width: 36px;
    min-height: 2px;
    border-radius: 999px;
    background-color: alpha(currentColor, 0.30);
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
        assert!(MOCK_CSS.contains(".tag-chip-selected"));
        let query_and = rule_body(MOCK_CSS, ".tag-chip-query-and");
        assert!(
            query_and.contains("1px dashed rgba(104, 158, 132, 0.55)"),
            "{query_and}"
        );
        assert!(
            query_and.contains("rgba(104, 158, 132, 0.08)"),
            "{query_and}"
        );
        assert!(!query_and.contains("46, 194, 126"), "{query_and}");
        let query_not = rule_body(MOCK_CSS, ".tag-chip-query-not");
        assert!(
            query_not.contains("1px dotted rgba(176, 104, 108, 0.55)"),
            "{query_not}"
        );
        assert!(
            query_not.contains("rgba(176, 104, 108, 0.07)"),
            "{query_not}"
        );
        assert!(!query_not.contains("224, 27, 36"), "{query_not}");
        assert!(MOCK_CSS.contains(".stack-chip"));
        assert!(MOCK_CSS.contains(".rubberband-box"));
        assert!(MOCK_CSS.contains(".compact-pill-btn"));
        let temp_base = rule_body(MOCK_CSS, ".stage-temp");
        assert!(temp_base.contains("transition:"), "{temp_base}");
        assert!(!MOCK_CSS.contains(".stage-temp-rank-6"));
        for (rank, opacity) in [
            ("7", "0.10"),
            ("8", "0.21"),
            ("9", "0.33"),
            ("10", "0.44"),
            ("11", "0.55"),
            ("12", "0.66"),
            ("13", "0.78"),
            ("14", "0.89"),
            ("15", "1.00"),
        ] {
            let class_name = format!(".stage-temp-rank-{rank}");
            let body = rule_body(MOCK_CSS, &class_name);
            assert!(body.contains(&format!("opacity: {opacity}")), "{body}");
        }
        let hover = rule_body(
            MOCK_CSS,
            ".stage-pane:not(.stage-hover-muted) .stage-temp:hover",
        );
        assert!(hover.contains("opacity: 1.0"), "{hover}");
        let boost = rule_body(MOCK_CSS, ".stage-rank-boost");
        assert!(boost.contains("opacity: 1.0"), "{boost}");
        assert!(MOCK_CSS.contains(".stage-pin-icon"));
        let pinned = rule_body(MOCK_CSS, ".stage-pinned");
        assert!(pinned.contains("font-weight: bold"), "{pinned}");
        assert!(pinned.contains("border: 2px solid #3584e4"), "{pinned}");
        assert!(MOCK_CSS.contains(".stage-pinned:hover"));
        let muted_tag = rule_body(
            MOCK_CSS,
            ".stage-pane.stage-hover-muted .tag-chip:hover",
        );
        assert!(
            muted_tag.contains("background-color: rgba(53, 132, 228, 0.16)"),
            "{muted_tag}"
        );
        let muted_stack = rule_body(
            MOCK_CSS,
            ".stage-pane.stage-hover-muted .stack-chip:hover",
        );
        assert!(
            muted_stack.contains("background-color: rgba(53, 132, 228, 0.18)"),
            "{muted_stack}"
        );
        let muted_pin = rule_body(
            MOCK_CSS,
            ".stage-pane.stage-hover-muted .stage-pinned:hover",
        );
        assert!(
            muted_pin.contains("background-color: rgba(53, 132, 228, 0.24)"),
            "{muted_pin}"
        );
        assert!(MOCK_CSS.contains(".stage-section-label"));
        assert!(MOCK_CSS.contains(".stage-search-box"));
        assert!(MOCK_CSS.contains(".stage-resize-handle"));
        assert!(MOCK_CSS.contains(".stage-resize-handle:hover"));
        assert!(MOCK_CSS.contains(".stage-resize-grip"));
        assert!(!MOCK_CSS.contains("item-highlight"));
        let pill = rule_body(MOCK_CSS, ".floating-action-pill");
        assert!(pill.contains("background-color: #2b2b2b"));
        let selected_frame = rule_body(MOCK_CSS, ".selected-tags-frame");
        assert!(selected_frame.contains("2px dashed"), "{selected_frame}");
        assert!(
            !selected_frame.contains("background-color:"),
            "{selected_frame}"
        );
        let paned_sep =
            rule_body(MOCK_CSS, "paned.horizontal > separator:dir(ltr)");
        assert!(paned_sep.contains("margin: 0 -4px"), "{paned_sep}");
        assert!(paned_sep.contains("padding: 0 4px"), "{paned_sep}");
        assert!(
            paned_sep.contains("background-position: center"),
            "{paned_sep}"
        );
        crate::on_gtk_thread(assert_css_parses);
    }
}
