mod db_tests;
mod drop_plan_tests;
mod favorites_store_tests;
mod history_store_tests;
mod identicon_tests;
mod pane_layout_tests;
mod query_tests;
mod tags_tests;
mod ui_prefs_tests;

fn temp_home(tag: &str) -> crate::test_support::TempHome {
    crate::test_support::TempHome::new(tag)
}
