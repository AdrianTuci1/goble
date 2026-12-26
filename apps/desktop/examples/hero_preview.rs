//! The final marketing hero shot, rendered from the real `RootView` over a
//! real store and a real git working tree.
//!
//! Nothing here draws a mock shell: the scene only seeds the app's own state
//! (workspaces, conversations, a real transcript, the Review side tab) and
//! rasterizes one frame at the production window size and 2x scale. The four
//! changed files the Review panel shows are the working tree's own `git diff`;
//! the transcript's tool rows and the composer chips are the shipped widgets.
//!
//! Usage: cargo run -p goble-app --example hero_preview
//! Output: docs/design/previews/hero-dark.png and hero-light.png (3200x2000).
//!
//! The fixture is deterministic apart from the relative sidebar timestamps,
//! which are offsets from the run's clock so the rows read like a live app.

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use chrono::{Duration, Utc};
use goble_app::root_view::RootView;
use goble_app::state::{PaneKind, SideTabKind, UiState};
use goble_app::ui::{Pane, Space};
use goble_core::harness::ToolCallStatus;
use goble_core::llm::TokenUsage;
use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::color::ColorU;
use goble_ui::elements::{AppContext, Element, LayoutContext, PaintContext, SizeConstraint};
use goble_ui::geometry::Vector2F;
use goble_ui::render::{RenderCommand, Renderer};
use goble_ui::theme::Theme;
use goble_ui::{
    vec2f, ChatFragment, ChatMessage, ChatRole, ConversationEntry, ConversationStatus, ToolCall,
};

const WIDTH: f32 = 1600.0;
const HEIGHT: f32 = 1000.0;
const SCALE: f32 = 2.0;
const SIDEBAR_WIDTH: f32 = 264.0;
const SIDE_SPLIT_RATIO: f32 = 0.48;
const OUT_DIR: &str = "docs/design/previews";
const CHECKOUT_ID: &str = "acme-checkout";

fn window() -> Vector2F {
    vec2f(WIDTH, HEIGHT)
}

fn stamp(minutes: i64) -> String {
    (Utc::now() - Duration::minutes(minutes)).to_rfc3339()
}

fn git(dir: &Path, args: &[&str]) {
    let output = Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .expect("git runs");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn write(root: &Path, relative: &str, body: &str) {
    let path = root.join(relative);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("fixture directory");
    }
    std::fs::write(path, body).expect("fixture file");
}

