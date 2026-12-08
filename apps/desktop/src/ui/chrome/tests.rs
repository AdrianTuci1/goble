//! Chrome-local unit tests.
//!
//! The topbar, tab-strip and Overview behaviour is exercised through the real
//! UI builder in `crate::ui::build::tests` (topbar, side_panel and overview
//! suites), which drive the production `build_chrome_row`/`build_side_panel`
//! trees. There are no file-local tests to move here; this module exists so
//! the split keeps one home for any future chrome-only test.
