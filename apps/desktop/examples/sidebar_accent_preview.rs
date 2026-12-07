//! 1457: a close-up of the real sidebar conversation rows, so the done status
//! dot can be inspected at 3×. The default scene uses the live Appearance
//! accent (`#2f71e3`, the same value the Update pill and Teamwork track fill
//! with); the custom scene overrides it with purple (`#8b5cf6`) to prove the
//! dot follows Settings → Appearance instead of the neutral built-in token or
//! the fixed success green.
//!
//! The rows are the shipped `SidebarSessionRow` widgets, not a mock. Two rows
//! are done, one has no status (its elapsed time stays), and one is running
//! (the muted spinner), so the close-up also shows the status slot's contract.
//!
//! Usage: cargo run -p goble-app --example sidebar_accent_preview

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::path::{Path, PathBuf};

use goble_ui::elements::conversation_list_item::{
    SidebarGroupRow, SidebarSessionRow, SIDEBAR_GROUP_GAP,
};
use goble_ui::elements::{
    AppContext, Container, ConversationStatus, CrossAxisAlignment, EdgeInsets, Element, Fill, Flex,
};
use goble_ui::theme::{ColorToken, Theme};
use goble_ui::ColorU;

const WIDTH: f32 = 360.0;
const HEIGHT: f32 = 210.0;
const SCALE: f32 = 3.0;
const OUT_DIR: &str = "docs/design/previews";

fn row(
    id: &str,
    title: &str,
    time: &str,
    status: ConversationStatus,
    phase: f32,
) -> Box<dyn Element> {
    SidebarSessionRow::new(id, title, time)
        .with_status(status)
        .with_phase(phase)
        .with_harness("goble")
        .with_directory("/Users/adrian/Projects/Acme Storefront")
        .finish()
}

fn scene(app: &AppContext) -> Box<dyn Element> {
    let mut rows = Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(SIDEBAR_GROUP_GAP);
    rows = rows.with_child(SidebarGroupRow::new("Acme Storefront", true).finish());
    rows = rows.with_child(row(
        "checkout",
        "Fix checkout totals",
        "8min",
        ConversationStatus::Success,
        0.0,
    ));
    rows = rows.with_child(row(
        "applepay",
        "Apple Pay checkout",
        "3h",
        ConversationStatus::Success,
        0.0,
    ));
    rows = rows.with_child(row(
        "webhook",
        "Replay Stripe webhooks",
        "1d",
        ConversationStatus::Default,
        0.0,
    ));
    rows = rows.with_child(row(
        "retry",
        "Retry webhooks",
        "2h",
        ConversationStatus::Running,
        0.62,
    ));
    Container::new(rows.finish())
        .with_background(Fill::Solid(app.theme.color(ColorToken::Surface)))
        .with_padding(EdgeInsets::uniform(10.0))
        .finish()
}

fn main() -> anyhow::Result<()> {
    let out_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../")
        .join(OUT_DIR);
    std::fs::create_dir_all(&out_dir)?;
    let out_dir = out_dir.canonicalize()?;
    let assets_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/goble-ui/assets")
        .canonicalize()?;
    let assets = raster::PreviewAssets::load(&assets_dir)?;

    for (theme_name, base) in [("dark", Theme::dark()), ("light", Theme::light())] {
        for (variant, accent) in [("default", None), ("custom", Some(ColorU::hex(0x8b5cf6)))] {
            let mut theme = base.clone();
            theme.custom_accent = accent;
            let app = AppContext {
                theme,
                ..AppContext::default()
            };
            let mut element = scene(&app);
            let out = out_dir.join(format!("sidebar-accent-dot-{variant}-{theme_name}.png"));
            raster::render_element_to_png(
                &assets,
                &app,
                &mut element,
                WIDTH,
                HEIGHT,
                SCALE,
                None,
                &out,
            )?;
            println!(
                "sidebar accent · {variant} · {theme_name} · {}",
                out.display()
            );
        }
    }
    Ok(())
}