/// The Acme Storefront checkout fixture. The first commit is the baseline; the
/// files written after it are the four real changes the Review panel reads.
fn seed_storefront(root: &Path) -> anyhow::Result<()> {
    write(
        root,
        "package.json",
        "{\n  \"name\": \"acme-storefront\",\n  \"private\": true,\n  \"scripts\": {\n    \"test\": \"vitest run\"\n  }\n}\n",
    );
    write(
        root,
        "README.md",
        "# Acme Storefront\n\nNext.js storefront for the Acme demo catalog.\nCheckout and Stripe webhooks live under `src/`.\n",
    );
    write(
        root,
        "src/money.ts",
        "export class Money {\n  constructor(public readonly cents: number) {}\n\n  static fromCents(cents: number): Money {\n    return new Money(cents);\n  }\n\n  get amount(): string {\n    return (this.cents / 100).toFixed(2);\n  }\n}\n",
    );
    write(
        root,
        "src/db.ts",
        "export interface Database {\n  insert(table: string, row: Record<string, unknown>): Promise<void>;\n  insertIfAbsent(\n    table: string,\n    key: Record<string, unknown>,\n    row: Record<string, unknown>,\n  ): Promise<void>;\n}\n",
    );
    write(
        root,
        "src/stripe.ts",
        "export type StripeEvent = {\n  id: string;\n  type: string;\n  endpoint: string;\n  payload: unknown;\n};\n",
    );
    write(
        root,
        "src/checkout/tax.ts",
        "const RATES: Record<string, number> = { CA: 0.08, NY: 0.08875, OR: 0 };\n\nexport function taxFor(amountCents: number, region: string): number {\n  return amountCents * (RATES[region] ?? 0);\n}\n",
    );
    write(
        root,
        "src/checkout/order-totals.ts",
        "import { Money } from \"../money\";\nimport { taxFor } from \"./tax\";\n\nexport type LineItem = { sku: string; price: number; quantity: number };\n\nexport function subtotal(items: LineItem[]): number {\n  return items.reduce((sum, item) => sum + item.price * item.quantity, 0);\n}\n\nexport function orderTotal(items: LineItem[], discountCents: number, region: string): Money {\n  const base = subtotal(items);\n  const taxable = base - discountCents;\n  const tax = taxFor(taxable, region);\n  return new Money(taxable + tax);\n}\n",
    );
    write(
        root,
        "src/checkout/totals.test.ts",
        "import { describe, expect, it } from \"vitest\";\nimport { orderTotal } from \"./order-totals\";\n\nconst shirt = { sku: \"ACME-TEE\", price: 2400, quantity: 1 };\n\ndescribe(\"orderTotal\", () => {\n  it(\"adds tax to the discounted subtotal\", () => {\n    expect(orderTotal([shirt], 0, \"CA\").cents).toBe(2592);\n  });\n\n  it(\"applies tax after the discount\", () => {\n    expect(orderTotal([shirt], 400, \"CA\").cents).toBe(2160);\n  });\n});\n",
    );
    write(
        root,
        "src/webhooks/ledger.ts",
        "import { Money } from \"../money\";\nimport type { Database } from \"../db\";\n\nexport type RefundCredit = {\n  orderId: string;\n  amount: Money;\n  reason: string;\n};\n\nexport async function creditRefund(db: Database, credit: RefundCredit): Promise<void> {\n  await db.insert(\"refunds\", {\n    order_id: credit.orderId,\n    amount: credit.amount.cents,\n    reason: credit.reason,\n  });\n}\n",
    );
    write(
        root,
        "src/webhooks/retry.ts",
        "import type { StripeEvent } from \"../stripe\";\n\nasync function post(event: StripeEvent): Promise<boolean> {\n  const response = await fetch(event.endpoint, {\n    method: \"POST\",\n    body: JSON.stringify(event.payload),\n  });\n  return response.ok;\n}\n\nexport async function deliver(event: StripeEvent): Promise<void> {\n  for (let attempt = 0; attempt < 3; attempt += 1) {\n    const ok = await post(event);\n    if (ok) return;\n  }\n  throw new Error(`webhook ${event.id} failed`);\n}\n",
    );

    git(root, &["init", "-q"]);
    git(root, &["config", "user.email", "preview@acme.test"]);
    git(root, &["config", "user.name", "Acme Storefront"]);
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", "Baseline checkout totals"]);
    git(root, &["checkout", "-qb", "fix/checkout-totals"]);

    write(
        root,
        "src/checkout/order-totals.ts",
        "import { Money } from \"../money\";\nimport { taxFor } from \"./tax\";\n\nexport type LineItem = { sku: string; price: number; quantity: number };\n\nexport function subtotal(items: LineItem[]): number {\n  return items.reduce((sum, item) => sum + item.price * item.quantity, 0);\n}\n\nexport function orderTotal(\n  items: LineItem[],\n  discountCents: number,\n  region: string,\n): Money {\n  const base = subtotal(items);\n  const taxable = Math.max(0, base - discountCents);\n  const tax = taxFor(taxable, region);\n  const total = taxable + tax;\n  return Money.fromCents(Math.round(total));\n}\n",
    );
    write(
        root,
        "src/checkout/totals.test.ts",
        "import { describe, expect, it } from \"vitest\";\nimport { orderTotal } from \"./order-totals\";\n\nconst shirt = { sku: \"ACME-TEE\", price: 2400, quantity: 1 };\n\ndescribe(\"orderTotal\", () => {\n  it(\"adds tax to the discounted subtotal\", () => {\n    expect(orderTotal([shirt], 0, \"CA\").cents).toBe(2592);\n  });\n\n  it(\"applies tax after the discount\", () => {\n    expect(orderTotal([shirt], 400, \"CA\").cents).toBe(2160);\n  });\n\n  it(\"does not go negative when a refund exceeds the subtotal\", () => {\n    expect(orderTotal([shirt], 3000, \"CA\").cents).toBe(0);\n  });\n\n  it(\"rounds tax to the nearest cent\", () => {\n    const lamp = { sku: \"ACME-LAMP\", price: 1000, quantity: 1 };\n    expect(orderTotal([lamp], 0, \"NY\").cents).toBe(1089);\n  });\n});\n",
    );
    write(
        root,
        "src/webhooks/ledger.ts",
        "import { Money } from \"../money\";\nimport type { Database } from \"../db\";\n\nexport type RefundCredit = {\n  orderId: string;\n  amount: Money;\n  reason: string;\n};\n\nexport async function creditRefund(db: Database, credit: RefundCredit): Promise<void> {\n  await db.insertIfAbsent(\n    \"refunds\",\n    { order_id: credit.orderId, reason: credit.reason },\n    {\n      order_id: credit.orderId,\n      amount: credit.amount.cents,\n      reason: credit.reason,\n    },\n  );\n}\n",
    );
    write(
        root,
        "src/webhooks/retry.ts",
        "import type { StripeEvent } from \"../stripe\";\n\nconst MAX_ATTEMPTS = 6;\nconst BASE_DELAY_MS = 250;\n\nasync function post(event: StripeEvent, key: string): Promise<boolean> {\n  const response = await fetch(event.endpoint, {\n    method: \"POST\",\n    headers: { \"Idempotency-Key\": key },\n    body: JSON.stringify(event.payload),\n  });\n  return response.ok;\n}\n\nfunction sleep(ms: number): Promise<void> {\n  return new Promise((resolve) => setTimeout(resolve, ms));\n}\n\nexport async function deliver(event: StripeEvent): Promise<void> {\n  const key = `${event.type}:${event.id}`;\n  for (let attempt = 0; attempt < MAX_ATTEMPTS; attempt += 1) {\n    const ok = await post(event, key);\n    if (ok) return;\n    const backoff = BASE_DELAY_MS * 2 ** attempt;\n    await sleep(Math.min(30_000, backoff));\n  }\n  throw new Error(`webhook ${key} failed after ${MAX_ATTEMPTS} attempts`);\n}\n",
    );
    git(root, &["add", "src/checkout/order-totals.ts"]);
    Ok(())
}

