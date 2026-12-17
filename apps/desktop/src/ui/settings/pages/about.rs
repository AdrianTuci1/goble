//! Settings → About: empty except the logo, app name and version.

use super::super::model::{PageBody, PageModel};
use super::super::state::SettingsUiState;

/// Settings → About: empty except the logo, app name and version. The custom
/// body is drawn by `render`, so the page carries no controls or rows.
pub fn page(_state: &SettingsUiState) -> PageModel {
    PageModel::new(Vec::new()).with_body(PageBody::About)
}
