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
    background-color: alpha(@theme_selected_bg_color, 0.10);
    border: 1px solid alpha(@theme_selected_bg_color, 0.45);
    font-size: 13px;
}
.tag-chip:hover {
    background-color: alpha(@theme_selected_bg_color, 0.18);
}
.stack-chip {
    padding: 3px 9px;
    border-radius: 8px;
    background-color: alpha(@theme_selected_bg_color, 0.12);
    border: 1px solid alpha(@theme_selected_bg_color, 0.55);
    font-size: 13px;
}
.stack-chip:hover {
    background-color: alpha(@theme_selected_bg_color, 0.20);
}
.tag-chip-forbidden {
    padding: 3px 9px;
    border-radius: 999px;
    opacity: 0.55;
    background-color: rgba(120, 120, 120, 0.20);
    border: 1px solid rgba(120, 120, 120, 0.35);
    font-size: 13px;
}
.tag-chip-indirect {
    opacity: 0.58;
    background-color: alpha(currentColor, 0.04);
    border: 1px dashed alpha(currentColor, 0.25);
}
.tag-chip-exact {
    font-weight: bold;
    background-color: alpha(@warning_color, 0.10);
    border: 2px solid alpha(@warning_color, 0.85);
}
.tag-chip-exact:hover {
    background-color: alpha(@warning_color, 0.16);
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
.tag-chip-query-nest {
    border: 1px dashed rgba(168, 120, 224, 0.72);
    background-color: rgba(168, 120, 224, 0.10);
}
.tag-chip-query-nest:hover {
    background-color: rgba(168, 120, 224, 0.18);
}
.tag-chip-selected {
    padding: 2px 8px;
    border-radius: 5px;
    border: 2px solid @theme_selected_bg_color;
    background-color: alpha(@theme_selected_bg_color, 0.16);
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
.finder-box.finder-active {
    border: 1.5px solid alpha(@success_color, 0.85);
    background-color: alpha(@success_color, 0.08);
}
.finder-pin {
    min-width: 24px;
    min-height: 24px;
    padding: 2px;
}
.finder-pin.finder-pinned {
    color: @success_color;
    background-color: alpha(@success_color, 0.16);
    border: 1px solid alpha(@success_color, 0.55);
}
.filter-results-frame {
    border: 2px dashed alpha(@success_color, 0.70);
    border-radius: 8px;
    padding: 6px;
    background-color: alpha(@success_color, 0.04);
}
.filter-results-heading {
    font-size: 12px;
    font-weight: bold;
    color: @success_color;
}
.side-type-toggle {
    min-height: 24px;
    padding: 1px 6px;
    border-radius: 999px;
    font-size: 12px;
    font-weight: bold;
    transition: none;
    border: 1px solid alpha(currentColor, 0.28);
    background-color: alpha(currentColor, 0.05);
}
.side-type-toggle:checked,
.side-type-toggle.side-type-active {
    border: 1.5px solid alpha(currentColor, 0.72);
    background-color: alpha(currentColor, 0.05);
}
.side-type-toggle.side-type-scissors {
    border: 1.5px solid alpha(@warning_color, 0.85);
    background-color: alpha(@warning_color, 0.16);
}
.side-click-mode {
    min-height: 24px;
    min-width: 24px;
    padding: 2px 5px;
    border-radius: 999px;
    font-size: 12px;
    font-weight: bold;
    transition: none;
    border: 1px solid alpha(currentColor, 0.28);
    background-color: alpha(currentColor, 0.05);
}
.side-click-mode.click-mode-or {
    border: 1.5px solid @theme_selected_bg_color;
    background-color: alpha(@theme_selected_bg_color, 0.22);
}
.side-click-mode.click-mode-and {
    border: 1.5px solid rgba(104, 158, 132, 0.90);
    background-color: rgba(104, 158, 132, 0.24);
}
.side-click-mode.click-mode-diff {
    border: 1.5px solid rgba(224, 90, 90, 0.88);
    background-color: rgba(224, 90, 90, 0.20);
}
.side-click-mode.click-mode-nest {
    border: 1.5px solid rgba(168, 120, 224, 0.90);
    background-color: rgba(168, 120, 224, 0.22);
}
.side-func-mode {
    min-height: 24px;
    min-width: 24px;
    padding: 2px 5px;
    border-radius: 999px;
    font-size: 12px;
    font-weight: bold;
    transition: none;
    border: 1px solid alpha(currentColor, 0.28);
    background-color: alpha(currentColor, 0.05);
}
.side-func-mode.func-mode-active {
    border: 1.5px solid @theme_selected_bg_color;
    background-color: alpha(@theme_selected_bg_color, 0.18);
}
.side-func-mode.func-drop-ready {
    border: 1.5px solid alpha(@warning_color, 0.85);
    background-color: alpha(@warning_color, 0.18);
}
.click-mode-menu-grid {
    padding: 4px;
}
.click-mode-menu-header {
    font-size: 11px;
    font-weight: bold;
    opacity: 0.72;
}
.side-clear-button {
    min-height: 24px;
    min-width: 24px;
    padding: 2px 6px;
    border-radius: 999px;
    font-size: 12px;
    border: 1px solid alpha(currentColor, 0.22);
    background-color: alpha(currentColor, 0.04);
}
.selected-tags-frame {
    border: 2px dashed rgba(53, 132, 228, 0.85);
    border-radius: 8px;
    padding: 6px;
}
.selected-tags-frame.selected-tags-frame-with-toggle {
    padding-bottom: 16px;
    margin-bottom: 12px;
}
.selected-tags-toggle {
    min-height: 22px;
    padding: 1px 10px;
    border-radius: 999px;
    font-size: 11px;
    background-color: @theme_bg_color;
    background-image: none;
    border: 1px solid rgba(53, 132, 228, 0.75);
    color: rgba(53, 132, 228, 0.95);
}
.selected-tags-toggle:hover {
    background-image: linear-gradient(
        rgba(53, 132, 228, 0.12),
        rgba(53, 132, 228, 0.12)
    );
}
.cut-types-frame {
    border: 2px dashed alpha(@warning_color, 0.70);
    border-radius: 8px;
    padding: 6px;
}
.focus-props {
    margin-top: 2px;
}
.focus-prop-badge {
    padding: 2px 8px;
    border-radius: 999px;
    font-size: 12px;
    background-color: alpha(currentColor, 0.08);
    border: 1px solid alpha(currentColor, 0.22);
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
    padding: 0;
    background: none;
}
gridview > child box.item-card {
    margin: 10px;
}
gridview > child:selected .item-card {
    padding: 9px;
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
/* Chip paint lives on part buttons: box border/padding ignore clicks */
.query-block.query-chip,
.query-block.query-chip:hover {
    padding: 0;
    border: none;
    background-color: transparent;
    background-image: none;
}
.query-chip.tag-chip > button {
    background-color: alpha(@theme_selected_bg_color, 0.10);
    border: 1px solid alpha(@theme_selected_bg_color, 0.45);
    border-radius: 999px;
}
.query-chip.tag-chip:hover > button {
    background-color: alpha(@theme_selected_bg_color, 0.18);
}
.query-chip.op-chip > button {
    background-color: rgba(245, 194, 17, 0.22);
    border: 1px solid rgba(245, 194, 17, 0.45);
    border-radius: 6px;
}
.query-chip.op-chip:hover > button {
    background-color: rgba(245, 194, 17, 0.32);
}
.query-chip.paren-chip > button {
    background-color: rgba(145, 65, 172, 0.22);
    border: 1px solid rgba(145, 65, 172, 0.5);
    border-radius: 6px;
}
.query-chip.tag-chip-error > button {
    background-color: rgba(224, 27, 36, 0.20);
    border: 2px solid #e01b24;
}
.query-chip > button:first-child {
    padding-left: 4px;
}
.query-chip > button:last-child {
    padding-right: 4px;
}
.query-chip > button:not(:first-child) {
    border-left-width: 0;
    border-top-left-radius: 0;
    border-bottom-left-radius: 0;
}
.query-chip > button:not(:last-child) {
    border-right-width: 0;
    border-top-right-radius: 0;
    border-bottom-right-radius: 0;
}
.query-chip.paren-chip > button {
    padding: 5px 17px;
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
    border: 2px solid @theme_selected_bg_color;
    background-color: alpha(@theme_selected_bg_color, 0.16);
    padding: 2px 8px;
}
.stage-pinned:hover {
    background-color: alpha(@theme_selected_bg_color, 0.24);
}
.stage-pane.stage-hover-muted .tag-chip:hover {
    background-color: alpha(@theme_selected_bg_color, 0.10);
}
.stage-pane.stage-hover-muted .stack-chip:hover {
    background-color: alpha(@theme_selected_bg_color, 0.12);
}
.stage-pane.stage-hover-muted .stage-pinned:hover {
    background-color: alpha(@theme_selected_bg_color, 0.16);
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
.side-trash-button.trash-drop-ready {
    border: 1.5px solid rgba(224, 27, 36, 0.55);
    background-color: rgba(224, 27, 36, 0.10);
    color: #f66151;
}
.side-trash-button.trash-drop-ready:drop(active) {
    border: 2px solid #e01b24;
    background-color: rgba(224, 27, 36, 0.24);
    color: #ff7b63;
}
.side-trash-button.trash-drop-forbidden .trash-base-icon {
    opacity: 0.32;
}
.trash-forbidden-icon {
    color: rgba(255, 255, 255, 0.90);
}
.delete-preview-bar {
    padding: 8px 12px;
    border-radius: 8px;
    border: 1.5px solid rgba(224, 27, 36, 0.70);
    background-color: rgba(224, 27, 36, 0.12);
}
.delete-preview-icon {
    color: #e01b24;
}
.trash-mode gridview > child:selected .item-card {
    padding: 9px;
    border: 2px solid #e01b24;
    background-color: rgba(224, 27, 36, 0.16);
}
.trash-mode columnview > listview > row:selected {
    background-color: rgba(224, 27, 36, 0.16);
}
.trash-checkbox {
    min-width: 18px;
    min-height: 18px;
    border-radius: 5px;
    border: 1px solid mix(@theme_fg_color, @theme_base_color, 0.55);
    background-color: @theme_base_color;
}
gridview > child box.trash-checkbox {
    margin: 0;
}
.trash-checkbox-mark {
    opacity: 0;
}
.trash-checkbox.trash-checkbox-checked {
    border-color: #e01b24;
    background-color: #e01b24;
    color: #ffffff;
}
.trash-checkbox.trash-checkbox-checked .trash-checkbox-mark {
    opacity: 1;
}
.icon-rotate-replace {
    -gtk-icon-transform: rotate(-45deg);
}
.icon-rotate-max {
    -gtk-icon-transform: rotate(180deg);
}
.side-preview-readonly .tag-chip,
.side-preview-readonly .tag-chip-selected,
.side-preview-readonly .tag-chip-forbidden {
    opacity: 0.48;
    border-color: alpha(currentColor, 0.25);
    background-color: alpha(currentColor, 0.04);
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
box.focus-card.focus-card-medium {
    padding: 18px;
}
box.focus-card.focus-card-large {
    margin: 10px 64px;
    padding: 10px 14px;
    border-radius: 10px;
}
box.focus-card.focus-card-viewer {
    margin: 0;
    padding: 0;
    border-width: 0;
    border-radius: 0;
    background-color: #161618;
    box-shadow: none;
}
.focus-viewer-bar {
    min-height: 28px;
}
.focus-viewer-bar button,
.focus-viewer-bar togglebutton {
    min-height: 0;
    min-width: 0;
    padding: 3px 8px;
    font-size: 12px;
}
.focus-preview-modes button,
button.focus-close-btn {
    min-height: 0;
    min-width: 26px;
    padding: 3px 6px;
    font-size: 12px;
}
button.focus-nav-side {
    min-width: 60px;
    min-height: 64px;
    padding: 4px;
    border-radius: 10px;
    background-color: transparent;
    background-image: none;
    border: none;
    box-shadow: none;
    font-size: 18px;
    color: alpha(#f6f5f4, 0.58);
    text-shadow: 0 1px 3px rgba(0, 0, 0, 0.55);
    transition: opacity 220ms ease, color 140ms ease, text-shadow 140ms ease;
}
button.focus-nav-side:hover {
    background-color: transparent;
    background-image: none;
    box-shadow: none;
    color: #ffffff;
    font-size: 22px;
    text-shadow:
        0 0 10px alpha(white, 0.72),
        0 1px 4px rgba(0, 0, 0, 0.85);
}
button.focus-nav-side:active {
    background-color: transparent;
    background-image: none;
    box-shadow: none;
    color: #ffffff;
}
button.focus-nav-side:disabled {
    opacity: 0.25;
}
.focus-hud-bar {
    background-color: rgba(24, 24, 28, 0.78);
    border: 1px solid alpha(white, 0.16);
    border-radius: 10px;
    padding: 6px 10px;
    margin: 10px;
    transition: opacity 220ms ease;
}
.focus-hud-hidden {
    opacity: 0;
}
.focus-preview-frame {
    background-color: rgba(0, 0, 0, 0.24);
    border: 1px solid alpha(white, 0.14);
    border-radius: 8px;
}
textview.focus-preview-text,
textview.focus-preview-text text {
    background-color: transparent;
    color: #f6f5f4;
    font-size: 13px;
}
.focus-text-gutter {
    background-color: rgba(0, 0, 0, 0.20);
    border-right: 1px solid alpha(white, 0.12);
}
.focus-preview-dir {
    padding: 8px 10px;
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
        let tag_chip = rule_body(MOCK_CSS, ".tag-chip");
        assert!(
            tag_chip.contains("alpha(@theme_selected_bg_color, 0.10)"),
            "{tag_chip}"
        );
        assert!(
            tag_chip.contains("alpha(@theme_selected_bg_color, 0.45)"),
            "{tag_chip}"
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
        let tag_exact = rule_body(MOCK_CSS, ".tag-chip-exact");
        assert!(tag_exact.contains("font-weight: bold"), "{tag_exact}");
        assert!(
            tag_exact.contains("alpha(@warning_color, 0.10)"),
            "{tag_exact}"
        );
        assert!(
            tag_exact.contains("2px solid alpha(@warning_color, 0.85)"),
            "{tag_exact}"
        );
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
        assert!(
            pinned.contains("border: 2px solid @theme_selected_bg_color"),
            "{pinned}"
        );
        assert!(
            pinned.contains("alpha(@theme_selected_bg_color, 0.16)"),
            "{pinned}"
        );
        assert!(MOCK_CSS.contains(".stage-pinned:hover"));
        let muted_tag = rule_body(
            MOCK_CSS,
            ".stage-pane.stage-hover-muted .tag-chip:hover",
        );
        assert!(
            muted_tag.contains("alpha(@theme_selected_bg_color, 0.10)"),
            "{muted_tag}"
        );
        let muted_stack = rule_body(
            MOCK_CSS,
            ".stage-pane.stage-hover-muted .stack-chip:hover",
        );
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
        let type_active =
            rule_body(MOCK_CSS, ".side-type-toggle.side-type-active");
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
        assert!(MOCK_CSS.contains(".click-mode-menu-grid"));
        assert!(MOCK_CSS.contains(".click-mode-menu-header"));
        assert!(MOCK_CSS.contains(".side-clear-button"));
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
        let trash_hover = rule_body(
            MOCK_CSS,
            ".side-trash-button.trash-drop-ready:drop(active)",
        );
        assert!(trash_hover.contains("2px solid #e01b24"), "{trash_hover}");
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
            ".trash-mode gridview > child:selected .item-card",
        );
        assert!(trash_card.contains("2px solid #e01b24"), "{trash_card}");
        assert!(trash_card.contains("padding: 9px"), "{trash_card}");
        assert!(
            trash_card.contains("rgba(224, 27, 36, 0.16)"),
            "{trash_card}"
        );
        let trash_row = rule_body(
            MOCK_CSS,
            ".trash-mode columnview > listview > row:selected",
        );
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
        assert!(cb_checked.contains("#e01b24"), "{cb_checked}");
        assert!(cb_checked.contains("#ffffff"), "{cb_checked}");
        assert!(!MOCK_CSS.contains(".trash-rubberband-badge"));
        let rot_replace = rule_body(MOCK_CSS, ".icon-rotate-replace");
        assert!(
            rot_replace.contains("-gtk-icon-transform: rotate(-45deg)"),
            "{rot_replace}"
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
        assert!(preview_icon.contains("#e01b24"), "{preview_icon}");
        let item_card = rule_body(MOCK_CSS, ".item-card");
        assert!(!item_card.contains("margin:"), "{item_card}");
        assert!(item_card.contains("padding: 10px"), "{item_card}");
        let grid_child = rule_body(MOCK_CSS, "gridview > child");
        assert!(grid_child.contains("padding: 0"), "{grid_child}");
        let grid_card = rule_body(MOCK_CSS, "gridview > child box.item-card");
        assert!(grid_card.contains("margin: 10px"), "{grid_card}");
        let grid_cb =
            rule_body(MOCK_CSS, "gridview > child box.trash-checkbox");
        assert!(grid_cb.contains("margin: 0"), "{grid_cb}");
        let card_selected =
            rule_body(MOCK_CSS, "gridview > child:selected .item-card");
        assert!(card_selected.contains("padding: 9px"), "{card_selected}");
        let ro_chip = rule_body(
            MOCK_CSS,
            ".side-preview-readonly .tag-chip,\n\
             .side-preview-readonly .tag-chip-selected,\n\
             .side-preview-readonly .tag-chip-forbidden",
        );
        assert!(ro_chip.contains("opacity: 0.48"), "{ro_chip}");
        assert!(MOCK_CSS.contains("box.focus-card.focus-card-medium"));
        let large_card = rule_body(MOCK_CSS, "box.focus-card.focus-card-large");
        assert!(large_card.contains("margin: 10px 64px"), "{large_card}");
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
        crate::on_gtk_thread(assert_css_parses);
    }
}