fn messages() -> Vec<ChatMessage> {
    let user = ChatMessage::new(
        ChatRole::User,
        vec![ChatFragment::text(
            "Checkout totals come out a cent off after a partial refund, and Stripe replays keep double-crediting the refund ledger. Can you fix both before the 4pm release? Repro: order acme-10482 with a $12 partial refund.",
        )],
    );
    let edit = ToolCall {
        id: "call-edit-totals".to_string(),
        name: "edit_file".to_string(),
        arguments: r#"{"path":"src/checkout/order-totals.ts"}"#.to_string(),
        status: ToolCallStatus::Finished,
        result: Some("Applied 2 hunks".to_string()),
        diff: Some(
            "--- a/src/checkout/order-totals.ts\n+++ b/src/checkout/order-totals.ts\n@@ -12,7 +12,10 @@ export function orderTotal(\n   const base = subtotal(items);\n-  const taxable = base - discountCents;\n+  const taxable = Math.max(0, base - discountCents);\n   const tax = taxFor(taxable, region);\n-  return new Money(taxable + tax);\n+  const total = taxable + tax;\n+  return Money.fromCents(Math.round(total));\n }\n"
                .to_string(),
        ),
        auto_approved_sensitive: false,
    };
    let test = ToolCall {
        id: "call-test-checkout".to_string(),
        name: "run_command".to_string(),
        arguments: r#"{"command":"pnpm vitest run src/checkout src/webhooks"}"#.to_string(),
        status: ToolCallStatus::Running,
        result: None,
        diff: None,
        auto_approved_sensitive: false,
    };
    let now = Utc::now();
    let assistant = ChatMessage::from_markdown(
        ChatRole::Assistant,
        "The cent drift is in `orderTotal`: we tax the discounted subtotal but round after adding tax, so a partial refund can land half a cent off. The replay path then calls `creditRefund` twice for the same event.\n\n```\nconst taxable = Math.max(0, base - discountCents);\nconst total = taxable + taxFor(taxable, region);\nreturn Money.fromCents(Math.round(total));\n```\n\nBoth fixes are in: totals now use integer cents, and the refund insert is idempotent on `order_id + reason`. Webhook retries also back off from 250ms to 30s with jitter. The checkout and webhook suites are running now — Review has the four changed files.",
    )
    .with_tool_calls(vec![edit, test])
    .with_work_run(
        "Fix refund totals and replay-safe refund credits",
        Some((now - Duration::minutes(4)).to_rfc3339()),
        None,
    );
    vec![user, assistant]
}

