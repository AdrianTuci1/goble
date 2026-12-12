//! Headless previews of the reference decision composer: a command approval
//! with the four decisions, a question with decisions, the two always-allow
//! scopes, the No/free-text state and the Skip footer, dark and light.
//!
//! Usage: cargo run -p goble-app --example decision_composer_preview
//! Output: docs/design/previews/decision-<scenario>-<dark|light>.png

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use goble_ui::elements::{
    command_approval_card, decision_card, AppContext, CommandApprovalState, CommandProposalUi,
    DecisionRequestUi, Element,
};
use goble_ui::theme::Theme;

fn command_proposal(command: &str) -> CommandProposalUi {
    CommandProposalUi::new(
        "preview-command",
        vec![command.to_string()],
        "~/Projects/goble",
    )
}

fn state_for(command: &str) -> CommandApprovalState {
    let mut state = CommandApprovalState::default();
    *state.draft.borrow_mut() = command.to_string();
    *state.caret.borrow_mut() = command.chars().count();
    state
}

fn build_command(app: &AppContext, command: &str, selected: usize) -> Box<dyn Element> {
    let proposal = command_proposal(command);
    let state = state_for(command);
    *state.selection.borrow_mut() = selected;
    command_approval_card(&proposal, &state, None, app)
}

fn render(
    assets: &raster::PreviewAssets,
    app: &AppContext,
    element: &mut Box<dyn Element>,
    width: f32,
    height: f32,
    name: &str,
    theme: &str,
    dir: &Path,
) -> anyhow::Result<()> {
    let path = dir.join(format!("decision-{name}-{theme}.png"));
    raster::render_element_to_png(assets, app, element, width, height, 2.0, None, &path)?;
    println!("wrote {}", path.display());
    Ok(())
}

fn main() -> anyhow::Result<()> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/design/previews")
        .canonicalize()?;
    let assets_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/goble-ui/assets")
        .canonicalize()?;
    let assets = raster::PreviewAssets::load(&assets_dir)?;

    for (theme_label, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };

        // Single command + the reference's four decisions, row 1 selected.
        let mut command = build_command(&app, "echo hello", 0);
        render(
            &assets,
            &app,
            &mut command,
            640.0,
            310.0,
            "command",
            theme_label,
            &dir,
        )?;

        // The conversation scope selected: "always allow 'echo' in this
        // conversation".
        let mut conversation = build_command(&app, "echo hello", 1);
        render(
            &assets,
            &app,
            &mut conversation,
            640.0,
            310.0,
            "scope-conversation",
            theme_label,
            &dir,
        )?;

        // The app-wide scope selected: "always allow 'echo'".
        let mut always = build_command(&app, "echo hello", 2);
        render(
            &assets,
            &app,
            &mut always,
            640.0,
            310.0,
            "scope-always",
            theme_label,
            &dir,
        )?;

        // No opens the follow-up editor and focuses it, with the instruction
        // already typed so the preview shows what Submit will carry.
        let proposal = command_proposal("echo hello");
        let state = state_for("echo hello");
        *state.selection.borrow_mut() = 3;
        *state.editing.borrow_mut() = false;
        *state.follow_up.borrow_mut() = "use printf instead".to_string();
        *state.follow_up_caret.borrow_mut() = "use printf instead".chars().count();
        *state.follow_up_focused.borrow_mut() = true;
        let mut no = command_approval_card(&proposal, &state, None, &app);
        render(
            &assets,
            &app,
            &mut no,
            640.0,
            365.0,
            "no-follow-up",
            theme_label,
            &dir,
        )?;

        // The same component serving a question with decision variants.
        let request = DecisionRequestUi::question(
            "preview-question",
            "Which environment should I deploy to?",
            &["staging".to_string(), "production".to_string()],
        );
        let state = CommandApprovalState::default();
        let mut question = decision_card(&request, &state, None, &app);
        render(
            &assets,
            &app,
            &mut question,
            640.0,
            345.0,
            "question",
            theme_label,
            &dir,
        )?;

        // Skip is the footer's quiet dismiss; this frame puts the pointer on
        // it so the preview shows the control it names.
        let mut skip = build_command(&app, "cargo test -p goble-ui", 0);
        let path = dir.join(format!("decision-skip-{theme_label}.png"));
        raster::render_element_to_png_at(
            &assets,
            &app,
            &mut skip,
            640.0,
            310.0,
            2.0,
            goble_ui::geometry::vec2f(500.0, 383.0),
            None,
            &path,
        )?;
        println!("wrote {}", path.display());
    }
    Ok(())
}
