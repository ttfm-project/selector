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
    assert!(!MOCK_CSS.contains("@view_bg_color"));
    assert!(!MOCK_CSS.contains(".block-type"));
    assert!(!MOCK_CSS.contains(".finder-colon"));
    assert!(!MOCK_CSS.contains("\ngridview > child {"));
    assert!(!MOCK_CSS.contains("child:hover .card-tag-icon"));

    let floating = rule_body(MOCK_CSS, ".floating-panel");
    assert!(
        floating.contains("background-color: @surface_elevated"),
        "{floating}"
    );
    assert!(floating.contains("color: @fg_elevated"), "{floating}");

    let editing_frame =
        rule_body(MOCK_CSS, ".focus-preview-frame.focus-preview-frame-editing");
    assert!(editing_frame.contains("@accent_color"), "{editing_frame}");
    let edit_idle = rule_body(MOCK_CSS, ".focus-edit-icon-idle");
    assert!(edit_idle.contains("opacity:"), "{edit_idle}");
    let edit_active = rule_body(MOCK_CSS, ".focus-edit-icon-active");
    assert!(edit_active.contains("@accent_color"), "{edit_active}");
    let dirty_dot = rule_body(MOCK_CSS, ".focus-edit-dirty-dot");
    assert!(dirty_dot.contains("@accent_color"), "{dirty_dot}");
    let hotkey = rule_body(MOCK_CSS, ".focus-action-hotkey");
    assert!(hotkey.contains("opacity: 0.35"), "{hotkey}");
    let kbd = rule_body(MOCK_CSS, ".focus-kbd");
    assert!(kbd.contains("border: none"), "{kbd}");
    assert!(!kbd.contains("border-radius: 4px"), "{kbd}");
    assert!(!kbd.contains("1px solid"), "{kbd}");
    let kbd_ret = rule_body(MOCK_CSS, ".focus-kbd-return");
    assert!(!kbd_ret.contains("min-width: 30px"), "{kbd_ret}");
    let title_hover = rule_body(MOCK_CSS, ".focus-title-editable:hover");
    assert!(title_hover.contains("background-color:"), "{title_hover}");
    let title_entry = rule_body(MOCK_CSS, "entry.focus-title-entry");
    assert!(title_entry.contains("min-width: 0"), "{title_entry}");
    let more_item = rule_body(MOCK_CSS, "button.focus-more-menu-item");
    assert!(more_item.contains("border: none"), "{more_item}");
    let header = rule_body(MOCK_CSS, ".focus-open-apps-header");
    assert!(header.contains("opacity:"), "{header}");
    assert!(!MOCK_CSS.contains(".focus-app-default-active"));
    let app_row = rule_body(MOCK_CSS, ".focus-open-app-row");
    assert!(app_row.contains("transparent"), "{app_row}");
    let def_row = rule_body(MOCK_CSS, ".focus-open-app-row-default");
    assert!(def_row.contains("border:"), "{def_row}");
    assert!(def_row.contains("alpha(white, 0.14)"), "{def_row}");
    assert!(!def_row.contains("background-color"), "{def_row}");
    assert!(!def_row.contains("@accent_color"), "{def_row}");
    let app_hover = rule_body(MOCK_CSS, "button.focus-open-app-btn:hover");
    assert!(app_hover.contains("@accent_color"), "{app_hover}");
    let radio_focus = rule_body(MOCK_CSS, "button.focus-open-radio-btn:focus");
    assert!(!radio_focus.contains("@accent_color"), "{radio_focus}");
    let radio = rule_body(MOCK_CSS, ".focus-radio-active");
    assert!(!radio.contains("@accent_color"), "{radio}");
    assert!(radio.contains("opacity:"), "{radio}");

    let bar_err = rule_body(
        MOCK_CSS,
        ".ttql-input-box.ttql-bar-error,\n\
         .ttql-input-box.ttql-bar-error:focus-within",
    );
    assert!(bar_err.contains("2px solid @danger_color"), "{bar_err}");
    assert!(bar_err.contains("padding: 1px 5px"), "{bar_err}");

    let query_err = rule_body(
        MOCK_CSS,
        ".query-chip.tag-chip-error > button,\n\
         .query-chip.tag-chip.tag-chip-error:hover > button,\n\
         .query-chip.op-chip.tag-chip-error:hover > button",
    );
    assert!(query_err.contains("2px solid @danger_color"), "{query_err}");
    assert!(query_err.contains("padding: 4px 10px"), "{query_err}");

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
    let empty_hover = rule_body(
        MOCK_CSS,
        "button.left-pane-header-empty:hover image,\n\
         button.left-pane-header-empty:hover label",
    );
    assert!(empty_hover.contains("opacity: 0.45"), "{empty_hover}");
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
    let tag_chip = rule_body(MOCK_CSS, ".tag-chip");
    assert!(
        tag_chip.contains("alpha(@theme_selected_bg_color, 0.10)"),
        "{tag_chip}"
    );
    assert!(
        tag_chip.contains("alpha(@theme_selected_bg_color, 0.45)"),
        "{tag_chip}"
    );
    let unremovable = rule_body(MOCK_CSS, ".tag-chip-unremovable");
    assert!(
        unremovable.contains("rgba(120, 120, 120, 0.50)"),
        "{unremovable}"
    );
    let tag_selected = rule_body(MOCK_CSS, ".tag-chip-selected");
    assert!(
        tag_selected.contains("2px solid @theme_selected_bg_color"),
        "{tag_selected}"
    );
    assert!(
        tag_selected.contains("alpha(@theme_selected_bg_color, 0.16)"),
        "{tag_selected}"
    );
    let tag_sel_hover = rule_body(MOCK_CSS, ".tag-chip-selected:hover");
    assert!(
        tag_sel_hover.contains("alpha(@theme_selected_bg_color, 0.42)"),
        "{tag_sel_hover}"
    );
    let tag_exact = rule_body(MOCK_CSS, ".tag-chip-exact");
    assert!(tag_exact.contains("padding: 2px 8px"), "{tag_exact}");
    assert!(tag_exact.contains("font-weight: bold"), "{tag_exact}");
    assert!(
        tag_exact.contains("alpha(@warning_color, 0.10)"),
        "{tag_exact}"
    );
    assert!(
        tag_exact.contains("2px solid alpha(@warning_color, 0.85)"),
        "{tag_exact}"
    );
    let indirect_hover =
        rule_body(MOCK_CSS, ".tag-chip.tag-chip-indirect:hover");
    assert!(indirect_hover.contains("opacity: 0.78"), "{indirect_hover}");
    let cut_frame = rule_body(MOCK_CSS, ".cut-types-frame");
    assert!(
        cut_frame.contains("2px dashed alpha(@warning_color, 0.70)"),
        "{cut_frame}"
    );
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
    assert!(temp_base.contains("background-color 1400ms"), "{temp_base}");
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
    assert!(boost.contains("background-color:"), "{boost}");
    let stack_boost = rule_body(MOCK_CSS, ".stage-rank-boost-stack");
    assert!(stack_boost.contains("0 0 28px"), "{stack_boost}");
    assert!(MOCK_CSS.contains(".stage-boost-pulsing"));
    let boost_pos = MOCK_CSS.find(".stage-rank-boost").unwrap();
    let pinned_pos = MOCK_CSS.find(".stage-pinned {").unwrap();
    assert!(boost_pos > pinned_pos);
    assert!(MOCK_CSS.contains(".stage-item-drop-target:drop(active)"));
    assert!(MOCK_CSS.contains(".stage-pin-icon"));
    let pinned = rule_body(MOCK_CSS, ".stage-pinned");
    assert!(pinned.contains("font-weight: bold"), "{pinned}");
    assert!(
        pinned.contains("border: 2px solid @theme_selected_bg_color"),
        "{pinned}"
    );
    assert!(
        pinned.contains("alpha(@theme_selected_bg_color, 0.16)"),
        "{pinned}"
    );
    assert!(pinned.contains("transition:"), "{pinned}");
    assert!(MOCK_CSS.contains(".stage-pinned:hover"));
    let muted_tag =
        rule_body(MOCK_CSS, ".stage-pane.stage-hover-muted .tag-chip:hover");
    assert!(
        muted_tag.contains("alpha(@theme_selected_bg_color, 0.10)"),
        "{muted_tag}"
    );
    let muted_stack =
        rule_body(MOCK_CSS, ".stage-pane.stage-hover-muted .stack-chip:hover");
    assert!(
        muted_stack.contains("alpha(@theme_selected_bg_color, 0.12)"),
        "{muted_stack}"
    );
    let muted_pin = rule_body(
        MOCK_CSS,
        ".stage-pane.stage-hover-muted .stage-pinned:hover",
    );
    assert!(
        muted_pin.contains("alpha(@theme_selected_bg_color, 0.16)"),
        "{muted_pin}"
    );
    assert!(MOCK_CSS.contains(".stage-section-label"));
    let stage_search = rule_body(MOCK_CSS, ".stage-search-box");
    assert!(
        stage_search.contains("background-color: @surface_input"),
        "{stage_search}"
    );
    assert!(MOCK_CSS.contains(".stage-resize-handle"));
    assert!(MOCK_CSS.contains(".stage-resize-handle:hover"));
    assert!(MOCK_CSS.contains(".stage-resize-grip"));
    assert!(!MOCK_CSS.contains("item-highlight"));
    assert!(!MOCK_CSS.contains(".floating-action-pill"));
    let selected_frame = rule_body(MOCK_CSS, ".selected-tags-frame");
    assert!(selected_frame.contains("2px dashed"), "{selected_frame}");
    assert!(
        !selected_frame.contains("background-color:"),
        "{selected_frame}"
    );
    let with_toggle = rule_body(
        MOCK_CSS,
        ".selected-tags-frame.selected-tags-frame-with-toggle",
    );
    assert!(
        with_toggle.contains("padding-bottom: 16px"),
        "{with_toggle}"
    );
    assert!(with_toggle.contains("margin-bottom: 12px"), "{with_toggle}");
    let toggle_rule = rule_body(MOCK_CSS, ".selected-tags-toggle");
    assert!(
        toggle_rule.contains("background-color: @theme_bg_color"),
        "{toggle_rule}"
    );
    assert!(
        toggle_rule.contains("border-radius: 999px"),
        "{toggle_rule}"
    );
    assert!(MOCK_CSS.contains(".selected-tags-toggle:hover"));
    let paned_sep =
        rule_body(MOCK_CSS, "paned.horizontal > separator:dir(ltr)");
    assert!(paned_sep.contains("margin: 0 -4px"), "{paned_sep}");
    assert!(paned_sep.contains("padding: 0 4px"), "{paned_sep}");
    assert!(
        paned_sep.contains("background-position: center"),
        "{paned_sep}"
    );
    let finder_active = rule_body(MOCK_CSS, ".finder-box.finder-active");
    assert!(
        finder_active.contains("alpha(@success_color, 0.08)"),
        "{finder_active}"
    );
    assert!(MOCK_CSS.contains(".finder-pin"));
    let finder_pinned = rule_body(MOCK_CSS, ".finder-pin.finder-pinned");
    assert!(
        finder_pinned.contains("color: @success_color"),
        "{finder_pinned}"
    );
    let filter_frame = rule_body(MOCK_CSS, ".filter-results-frame");
    assert!(filter_frame.contains("2px dashed"), "{filter_frame}");
    assert!(MOCK_CSS.contains(".filter-results-heading"));
    assert!(MOCK_CSS.contains(".focus-props"));
    let badge = rule_body(MOCK_CSS, ".focus-prop-badge");
    assert!(badge.contains("alpha(currentColor, 0.08)"), "{badge}");
    let indirect = rule_body(MOCK_CSS, ".tag-chip-indirect");
    assert!(indirect.contains("opacity: 0.58"), "{indirect}");
    assert!(MOCK_CSS.contains(".tag-chip-query-nest"));
    assert!(MOCK_CSS.contains(".side-type-toggle"));
    let type_toggle = rule_body(MOCK_CSS, ".side-type-toggle");
    assert!(type_toggle.contains("transition: none;"), "{type_toggle}");
    assert!(MOCK_CSS.contains(".side-type-toggle:checked"));
    let type_active = rule_body(MOCK_CSS, ".side-type-toggle.side-type-active");
    assert!(
        type_active.contains("alpha(currentColor, 0.72)"),
        "{type_active}"
    );
    assert!(
        type_active.contains("alpha(currentColor, 0.05)"),
        "{type_active}"
    );
    assert!(
        !type_active.contains("@theme_selected_bg_color"),
        "{type_active}"
    );
    let type_scissors =
        rule_body(MOCK_CSS, ".side-type-toggle.side-type-scissors");
    assert!(
        type_scissors.contains("alpha(@warning_color, 0.16)"),
        "{type_scissors}"
    );
    assert!(MOCK_CSS.contains(".side-click-mode"));
    let click_mode = rule_body(MOCK_CSS, ".side-click-mode");
    assert!(click_mode.contains("transition: none;"), "{click_mode}");
    assert!(click_mode.contains("min-width: 24px;"), "{click_mode}");
    assert!(click_mode.contains("padding: 2px 5px;"), "{click_mode}");
    let click_or = rule_body(MOCK_CSS, ".side-click-mode.click-mode-or");
    assert!(click_or.contains("@theme_selected_bg_color"), "{click_or}");
    let click_and = rule_body(MOCK_CSS, ".side-click-mode.click-mode-and");
    assert!(click_and.contains("104, 158, 132"), "{click_and}");
    assert!(MOCK_CSS.contains(".side-click-mode.click-mode-diff"));
    assert!(MOCK_CSS.contains(".side-click-mode.click-mode-nest"));
    assert!(MOCK_CSS.contains(".side-func-mode"));
    let func_mode = rule_body(MOCK_CSS, ".side-func-mode");
    assert!(func_mode.contains("transition: none;"), "{func_mode}");
    assert!(func_mode.contains("min-width: 24px;"), "{func_mode}");
    assert!(func_mode.contains("padding: 2px 5px;"), "{func_mode}");
    assert!(MOCK_CSS.contains(".side-func-mode.func-mode-active"));
    assert!(MOCK_CSS.contains(".side-func-mode.func-drop-ready"));
    assert!(MOCK_CSS.contains(".side-random-button"));
    assert!(MOCK_CSS.contains(".side-random-button.random-mode-active"));
    assert!(MOCK_CSS.contains(".click-mode-menu-grid"));
    assert!(MOCK_CSS.contains(".click-mode-menu-header"));
    assert!(MOCK_CSS.contains(".side-clear-button"));
    assert!(MOCK_CSS.contains(".tag-inline-editor"));
    assert!(MOCK_CSS.contains(".tag-inline-label"));
    let inline_fields =
        rule_body(MOCK_CSS, ".tag-inline-type,\n.tag-inline-label");
    assert!(inline_fields.contains("min-width: 0;"), "{inline_fields}");
    let trash_ready =
        rule_body(MOCK_CSS, ".side-trash-button.trash-drop-ready");
    assert!(trash_ready.contains("color: #f66151"), "{trash_ready}");
    assert!(
        trash_ready.contains("rgba(224, 27, 36, 0.10)"),
        "{trash_ready}"
    );
    assert!(
        trash_ready.contains("rgba(224, 27, 36, 0.55)"),
        "{trash_ready}"
    );
    let trash_hover =
        rule_body(MOCK_CSS, ".side-trash-button.trash-drop-ready:drop(active)");
    assert!(
        trash_hover.contains("2px solid @danger_color"),
        "{trash_hover}"
    );
    assert!(
        trash_hover.contains("rgba(224, 27, 36, 0.24)"),
        "{trash_hover}"
    );
    let trash_forbid = rule_body(
        MOCK_CSS,
        ".side-trash-button.trash-drop-forbidden .trash-base-icon",
    );
    assert!(trash_forbid.contains("opacity: 0.32"), "{trash_forbid}");
    let forbid_icon = rule_body(MOCK_CSS, ".trash-forbidden-icon");
    assert!(
        forbid_icon.contains("rgba(255, 255, 255, 0.90)"),
        "{forbid_icon}"
    );
    let preview_bar = rule_body(MOCK_CSS, ".delete-preview-bar");
    assert!(
        preview_bar.contains("rgba(224, 27, 36, 0.70)"),
        "{preview_bar}"
    );
    assert!(
        preview_bar.contains("rgba(224, 27, 36, 0.12)"),
        "{preview_bar}"
    );
    let trash_card = rule_body(
        MOCK_CSS,
        ".trash-mode .items-grid > child:selected .item-card",
    );
    assert!(
        trash_card.contains("2px solid @danger_color"),
        "{trash_card}"
    );
    assert!(!trash_card.contains("padding:"), "{trash_card}");
    assert!(
        trash_card.contains("rgba(224, 27, 36, 0.16)"),
        "{trash_card}"
    );
    let trash_row =
        rule_body(MOCK_CSS, ".trash-mode columnview > listview > row:selected");
    assert!(trash_row.contains("rgba(224, 27, 36, 0.16)"), "{trash_row}");
    let cb = rule_body(MOCK_CSS, ".trash-checkbox");
    assert!(cb.contains("min-width: 18px"), "{cb}");
    assert!(cb.contains("min-height: 18px"), "{cb}");
    assert!(cb.contains("background-color: @theme_base_color"), "{cb}");
    assert!(
        cb.contains(
            "border: 1px solid mix(@theme_fg_color, @theme_base_color, 0.55)"
        ),
        "{cb}"
    );
    assert!(!cb.contains("@view_bg_color"), "{cb}");
    assert!(!cb.contains("alpha("), "{cb}");
    assert!(!cb.contains("rgba("), "{cb}");
    let cb_checked =
        rule_body(MOCK_CSS, ".trash-checkbox.trash-checkbox-checked");
    assert!(cb_checked.contains("@danger_color"), "{cb_checked}");
    assert!(cb_checked.contains("#ffffff"), "{cb_checked}");
    assert!(!MOCK_CSS.contains(".trash-rubberband-badge"));
    let rot_replace = rule_body(MOCK_CSS, ".icon-rotate-replace");
    assert!(
        rot_replace.contains("-gtk-icon-transform: rotate(-45deg)"),
        "{rot_replace}"
    );
    let rot_down = rule_body(MOCK_CSS, ".icon-rotate-down");
    assert!(
        rot_down.contains("-gtk-icon-transform: rotate(180deg)"),
        "{rot_down}"
    );
    let rot_max = rule_body(MOCK_CSS, ".icon-rotate-max");
    assert!(
        rot_max.contains("-gtk-icon-transform: rotate(180deg)"),
        "{rot_max}"
    );
    let mark_off = rule_body(MOCK_CSS, ".trash-checkbox-mark");
    assert!(mark_off.contains("opacity: 0"), "{mark_off}");
    let mark_on = rule_body(
        MOCK_CSS,
        ".trash-checkbox.trash-checkbox-checked .trash-checkbox-mark",
    );
    assert!(mark_on.contains("opacity: 1"), "{mark_on}");
    let preview_icon = rule_body(MOCK_CSS, ".delete-preview-icon");
    assert!(preview_icon.contains("@danger_color"), "{preview_icon}");
    let item_card = rule_body(MOCK_CSS, ".item-card");
    assert!(!item_card.contains("margin:"), "{item_card}");
    assert!(item_card.contains("padding: 10px"), "{item_card}");
    let card_small = rule_body(MOCK_CSS, ".item-card.item-card-icon-small");
    assert!(
        card_small.contains("padding: 20px 6px 8px 6px"),
        "{card_small}"
    );
    let card_med = rule_body(MOCK_CSS, ".item-card.item-card-icon-medium");
    assert!(card_med.contains("padding: 26px 8px 8px 8px"), "{card_med}");
    let card_large = rule_body(MOCK_CSS, ".item-card.item-card-icon-large");
    assert!(
        card_large.contains("padding: 26px 10px 10px 10px"),
        "{card_large}"
    );
    let grid_view = rule_body(MOCK_CSS, "gridview.items-grid");
    assert!(
        grid_view.contains("padding: 4px 12px 12px 12px"),
        "{grid_view}"
    );
    let grid_child = rule_body(MOCK_CSS, ".items-grid > child");
    assert!(grid_child.contains("padding: 0"), "{grid_child}");
    let grid_card = rule_body(MOCK_CSS, ".items-grid > child box.item-card");
    assert!(grid_card.contains("margin: 10px"), "{grid_card}");
    let card_selected =
        rule_body(MOCK_CSS, ".items-grid > child:selected .item-card");
    assert!(card_selected.contains("padding: 9px"), "{card_selected}");
    let sel_small = rule_body(
        MOCK_CSS,
        ".items-grid > child:selected .item-card.item-card-icon-small",
    );
    assert!(
        sel_small.contains("padding: 19px 5px 7px 5px"),
        "{sel_small}"
    );
    let sel_med = rule_body(
        MOCK_CSS,
        ".items-grid > child:selected .item-card.item-card-icon-medium",
    );
    assert!(sel_med.contains("padding: 25px 7px 7px 7px"), "{sel_med}");
    let sel_large = rule_body(
        MOCK_CSS,
        ".items-grid > child:selected .item-card.item-card-icon-large",
    );
    assert!(
        sel_large.contains("padding: 25px 9px 9px 9px"),
        "{sel_large}"
    );
    assert!(MOCK_CSS.contains(".origin-id-num-user"));
    assert!(MOCK_CSS.contains(".origin-id-num-plugin"));
    assert!(MOCK_CSS.contains(".origin-id-num-builtin"));
    let vol_style = rule_body(MOCK_CSS, ".origin-id-volatile");
    assert!(vol_style.contains("opacity: 0.55"), "{vol_style}");
    assert!(MOCK_CSS.contains(".item-id-tab"));
    let item_tab = rule_body(MOCK_CSS, ".item-id-tab");
    assert!(item_tab.contains("border: none"), "{item_tab}");
    assert!(item_tab.contains("margin: 11px 0 0 11px"), "{item_tab}");
    assert!(item_tab.contains("padding: 6px 8px 6px 8px"), "{item_tab}");
    assert!(
        item_tab.contains("border-radius: 9px 0 8px 0"),
        "{item_tab}"
    );
    assert!(
        item_tab.contains("background-color: @theme_base_color"),
        "{item_tab}"
    );
    let item_tab_small = rule_body(MOCK_CSS, ".item-id-tab.item-id-tab-small");
    assert!(
        item_tab_small.contains("padding: 4px 6px 4px 6px"),
        "{item_tab_small}"
    );
    assert!(!MOCK_CSS.contains(".item-card-has-tab"));
    assert!(!MOCK_CSS.contains(".focus-card-has-tab"));
    let focus_tab = rule_body(MOCK_CSS, ".focus-id-tab");
    assert!(focus_tab.contains("border: none"), "{focus_tab}");
    assert!(focus_tab.contains("margin: 2px 0 0 2px"), "{focus_tab}");
    assert!(
        focus_tab.contains("padding: 7px 12px 7px 12px"),
        "{focus_tab}"
    );
    assert!(focus_tab.contains("font-size: 13px"), "{focus_tab}");
    assert!(
        focus_tab.contains("background-color: @surface_elevated"),
        "{focus_tab}"
    );
    assert!(MOCK_CSS.contains(".focus-id-tab.focus-id-tab-volatile:hover"));
    let viewer_id = rule_body(MOCK_CSS, ".focus-viewer-id");
    assert!(viewer_id.contains("padding: 3px 9px"), "{viewer_id}");
    assert!(viewer_id.contains("font-size: 13px"), "{viewer_id}");
    assert!(
        MOCK_CSS.contains(".focus-viewer-id.focus-viewer-id-volatile:hover")
    );
    assert!(MOCK_CSS.contains(".focus-card-shell.focus-card-shell-large"));
    let ro_chip = rule_body(
        MOCK_CSS,
        ".side-preview-readonly .tag-chip,\n\
         .side-preview-readonly .tag-chip-selected,\n\
         .side-preview-readonly .tag-chip-forbidden,\n\
         .side-preview-readonly .side-group-type-chip.tag-chip-forbidden:hover,\n\
         .side-preview-readonly .stack-chip",
    );
    assert!(ro_chip.contains("opacity: 0.48"), "{ro_chip}");
    assert!(MOCK_CSS.contains("box.focus-card.focus-card-medium"));
    let large_card = rule_body(MOCK_CSS, "box.focus-card.focus-card-large");
    assert!(large_card.contains("margin: 0"), "{large_card}");
    assert!(MOCK_CSS.contains("box.focus-card.focus-card-viewer"));
    assert!(MOCK_CSS.contains(".focus-viewer-bar"));
    assert!(MOCK_CSS.contains("button.focus-close-btn"));
    let nav_side = rule_body(MOCK_CSS, "button.focus-nav-side");
    assert!(
        nav_side.contains("background-color: transparent"),
        "{nav_side}"
    );
    assert!(nav_side.contains("min-width: 60px"), "{nav_side}");
    assert!(nav_side.contains("min-height: 64px"), "{nav_side}");
    let nav_hover = rule_body(MOCK_CSS, "button.focus-nav-side:hover");
    assert!(
        nav_hover.contains("background-color: transparent"),
        "{nav_hover}"
    );
    assert!(nav_hover.contains("color: #ffffff"), "{nav_hover}");
    assert!(nav_hover.contains("text-shadow:"), "{nav_hover}");
    let nav_active = rule_body(MOCK_CSS, "button.focus-nav-side:active");
    assert!(
        nav_active.contains("background-color: transparent"),
        "{nav_active}"
    );
    assert!(MOCK_CSS.contains(".focus-hud-bar"));
    assert!(MOCK_CSS.contains(".focus-hud-hidden"));
    assert!(MOCK_CSS.contains(".focus-preview-frame"));
    assert!(MOCK_CSS.contains("textview.focus-preview-text"));
    assert!(MOCK_CSS.contains(".focus-text-gutter"));
    assert!(MOCK_CSS.contains(".focus-preview-dir"));
    assert!(!MOCK_CSS.contains("button.items-view-menu-tab"));
    let view_menu = rule_body(MOCK_CSS, ".items-view-menu");
    assert!(view_menu.contains("padding: 2px 8px"), "{view_menu}");
    assert!(view_menu.contains("transition: none"), "{view_menu}");
    let view_collapsed =
        rule_body(MOCK_CSS, ".items-view-menu.items-view-menu-collapsed");
    assert!(
        view_collapsed.contains("border-bottom: 1px solid alpha("),
        "{view_collapsed}"
    );
    assert!(
        view_collapsed.contains("transition: none"),
        "{view_collapsed}"
    );
    assert!(MOCK_CSS.contains(".items-view-menu button"));
    let toggle_btn =
        rule_body(MOCK_CSS, ".items-view-menu button.items-view-menu-toggle");
    assert!(toggle_btn.contains("min-width: 56px"), "{toggle_btn}");
    assert!(toggle_btn.contains("transition: none"), "{toggle_btn}");
    assert!(
        toggle_btn.contains("background-color: transparent"),
        "{toggle_btn}"
    );
    let toggle_hover = rule_body(
        MOCK_CSS,
        ".items-view-menu button.items-view-menu-toggle:hover",
    );
    assert!(
        toggle_hover.contains("background-color: transparent"),
        "{toggle_hover}"
    );
    assert!(toggle_hover.contains("color: #ffffff"), "{toggle_hover}");
    let collapsed_toggle = rule_body(
        MOCK_CSS,
        ".items-view-menu.items-view-menu-collapsed\n\
         \x20   button.items-view-menu-toggle",
    );
    assert!(
        collapsed_toggle.contains("min-height: 7px"),
        "{collapsed_toggle}"
    );
    assert!(
        collapsed_toggle.contains("padding: 0 12px"),
        "{collapsed_toggle}"
    );
    let scale_rule = rule_body(MOCK_CSS, ".items-view-menu scale");
    assert!(
        scale_rule.contains("padding: 21px 4px 3px 4px"),
        "{scale_rule}"
    );
    let size_badge = rule_body(MOCK_CSS, ".items-size-badge");
    assert!(size_badge.contains("min-height: 16px"), "{size_badge}");
    assert!(size_badge.contains("font-size: 12px"), "{size_badge}");
    let slider_hl =
        rule_body(MOCK_CSS, ".items-view-menu scale > trough > highlight");
    assert!(
        slider_hl.contains("rgba(255, 255, 255, 0.68)"),
        "{slider_hl}"
    );
    let short_mark = rule_body(
        MOCK_CSS,
        ".items-view-menu scale.horizontal > marks.bottom > mark > indicator",
    );
    assert!(short_mark.contains("min-height: 4px"), "{short_mark}");
    let long_mark = rule_body(
        MOCK_CSS,
        ".items-view-menu scale.horizontal > marks.bottom > mark:nth-child(3)\n\
         \x20   > indicator",
    );
    assert!(long_mark.contains("min-height: 8px"), "{long_mark}");
    let slider_knob = rule_body(
        MOCK_CSS,
        ".items-view-menu scale.horizontal.marks-after:not(.marks-before)\n\
         \x20   > trough > slider",
    );
    assert!(
        slider_knob.contains("background-image: none"),
        "{slider_knob}"
    );
    assert!(
        slider_knob.contains("border-radius: 999px"),
        "{slider_knob}"
    );
    assert!(
        slider_knob.contains("background-color: #f4f6f8"),
        "{slider_knob}"
    );
    let card_divider = rule_body(MOCK_CSS, ".card-tag-divider");
    assert!(card_divider.contains("min-height: 1px"), "{card_divider}");
    assert!(
        card_divider.contains("margin: 4px 14px 2px 14px"),
        "{card_divider}"
    );
    assert!(MOCK_CSS.contains(".card-tag-icons"));
    let card_tag = rule_body(MOCK_CSS, ".card-tag-icon");
    assert!(card_tag.contains("padding: 2px"), "{card_tag}");
    assert!(
        card_tag.contains("background-color: transparent"),
        "{card_tag}"
    );
    assert!(card_tag.contains("opacity: 0.45"), "{card_tag}");
    assert!(!card_tag.contains("@theme_selected_bg_color"), "{card_tag}");
    let card_tag_hover = rule_body(MOCK_CSS, ".card-tag-icon:hover");
    assert!(card_tag_hover.contains("opacity: 1.0"), "{card_tag_hover}");
    assert!(
        card_tag_hover.contains("color: #ffffff"),
        "{card_tag_hover}"
    );
    assert!(
        card_tag_hover.contains("background-color: transparent"),
        "{card_tag_hover}"
    );
    assert!(MOCK_CSS.contains(".thumb-frame"));
    let thumb_txt = rule_body(MOCK_CSS, ".thumb-text-preview");
    assert!(
        thumb_txt.contains("padding: 18px 8px 6px 8px"),
        "{thumb_txt}"
    );
    assert!(thumb_txt.contains("font-size: 12px"), "{thumb_txt}");
    let thumb_font_min =
        rule_body(MOCK_CSS, ".thumb-text-preview.thumb-font-6");
    assert!(
        thumb_font_min.contains("font-size: 6px"),
        "{thumb_font_min}"
    );
    let thumb_font_max =
        rule_body(MOCK_CSS, ".thumb-text-preview.thumb-font-24");
    assert!(
        thumb_font_max.contains("font-size: 24px"),
        "{thumb_font_max}"
    );
    let thumb_dir = rule_body(MOCK_CSS, ".thumb-dir-preview");
    assert!(
        thumb_dir.contains("padding: 18px 8px 6px 8px"),
        "{thumb_dir}"
    );
    assert!(thumb_dir.contains("font-size: 12px"), "{thumb_dir}");
    assert!(MOCK_CSS.contains(".list-columns-panel"));
    let col_btn = rule_body(MOCK_CSS, "button.list-columns-header-btn");
    assert!(
        col_btn.contains("background-color: @theme_base_color"),
        "{col_btn}"
    );
    assert!(col_btn.contains("margin: 0"), "{col_btn}");
    assert!(MOCK_CSS.contains("button.list-columns-header-btn:hover"));
    let row_hover =
        rule_body(MOCK_CSS, "columnview > listview > row:not(:selected):hover");
    assert!(
        row_hover.contains("background-color: transparent"),
        "{row_hover}"
    );
    assert!(row_hover.contains("background-image: none"), "{row_hover}");
    assert!(MOCK_CSS.contains(".item-media-row"));
    let list_media_handle =
        rule_body(MOCK_CSS, ".item-media-row.item-drag-handle");
    assert!(
        list_media_handle.contains("border-radius: 6px 0 0 6px"),
        "{list_media_handle}"
    );
    let list_name_handle = rule_body(MOCK_CSS, ".item-row.item-drag-handle");
    assert!(
        list_name_handle.contains("border-radius: 0 6px 6px 0"),
        "{list_name_handle}"
    );
    let list_media_hover =
        rule_body(MOCK_CSS, ".item-media-row.item-drag-handle.item-row-hover");
    assert!(
        list_media_hover
            .contains("background-color: alpha(currentColor, 0.08)"),
        "{list_media_hover}"
    );
    assert!(
        list_media_hover.contains("inset 1px 0 0 0 alpha(currentColor, 0.16)"),
        "{list_media_hover}"
    );
    let list_name_hover =
        rule_body(MOCK_CSS, ".item-row.item-drag-handle.item-row-hover");
    assert!(
        list_name_hover.contains("background-color: alpha(currentColor, 0.08)"),
        "{list_name_hover}"
    );
    assert!(
        list_name_hover.contains("inset -1px 0 0 0 alpha(currentColor, 0.16)"),
        "{list_name_hover}"
    );
    assert!(MOCK_CSS.contains(".item-icon-mode-panel"));
    assert!(MOCK_CSS.contains(".item-icon-mode-active"));
    assert!(MOCK_CSS.contains(".item-thumb-display-active"));
    let drop_cell = rule_body(
        MOCK_CSS,
        ".item-drop-cell:drop(active) .item-card,\n\
         .item-drop-cell:drop(active) .item-media-row,\n\
         .item-drop-cell:drop(active) .item-row,\n\
         .item-drop-cell.item-drop-group-active .item-card,\n\
         .item-drop-cell.item-drop-group-active .item-media-row,\n\
         .item-drop-cell.item-drop-group-active .item-row",
    );
    assert!(drop_cell.contains("outline:"), "{drop_cell}");
    assert!(drop_cell.contains("@accent_color"), "{drop_cell}");
    let decal_btn = rule_body(MOCK_CSS, "button.toggle.decal-type-toggle");
    assert!(decal_btn.contains("font-size: 14px"), "{decal_btn}");
    assert!(decal_btn.contains("padding: 5px 11px"), "{decal_btn}");
    assert!(decal_btn.contains("1px dashed"), "{decal_btn}");
    let decal_on =
        rule_body(MOCK_CSS, "button.toggle.decal-type-toggle:checked");
    assert!(decal_on.contains("1px solid @accent_color"), "{decal_on}");
    assert!(decal_on.contains("font-weight: bold"), "{decal_on}");
    assert!(decal_on.contains("background-color:"), "{decal_on}");
    let decal_partial = rule_body(
        MOCK_CSS,
        "button.toggle.decal-type-toggle.decal-type-toggle-partial",
    );
    assert!(decal_partial.contains("1px dashed"), "{decal_partial}");
    let mode_on =
        rule_body(MOCK_CSS, "button.toggle.decal-type-mode-btn:checked");
    assert!(mode_on.contains("border-color: @accent_color"), "{mode_on}");
    let stack_card = rule_body(MOCK_CSS, ".decal-mini-card-stack");
    assert!(stack_card.contains("box-shadow:"), "{stack_card}");
    let stack_badge = rule_body(MOCK_CSS, ".decal-stack-badge");
    assert!(
        stack_badge.contains("border-radius: 999px"),
        "{stack_badge}"
    );
    let arrow_count = rule_body(MOCK_CSS, ".decal-arrow-count");
    assert!(arrow_count.contains("tnum"), "{arrow_count}");
    let confirm_btn = rule_body(MOCK_CSS, "button.modal-confirm-btn");
    assert!(confirm_btn.contains("min-width: 116px"), "{confirm_btn}");
    let err_lbl = rule_body(MOCK_CSS, ".decal-error-label");
    assert!(err_lbl.contains("min-height: 20px"), "{err_lbl}");
    assert!(err_lbl.contains("#ff8a80"), "{err_lbl}");
    let special_sep = rule_body(MOCK_CSS, "separator.decal-special-sep");
    assert!(special_sep.contains("background-color:"), "{special_sep}");
    let modal_bd = rule_body(MOCK_CSS, ".modal-backdrop");
    assert!(modal_bd.contains("0.74"), "{modal_bd}");
    let focus_dim = rule_body(MOCK_CSS, ".focus-dimmer");
    assert!(focus_dim.contains("0.65"), "{focus_dim}");
    let subtle_card = rule_body(MOCK_CSS, "box.modal-card.modal-card-subtle");
    assert!(
        subtle_card.contains("padding: 10px 14px 14px 14px"),
        "{subtle_card}"
    );
    assert!(MOCK_CSS.contains("box.modal-card.modal-card-bare"));
    let outer_title = rule_body(MOCK_CSS, ".dir-drop-outer-title");
    assert!(
        outer_title.contains("color: alpha(#ffffff, 0.72)"),
        "{outer_title}"
    );
    assert!(outer_title.contains("text-shadow:"), "{outer_title}");
    let standalone = rule_body(MOCK_CSS, "button.dir-drop-standalone-card");
    assert!(standalone.contains("border-radius: 12px"), "{standalone}");
    assert!(
        standalone.contains("background-color: shade(@surface_elevated, 0.70)"),
        "{standalone}"
    );
    assert!(standalone.contains("box-shadow:"), "{standalone}");
    assert!(MOCK_CSS.contains("button.dir-drop-standalone-card > box"));
    assert!(MOCK_CSS
        .contains(".dir-drop-choice-col:not(.dir-drop-choice-disabled):hover"));
    assert!(MOCK_CSS.contains("transform: translateY(-4px)"));
    assert!(MOCK_CSS.contains("opacity: 1.0;"));
    assert!(MOCK_CSS.contains("background-color: @surface_elevated;"));
    assert!(MOCK_CSS.contains(".decal-mini-kind-tab"));
    assert!(MOCK_CSS.contains(".dir-drop-hint-label"));
    assert!(MOCK_CSS
        .contains("button.toggle.decal-type-toggle.dir-drop-op-disabled"));
    assert!(MOCK_CSS.contains("button.dir-drop-back-btn"));
    assert!(MOCK_CSS.contains(".dir-drop-dest-path"));
    assert!(MOCK_CSS.contains(".side-type-toggle.side-tags-active"));
    let grp_frame = rule_body(MOCK_CSS, ".side-type-group-frame");
    assert!(grp_frame.contains("1px dashed"), "{grp_frame}");
    let grp_chip = rule_body(MOCK_CSS, ".side-group-type-chip");
    assert!(grp_chip.contains("font-weight: bold"), "{grp_chip}");
    assert!(!grp_chip.contains("border-color"), "{grp_chip}");
    assert!(MOCK_CSS.contains(".side-group-type-chip.tag-chip-forbidden:hover"));
    assert!(MOCK_CSS.contains(
        ".side-preview-readonly .side-group-type-chip.tag-chip-forbidden:hover"
    ));
    assert!(MOCK_CSS.contains("button.side-group-more-btn"));
    assert!(MOCK_CSS.contains(".path-card"));
    assert!(MOCK_CSS.contains(".path-choice-row"));
    assert!(MOCK_CSS.contains("button.path-check-jump-btn"));
    assert!(MOCK_CSS.contains(".path-card button.toggle.decal-type-toggle"));
    let linked_icon = rule_body(
        MOCK_CSS,
        ".fc-collapsed-tab:hover .fc-strip-tag-icon,\n\
         .fc-toggle-strip:hover .fc-strip-tag-icon,\n\
         .fc-toggle-strip.fc-strip-linked-hover .fc-strip-tag-icon",
    );
    assert!(linked_icon.contains("opacity: 1.0"), "{linked_icon}");
    let linked_chevron = rule_body(
        MOCK_CSS,
        ".fc-collapsed-tab:hover .fc-strip-chevron,\n\
         .fc-toggle-strip:hover .fc-strip-chevron,\n\
         .fc-toggle-strip.fc-strip-linked-hover .fc-strip-chevron",
    );
    assert!(linked_chevron.contains("opacity: 0.50"), "{linked_chevron}");
    crate::on_gtk_thread(assert_css_parses);
}