fn conversations(acme: &str, orbit: &str, atlas: &str) -> Vec<ConversationEntry> {
    let entry = |id: &str,
                 name: &str,
                 last: &str,
                 timestamp: &str,
                 folder: &str,
                 directory: &str,
                 minutes: i64,
                 status: ConversationStatus|
     -> ConversationEntry {
        ConversationEntry::new(id, name, last, timestamp)
            .with_folder(folder)
            .with_directory(directory)
            .with_updated_at(stamp(minutes))
            .with_status(status)
            .with_harness("goble")
    };

    vec![
        entry(
            CHECKOUT_ID,
            "Fix checkout totals",
            "Both fixes are in; the suites are running.",
            "8min",
            "Acme Storefront",
            acme,
            8,
            ConversationStatus::Running,
        ),
        entry(
            "acme-applepay",
            "Apple Pay checkout",
            "Wallet sheet is wired and tested.",
            "3h",
            "Acme Storefront",
            acme,
            3 * 60,
            ConversationStatus::Success,
        ),
        entry(
            "acme-webhook-replay",
            "Replay Stripe webhooks",
            "Backoff plan is ready to review.",
            "1d",
            "Acme Storefront",
            acme,
            24 * 60,
            ConversationStatus::Default,
        ),
        entry(
            "orbit-retries",
            "Retry webhooks",
            "Added jittered backoff to the dispatcher.",
            "2h",
            "Orbit API",
            orbit,
            2 * 60,
            ConversationStatus::Success,
        ),
        entry(
            "orbit-rate-limit",
            "Rate-limit bursts",
            "The token bucket is in staging.",
            "5h",
            "Orbit API",
            orbit,
            5 * 60,
            ConversationStatus::Default,
        ),
        entry(
            "orbit-keys",
            "Rotate signing keys",
            "Dual-read window closes on Friday.",
            "2d",
            "Orbit API",
            orbit,
            2 * 24 * 60,
            ConversationStatus::Default,
        ),
        entry(
            "atlas-offline",
            "Offline cart sync",
            "Queue survives a cold launch now.",
            "1d",
            "Atlas Mobile",
            atlas,
            24 * 60,
            ConversationStatus::Default,
        ),
        entry(
            "atlas-sheet",
            "Fix sheet detents",
            "Pinned the detents to the safe area.",
            "3d",
            "Atlas Mobile",
            atlas,
            3 * 24 * 60,
            ConversationStatus::Default,
        ),
        entry(
            "atlas-search",
            "Debounce search",
            "Search no longer refetches every frame.",
            "5d",
            "Atlas Mobile",
            atlas,
            5 * 24 * 60,
            ConversationStatus::Default,
        ),
        // A no-project conversation sits in the loose "Conversations" group;
        // its row starts flush because it has no project mark to align under.
        entry(
            "loose-release-notes",
            "Tidy release notes",
            "Pulled the changelog into shape.",
            "6d",
            "Conversations",
            "",
            6 * 24 * 60,
            ConversationStatus::Default,
        ),
    ]
}

fn seed(state: &mut UiState, acme: &str, orbit: &str, atlas: &str, totals: &str) {
    state.show_workspace_choice = false;
    state.show_llm_key_banner = false;
    state.show_onboarding_tip = false;
    state.settings_overlay_open = false;
    state.crons_open = false;
    state.spotlight.open = false;
    state.sidebar_visible = true;
    state.sidebar_width = SIDEBAR_WIDTH;
    *state.sidebar_flat_list.borrow_mut() = false;
    state.collapsed_sections.clear();
    state.right_sidebar_open = true;
    state.side_panel_maximized = false;
    state.side_panel_anim = None;
    state.side_split_ratio = SIDE_SPLIT_RATIO;
    state.side_split_dragging = false;
    state.side_rail_open = false;

    state.add_workspace(acme, None);
    state.add_workspace(orbit, None);
    state.add_workspace(atlas, None);

    let pane = state.active_pane_id;
    state.spaces = vec![Space::unnamed(Pane::Leaf {
        id: pane,
        kind: PaneKind::Chat,
    })];
    state.active_space = 0;
    state.active_pane_id = pane;
    state.conversations = conversations(acme, orbit, atlas);
    // The statuses are re-derived from the pane runtime each frame; a
    // conversation with no live pane reports Success only while unread. Mark
    // almost every row read so the hero reads like a working history: two
    // finished conversations carry the accent dot, the live checkout carries
    // the spinner, and every other row keeps its elapsed time.
    let unread = ["acme-applepay", "orbit-retries"];
    state.read_conversations = state
        .conversations
        .iter()
        .filter(|entry| !unread.contains(&entry.id.as_str()))
        .map(|entry| entry.id.clone())
        .collect();
    state.selected_id = Some(CHECKOUT_ID.to_string());

    state.pane_sessions.entry(pane).or_default().conversation_id = CHECKOUT_ID.to_string();
    state.pane_sessions.get_mut(&pane).unwrap().path = acme.to_string();
    state.set_active_pane_path(acme.to_string());
    state.composer_branch = "fix/checkout-totals".to_string();

    let messages = messages();
    state.chat_messages = messages.clone().into();
    let runtime = state.pane_runtime.entry(pane).or_default();
    runtime.messages = messages.into();
    runtime.busy = true;
    // 1460: freeze the sweep mid-sweep in the still frame. The clock drives
    // the phase in the live app; a fixture has to seed the observation so the
    // captured hero shows the highlight on the header's letters, not phase 0
    // (whose windows sit left of the text and look like no shimmer at all).
    let started_at = std::time::Instant::now() - std::time::Duration::from_millis(180);
    runtime.work_started_at = Some(started_at);
    runtime.turn_started_at = Some(started_at);
    runtime.in_flight_tools.insert(
        "call-test-checkout".to_string(),
        ToolCall {
            id: "call-test-checkout".to_string(),
            name: "run_command".to_string(),
            arguments: r#"{"command":"pnpm vitest run src/checkout src/webhooks"}"#.to_string(),
            status: ToolCallStatus::Running,
            result: None,
            diff: None,
            auto_approved_sensitive: false,
        },
    );
    state.conversation_usage.insert(
        CHECKOUT_ID.to_string(),
        TokenUsage {
            input: 18_240,
            cached: Some(12_288),
            output: 1_204,
        },
    );

    state.ensure_pane_controls();
    let controls = state.pane_controls_mut(pane);
    controls.model = "Claude Sonnet 4.5".to_string();
    controls.branch = "fix/checkout-totals".to_string();
    controls.thinking = "high".to_string();
    *controls.diff_sidebar.borrow_mut() = true;

    // The right panel is the Review tab for this conversation's repository,
    // with the open file beside it as the second tab.
    state.side_review = Some((pane, acme.to_string()));
    state.side_tabs = vec![SideTabKind::Review, SideTabKind::FileTab];
    state.active_side_tab = 0;
    state.side_file_tab = Some(totals.to_string());
    state.side_file = Some(totals.to_string());
    state.select_diff_file(pane, Some("src/checkout/order-totals.ts".to_string()));
    state.toggle_diff_wrap(pane);
    // The selected conversation's own tab title, derived by the app from the
    // conversation subject, not a hand-written label.
    state.refresh_space_labels();
}

fn paint_frame(
    app: &AppContext,
    root: &mut Box<dyn Element>,
    size: Vector2F,
    cursor: Option<Vector2F>,
) -> Vec<RenderCommand> {
    let _ = root.layout(
        SizeConstraint::loose(size),
        &mut LayoutContext::default(),
        app,
    );
    let mut ctx = PaintContext::new(Renderer::new());
    if let Some(cursor) = cursor {
        ctx.cursor_position = cursor;
        ctx.cursor_inside = true;
    }
    root.paint(Vector2F::zero(), &mut ctx, app);
    ctx.renderer
        .take()
        .map(|renderer| renderer.commands().to_vec())
        .unwrap_or_default()
}

fn render(
    assets: &raster::PreviewAssets,
    desktop: &Arc<DesktopState>,
    acme: &str,
    orbit: &str,
    atlas: &str,
    totals: &str,
    theme_name: &str,
    theme: Theme,
    out: &Path,
) -> anyhow::Result<()> {
    let size = window();
    let app = AppContext {
        theme,
        ..AppContext::default()
    };
    app.set_window_size(size);
    let view = RootView::new(&app, desktop, None);
    let state = view.state_rc();
    seed(&mut state.borrow_mut(), acme, orbit, atlas, totals);

    let mut root: Box<dyn Element> = Box::new(view);
    // The shell records measured pane bounds on one frame and paints with them
    // on the next. Three passes are what the real window settles in.
    let _ = paint_frame(&app, &mut root, size, None);
    let _ = paint_frame(&app, &mut root, size, None);
    // Review diff syntax colouring lands from the highlighter worker after the
    // first frames (the idle window keeps painting until it arrives). Wait for
    // the changed webhook file's function token before capturing.
    const FUNCTION: ColorU = ColorU::new(0x7a, 0xa2, 0xf7, 0xff);
    let start = std::time::Instant::now();
    let commands = loop {
        let commands = paint_frame(&app, &mut root, size, None);
        let coloured = commands.iter().any(|command| {
            matches!(command, RenderCommand::DrawText { text, color, .. }
                if text == "orderTotal" && *color == FUNCTION)
        });
        if coloured {
            break commands;
        }
        assert!(
            start.elapsed() < std::time::Duration::from_secs(10),
            "the review highlighter never coloured the hero diff"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    };
    raster::rasterize_to_png(assets, &app, &commands, size, SCALE, None, out)?;
    save_running_command_closeup(&commands, out, theme_name)?;
    println!("hero · {theme_name} · {}", out.display());
    Ok(())
}

/// 1462: crop the hero's live compact-chain header out of the finished 2×
/// frame, so the glyph sweep can be inspected at 100% without hunting for it
/// in the full-window shot. The crop is located from the header's own draw
/// command, not a guessed pixel box.
fn save_running_command_closeup(
    commands: &[RenderCommand],
    hero: &Path,
    theme_name: &str,
) -> anyhow::Result<()> {
    let Some(origin) = commands.iter().find_map(|command| match command {
        RenderCommand::DrawText { origin, text, .. } if text.starts_with("Running tests") => {
            Some(*origin)
        }
        _ => None,
    }) else {
        return Ok(());
    };
    let image = image::open(hero)?.to_rgba8();
    let x0 = ((origin.x - 10.0) * SCALE).max(0.0) as u32;
    let y0 = ((origin.y - 8.0) * SCALE).max(0.0) as u32;
    let x1 = (((origin.x + 250.0) * SCALE) as u32).min(image.width());
    let y1 = (((origin.y + 34.0) * SCALE) as u32).min(image.height());
    if x1 <= x0 || y1 <= y0 {
        return Ok(());
    }
    let closeup = image::imageops::crop_imm(&image, x0, y0, x1 - x0, y1 - y0).to_image();
    let out = hero.with_file_name(format!("hero-running-shimmer-{theme_name}.png"));
    closeup.save(&out)?;
    Ok(())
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

    let work = tempfile::tempdir()?;
    let acme = work.path().join("Acme Storefront");
    let orbit = work.path().join("Orbit API");
    let atlas = work.path().join("Atlas Mobile");
    for project in [&acme, &orbit, &atlas] {
        std::fs::create_dir_all(project)?;
    }
    seed_storefront(&acme)?;
    write(
        &orbit,
        "README.md",
        "# Orbit API\n\nEvent-driven billing and webhook delivery.\n",
    );
    write(
        &atlas,
        "README.md",
        "# Atlas Mobile\n\nThe Acme companion app for iOS and Android.\n",
    );

    let totals = acme.join("src/checkout/order-totals.ts");
    let totals = totals.to_string_lossy().to_string();
    let acme = acme.to_string_lossy().to_string();
    let orbit = orbit.to_string_lossy().to_string();
    let atlas = atlas.to_string_lossy().to_string();

    let store = tempfile::tempdir()?;
    let desktop = Arc::new(DesktopState::new(
        Store::open_in_memory()?,
        ThreadStore::new(store.path())?,
    ));

    for (theme_name, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        render(
            &assets,
            &desktop,
            &acme,
            &orbit,
            &atlas,
            &totals,
            theme_name,
            theme,
            &out_dir.join(format!("hero-{theme_name}.png")),
        )?;
    }
    Ok(())
}
