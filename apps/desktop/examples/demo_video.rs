//! Headless 24-second product demo generated from the REAL app tree.
//!
//! This example never records a screen and never runs on macOS capture: it
//! mounts `RootView` on an in-memory store over a real temporary git working
//! tree, seeds the app's own state (workspaces, conversations, a live agent
//! turn, a real Review side tab), and rasterizes one state snapshot per frame
//! through the same CPU preview rasterizer the design previews use.
//!
//! The frames are written to a temp directory at 1600x1000, then encoded by
//! `scripts/render-demo-video.sh` with ffmpeg (`libx264`, `yuv420p`,
//! `+faststart`). A visible pointer and click pulse are composited onto each
//! rasterized frame; the pointer only drives hover, while the timeline mutates
//! the app state exactly as the real actions would.
//!
//! Usage:
//!   cargo run -p goble-app --example demo_video -- --frames /tmp/goble-demo/frames
//!   cargo run -p goble-app --example demo_video -- --stills /tmp/goble-demo/stills
//!
//! The poster is copied from the frame at [`POSTER_TIME`]. No repo dependency
//! is added: `fontdue`, `resvg`, `image`, `tempfile` and `anyhow` are already
//! the preview examples' dev-dependencies.

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{Duration as ChronoDuration, Utc};
use goble_app::root_view::RootView;
use goble_app::state::{PaneKind, SidePanelAnimation, SideTabKind, UiState};
use goble_app::ui::{Pane, Space};
use goble_core::harness::ToolCallStatus;
use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::elements::chat_content::{PlanStepStatus, ToolDisplayMode};
use goble_ui::elements::{AppContext, Element, LayoutContext, PaintContext, SizeConstraint};
use goble_ui::geometry::{vec2f, Vector2F};
use goble_ui::render::{RenderCommand, Renderer};
use goble_ui::theme::Theme;
use goble_ui::{ChatMessage, ChatRole, ConversationEntry, ConversationStatus, ToolCall};

const WIDTH: f32 = 1600.0;
const HEIGHT: f32 = 1000.0;
const FPS: u32 = 30;
const DURATION_SECS: f32 = 24.0;
const FRAME_COUNT: u32 = (FPS as f32 * DURATION_SECS) as u32;
const SIDEBAR_WIDTH: f32 = 264.0;
const SIDE_SPLIT_RATIO: f32 = 0.54;
const OUT_DIR: &str = "/tmp/goble-demo";
const POSTER_TIME: f32 = 18.2;

const APPLE_ID: &str = "acme-applepay";
const CHECKOUT_ID: &str = "acme-checkout";
const PANE_ID: u64 = 7;

const PROMPT: &str =
    "Add a regression test for the refund rounding edge case, then run the checkout suite.";

const FOLLOWUP_ANSWER: &str = "Added the regression test in `src/checkout/refund.test.ts`.\n\nIt covers a refund larger than the subtotal and asserts the total clamps to zero instead of going negative. `orderTotal` already rounds to integer cents, so the test locks in the corrected behaviour.\n\nThe checkout and webhook suites are green.";

const STILL_TIMES: [f32; 8] = [1.2, 7.8, 11.2, 15.35, 17.4, 18.2, 19.6, 22.5];

// ---------------------------------------------------------------------------
// Fixture paths and a real working tree
// ---------------------------------------------------------------------------

fn window() -> Vector2F {
    vec2f(WIDTH, HEIGHT)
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

/// The checkout fixture: a baseline commit, then the working-tree changes the
/// Review panel reads as the agent's turn. These are real `git diff` rows, not
/// hand-drawn diff cards.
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
        "src/checkout/apple-pay.ts",
        "import { Money } from \"../money\";\n\nexport type WalletCapability = {\n  canPay: boolean;\n  merchantId: string;\n};\n\nexport function walletTotal(total: Money): string {\n  return total.amount;\n}\n",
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

/// The file the follow-up turn writes. It becomes an untracked change in the
/// same real working tree, so the Review rail and the diff body read it as a
/// genuine addition when the panel opens.
fn write_refund_test(root: &Path) {
    write(
        root,
        "src/checkout/refund.test.ts",
        "import { describe, expect, it } from \"vitest\";\nimport { orderTotal } from \"./order-totals\";\n\nconst shirt = { sku: \"ACME-TEE\", price: 2400, quantity: 1 };\n\ndescribe(\"orderTotal with a large refund\", () => {\n  it(\"clamps the taxable subtotal to zero\", () => {\n    expect(orderTotal([shirt], 3000, \"CA\").cents).toBe(0);\n  });\n\n  it(\"keeps the total at zero for an empty cart\", () => {\n    expect(orderTotal([], 500, \"NY\").cents).toBe(0);\n  });\n\n  it(\"rounds the taxed total to integer cents\", () => {\n    const lamp = { sku: \"ACME-LAMP\", price: 1000, quantity: 1 };\n    expect(orderTotal([lamp], 0, \"NY\").cents).toBe(1089);\n  });\n});\n",
    );
}

// ---------------------------------------------------------------------------
// Conversations and transcript snapshots
// ---------------------------------------------------------------------------

fn stamp(minutes: i64) -> String {
    (Utc::now() - ChronoDuration::minutes(minutes)).to_rfc3339()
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
            "The regression test is running; Review has the changes.",
            "now",
            "Acme Storefront",
            acme,
            0,
            ConversationStatus::Running,
        ),
        entry(
            APPLE_ID,
            "Apple Pay checkout",
            "Wallet sheet is wired and tested.",
            "2h",
            "Acme Storefront",
            acme,
            2 * 60,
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
            "3h",
            "Orbit API",
            orbit,
            3 * 60,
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

fn apple_pay_messages() -> Vec<ChatMessage> {
    let now = Utc::now();
    let user = ChatMessage::from_markdown(
        ChatRole::User,
        "Add the Apple Pay sheet to checkout and only show the wallet button when the device can pay.",
    );
    let read = ToolCall {
        id: "call-read-wallet".to_string(),
        name: "read_file".to_string(),
        arguments: r#"{"path":"src/checkout/apple-pay.ts"}"#.to_string(),
        status: ToolCallStatus::Finished,
        result: Some("Read 18 lines".to_string()),
        diff: None,
        auto_approved_sensitive: false,
    };
    let edit = ToolCall {
        id: "call-edit-wallet".to_string(),
        name: "edit_file".to_string(),
        arguments: r#"{"path":"src/checkout/apple-pay.ts"}"#.to_string(),
        status: ToolCallStatus::Finished,
        result: Some("Applied 2 hunks".to_string()),
        diff: Some(
            "--- a/src/checkout/apple-pay.ts\n+++ b/src/checkout/apple-pay.ts\n@@ -1,7 +1,19 @@\n import { Money } from \"../money\";\n \n export type WalletCapability = {\n   canPay: boolean;\n   merchantId: string;\n };\n+\n+export function walletButtonVisible(capability: WalletCapability): boolean {\n+  return capability.canPay && capability.merchantId.length > 0;\n+}\n+\n+export function walletAmount(total: Money): string {\n+  return total.amount;\n+}\n \n export function walletTotal(total: Money): string {\n   return total.amount;\n }\n"
                .to_string(),
        ),
        auto_approved_sensitive: false,
    };
    let test = ToolCall {
        id: "call-test-wallet".to_string(),
        name: "run_command".to_string(),
        arguments: r#"{"command":"pnpm vitest run src/checkout/apple-pay"}"#.to_string(),
        status: ToolCallStatus::Finished,
        result: Some("3 passed (3)".to_string()),
        diff: None,
        auto_approved_sensitive: false,
    };
    let assistant = ChatMessage::from_markdown(
        ChatRole::Assistant,
        "The Apple Pay sheet is wired into the checkout flow. The wallet button now renders only when `canPay` is true and the merchant id is present, and the amount comes from the same integer-cent total the rest of checkout uses.\n\nThe wallet tests pass, so the button and sheet stay hidden on unsupported devices and show the correct amount on supported ones.",
    )
    .with_tool_calls(vec![read, edit, test])
    .with_work_run(
        "Wire the Apple Pay sheet and gate the wallet button",
        Some((now - ChronoDuration::seconds(24)).to_rfc3339()),
        Some((now - ChronoDuration::seconds(6)).to_rfc3339()),
    )
    .with_revision(1);
    vec![user, assistant]
}

fn plan_json(steps: &[(&str, PlanStepStatus)]) -> String {
    let rows: Vec<serde_json::Value> = steps
        .iter()
        .map(|(step, status)| {
            serde_json::json!({
                "step": step,
                "status": match status {
                    PlanStepStatus::Done => "completed",
                    PlanStepStatus::InProgress => "in_progress",
                    PlanStepStatus::Pending => "pending",
                },
            })
        })
        .collect();
    serde_json::json!({
        "explanation": "Add a regression test and run the checkout suite",
        "plan": rows,
    })
    .to_string()
}

fn base_checkout_messages(started: String, running: bool) -> Vec<ChatMessage> {
    let user = ChatMessage::from_markdown(
        ChatRole::User,
        "Checkout totals come out a cent off after a partial refund, and Stripe replays keep double-crediting the refund ledger. Can you fix both before the 4pm release? Repro: order acme-10482 with a $12 partial refund.",
    );
    let plan = ToolCall {
        id: "call-plan-checkout".to_string(),
        name: "update_plan".to_string(),
        arguments: plan_json(&[
            ("Trace the rounding path", PlanStepStatus::Done),
            ("Fix refund totals", PlanStepStatus::Done),
            ("Make refund credits idempotent", PlanStepStatus::Done),
            (
                "Run checkout and webhook suites",
                PlanStepStatus::InProgress,
            ),
        ]),
        status: ToolCallStatus::Finished,
        result: None,
        diff: None,
        auto_approved_sensitive: false,
    };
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
        status: if running {
            ToolCallStatus::Running
        } else {
            ToolCallStatus::Finished
        },
        result: running.then_some("Running checkout and webhook suites".to_string()),
        diff: None,
        auto_approved_sensitive: false,
    };
    let finished = if running {
        None
    } else {
        // The prior turn ran for 1m 12s; keep the label honest without tying it
        // to the generator's wall clock (generation takes minutes).
        Some(
            (chrono::DateTime::parse_from_rfc3339(&started)
                .map(|time| time.with_timezone(&Utc) + ChronoDuration::seconds(72))
                .unwrap_or_else(|_| Utc::now()))
            .to_rfc3339(),
        )
    };
    let closing = if running {
        "The checkout and webhook suites are running now — Review has the changed files."
    } else {
        "The checkout and webhook suites ran green — Review has the changed files."
    };
    let assistant = ChatMessage::from_markdown(
        ChatRole::Assistant,
        format!(
            "The cent drift is in `orderTotal`: we tax the discounted subtotal but round after adding tax, so a partial refund can land half a cent off. The replay path then calls `creditRefund` twice for the same event.\n\n```\nconst taxable = Math.max(0, base - discountCents);\nconst total = taxable + taxFor(taxable, region);\nreturn Money.fromCents(Math.round(total));\n```\n\nBoth fixes are in: totals now use integer cents, and the refund insert is idempotent on order_id + reason. Webhook retries also back off from 250ms to 30s with jitter. {closing}"
        ),
    )
    .with_tool_calls(vec![plan, edit, test])
    .with_work_run(
        "Fix refund totals and replay-safe refund credits",
        Some(started),
        finished,
    )
    .with_revision(if running { 2 } else { 3 });
    vec![user, assistant]
}

fn followup_messages(
    t: f32,
    step_statuses: [PlanStepStatus; 4],
    read_done: bool,
    edit_done: bool,
    run_done: bool,
    reveal: usize,
    started: String,
    finished: Option<String>,
    revision: u64,
) -> Vec<ChatMessage> {
    let user = ChatMessage::from_markdown(ChatRole::User, PROMPT);
    let plan = ToolCall {
        id: "call-plan-followup".to_string(),
        name: "update_plan".to_string(),
        arguments: plan_json(&[
            ("Add a failing rounding test", step_statuses[0]),
            ("Verify the total clamps to zero", step_statuses[1]),
            ("Run checkout and webhook suites", step_statuses[2]),
            ("Report the result", step_statuses[3]),
        ]),
        status: if step_statuses.iter().all(|status| status.is_done()) {
            ToolCallStatus::Finished
        } else {
            ToolCallStatus::Running
        },
        result: None,
        diff: None,
        auto_approved_sensitive: false,
    };
    let read = ToolCall {
        id: "call-read-refund".to_string(),
        name: "read_file".to_string(),
        arguments: r#"{"path":"src/checkout/order-totals.ts"}"#.to_string(),
        status: if read_done {
            ToolCallStatus::Finished
        } else {
            ToolCallStatus::Running
        },
        result: read_done.then_some("Read 28 lines".to_string()),
        diff: None,
        auto_approved_sensitive: false,
    };
    let edit = ToolCall {
        id: "call-edit-refund".to_string(),
        name: "edit_file".to_string(),
        arguments: r#"{"path":"src/checkout/refund.test.ts"}"#.to_string(),
        status: if edit_done {
            ToolCallStatus::Finished
        } else if t >= 12.0 {
            ToolCallStatus::Running
        } else {
            ToolCallStatus::Pending
        },
        result: edit_done.then_some("Created 22 lines".to_string()),
        diff: Some(
            "--- /dev/null\n+++ b/src/checkout/refund.test.ts\n@@ -0,0 +1,20 @@\n+import { describe, expect, it } from \"vitest\";\n+import { orderTotal } from \"./order-totals\";\n+\n+const shirt = { sku: \"ACME-TEE\", price: 2400, quantity: 1 };\n+\n+describe(\"orderTotal with a large refund\", () => {\n+  it(\"clamps the taxable subtotal to zero\", () => {\n+    expect(orderTotal([shirt], 3000, \"CA\").cents).toBe(0);\n+  });\n+\n+  it(\"keeps the total at zero for an empty cart\", () => {\n+    expect(orderTotal([], 500, \"NY\").cents).toBe(0);\n+  });\n+});\n"
                .to_string(),
        ),
        auto_approved_sensitive: false,
    };
    let run = ToolCall {
        id: "call-run-suites".to_string(),
        name: "run_command".to_string(),
        arguments: r#"{"command":"pnpm vitest run src/checkout src/webhooks"}"#.to_string(),
        status: if run_done {
            ToolCallStatus::Finished
        } else if t >= 14.5 {
            ToolCallStatus::Running
        } else {
            ToolCallStatus::Pending
        },
        result: run_done.then_some("9 passed (9) · 2.4s".to_string()),
        diff: None,
        auto_approved_sensitive: false,
    };
    let visible: String = FOLLOWUP_ANSWER.chars().take(reveal).collect();
    // A call joins the chain when it starts, so the run grows with the work
    // instead of showing future steps as already running.
    let mut calls = vec![plan, read];
    if t >= 12.0 {
        calls.push(edit);
    }
    if t >= 14.5 {
        calls.push(run);
    }
    let assistant = ChatMessage::from_markdown(ChatRole::Assistant, visible)
        .with_tool_calls(calls)
        .with_work_run(
            "Add a regression test and run the checkout suite",
            Some(started),
            finished,
        )
        .with_revision(revision);
    vec![user, assistant]
}

// ---------------------------------------------------------------------------
// Scene state
// ---------------------------------------------------------------------------

struct Demo {
    acme: String,
    orbit: String,
    atlas: String,
    totals: String,
    refund_written: bool,
    review_opened: bool,
    refund_selected: bool,
}

impl Demo {
    fn new(acme: PathBuf, orbit: PathBuf, atlas: PathBuf) -> Self {
        let totals = acme.join("src/checkout/order-totals.ts");
        Self {
            acme: acme.to_string_lossy().to_string(),
            orbit: orbit.to_string_lossy().to_string(),
            atlas: atlas.to_string_lossy().to_string(),
            totals: totals.to_string_lossy().to_string(),
            refund_written: false,
            review_opened: false,
            refund_selected: false,
        }
    }
}

fn seed(state: &mut UiState, demo: &Demo, apple: Vec<ChatMessage>) {
    state.show_workspace_choice = false;
    state.show_llm_key_banner = false;
    state.show_onboarding_tip = false;
    state.settings_overlay_open = false;
    state.crons_open = false;
    state.sidebar_visible = true;
    state.sidebar_width = SIDEBAR_WIDTH;
    *state.sidebar_flat_list.borrow_mut() = false;
    state.collapsed_sections.clear();
    state.right_sidebar_open = false;
    state.side_panel_maximized = false;
    state.side_panel_anim = None;
    state.side_split_ratio = SIDE_SPLIT_RATIO;
    state.side_split_dragging = false;
    state.side_rail_open = false;

    state.add_workspace(&demo.acme, None);
    state.add_workspace(&demo.orbit, None);
    state.add_workspace(&demo.atlas, None);

    state.spaces = vec![Space::unnamed(Pane::Leaf {
        id: PANE_ID,
        kind: PaneKind::Chat,
    })];
    state.active_space = 0;
    state.active_pane_id = PANE_ID;
    state.conversations = conversations(&demo.acme, &demo.orbit, &demo.atlas);
    let unread = [
        "acme-applepay",
        "orbit-retries",
        "atlas-offline",
        "loose-release-notes",
    ];
    state.read_conversations = state
        .conversations
        .iter()
        .filter(|entry| !unread.contains(&entry.id.as_str()))
        .map(|entry| entry.id.clone())
        .collect();
    state.selected_id = Some(APPLE_ID.to_string());

    let session = state.pane_sessions.entry(PANE_ID).or_default();
    session.conversation_id = APPLE_ID.to_string();
    session.path = demo.acme.clone();
    state.set_active_pane_path(demo.acme.clone());
    state.composer_branch = "fix/checkout-totals".to_string();
    state.composer_path = demo.acme.clone();

    state.chat_messages = apple.clone().into();
    let runtime = state.pane_runtime.entry(PANE_ID).or_default();
    runtime.messages = apple.into();
    runtime.busy = false;
    runtime.turn_started_at = None;
    runtime.work_started_at = None;
    runtime.in_flight_tools.clear();
    runtime.in_flight_since.clear();

    state.conversation_usage.insert(
        CHECKOUT_ID.to_string(),
        goble_core::llm::TokenUsage {
            input: 18_240,
            cached: Some(12_288),
            output: 1_204,
        },
    );
    state.conversation_usage.insert(
        APPLE_ID.to_string(),
        goble_core::llm::TokenUsage {
            input: 9_220,
            cached: Some(6_144),
            output: 860,
        },
    );
    state
        .conversation_usage_calls
        .insert(APPLE_ID.to_string(), 2);

    state.ensure_pane_controls();
    let controls = state.pane_controls_mut(PANE_ID);
    controls.model = "Claude Sonnet 4.5".to_string();
    controls.branch = "fix/checkout-totals".to_string();
    controls.thinking = "high".to_string();
    *controls.caret.borrow_mut() = 0;
    *controls.diff_sidebar.borrow_mut() = true;

    state.side_tabs = vec![SideTabKind::Overview];
    state.active_side_tab = 0;
    state.side_review = None;
    state.side_file = None;
    state.side_file_tab = None;
    *state.chrome_overview_open.borrow_mut() = false;
    state.refresh_space_labels();
}

/// Apply every field the timeline owns. Writing the complete snapshot each frame
/// keeps stills and the final render deterministic, and means a late state
/// change can never leak into an earlier beat.
fn apply_timeline(state: &mut UiState, demo: &mut Demo, t: f32) {
    let apple_selected = t < 1.8;
    let conversation = if apple_selected {
        APPLE_ID
    } else {
        CHECKOUT_ID
    };
    state.selected_id = Some(conversation.to_string());
    if let Some(session) = state.pane_sessions.get_mut(&PANE_ID) {
        session.conversation_id = conversation.to_string();
        session.path = demo.acme.clone();
    }
    state.composer_branch = "fix/checkout-totals".to_string();
    state.composer_path = demo.acme.clone();

    // The initial Apple Pay transcript is a finished turn; the checkout
    // conversation has a live test. Both are seeded from real ChatMessage
    // builders, never a screenshot.
    if apple_selected {
        let messages = apple_pay_messages();
        if let Some(runtime) = state.pane_runtime.get_mut(&PANE_ID) {
            runtime.messages = messages.clone().into();
            runtime.busy = false;
            runtime.turn_started_at = None;
            runtime.work_started_at = None;
            runtime.in_flight_tools.clear();
            runtime.in_flight_since.clear();
        }
        state.chat_messages = messages.into();
    } else if t < 10.0 {
        // The turn clock is simulated, not the generator's wall clock: the
        // frame must say 1m 18s at 6s, not 2m 25s because rendering is slow.
        let elapsed_ms = ((72.0 + (t - 1.8).max(0.0)) * 1000.0) as i64;
        let started = (Utc::now() - ChronoDuration::milliseconds(elapsed_ms)).to_rfc3339();
        let messages = base_checkout_messages(started, true);
        if let Some(runtime) = state.pane_runtime.get_mut(&PANE_ID) {
            runtime.messages = messages.clone().into();
            runtime.busy = true;
            let elapsed = 72.0 + (t - 1.8).max(0.0);
            runtime.turn_started_at = Some(Instant::now() - Duration::from_secs_f32(elapsed));
            runtime.work_started_at = Some(Instant::now() - Duration::from_secs_f32(elapsed));
            runtime.in_flight_tools.clear();
            runtime.in_flight_since.clear();
            runtime.in_flight_tools.insert(
                "call-test-checkout".to_string(),
                ToolCall {
                    id: "call-test-checkout".to_string(),
                    name: "run_command".to_string(),
                    arguments: r#"{"command":"pnpm vitest run src/checkout src/webhooks"}"#
                        .to_string(),
                    status: ToolCallStatus::Running,
                    result: None,
                    diff: None,
                    auto_approved_sensitive: false,
                },
            );
            runtime
                .in_flight_since
                .insert("call-test-checkout".to_string(), Instant::now());
        }
        state.chat_messages = messages.into();
    } else {
        if !demo.refund_written {
            write_refund_test(Path::new(&demo.acme));
            demo.refund_written = true;
        }
        let since_send = (t - 10.0).max(0.0);
        let busy = t < 21.4;
        let step_statuses = if t < 12.5 {
            [
                PlanStepStatus::InProgress,
                PlanStepStatus::Pending,
                PlanStepStatus::Pending,
                PlanStepStatus::Pending,
            ]
        } else if t < 14.5 {
            [
                PlanStepStatus::Done,
                PlanStepStatus::InProgress,
                PlanStepStatus::Pending,
                PlanStepStatus::Pending,
            ]
        } else if t < 17.5 {
            [
                PlanStepStatus::Done,
                PlanStepStatus::Done,
                PlanStepStatus::InProgress,
                PlanStepStatus::Pending,
            ]
        } else if t < 20.0 {
            [
                PlanStepStatus::Done,
                PlanStepStatus::Done,
                PlanStepStatus::Done,
                PlanStepStatus::InProgress,
            ]
        } else {
            [
                PlanStepStatus::Done,
                PlanStepStatus::Done,
                PlanStepStatus::Done,
                PlanStepStatus::Done,
            ]
        };
        let read_done = t >= 12.0;
        let edit_done = t >= 14.5;
        let run_done = t >= 21.0;
        let reveal = (((t - 10.25).max(0.0) * 54.0) as usize).min(FOLLOWUP_ANSWER.chars().count());
        let started =
            (Utc::now() - ChronoDuration::milliseconds((since_send * 1000.0) as i64)).to_rfc3339();
        let finished = if busy {
            None
        } else {
            Some(
                (chrono::DateTime::parse_from_rfc3339(&started)
                    .map(|time| time.with_timezone(&Utc) + ChronoDuration::seconds(11))
                    .unwrap_or_else(|_| Utc::now()))
                .to_rfc3339(),
            )
        };
        let finished_start = (Utc::now() - ChronoDuration::seconds(80)).to_rfc3339();
        let mut messages = base_checkout_messages(finished_start, false);
        messages.extend(followup_messages(
            t,
            step_statuses,
            read_done,
            edit_done,
            run_done,
            reveal,
            started,
            finished,
            (t * 10.0) as u64 + 20,
        ));

        if let Some(runtime) = state.pane_runtime.get_mut(&PANE_ID) {
            runtime.messages = messages.clone().into();
            runtime.busy = busy;
            if busy {
                runtime.turn_started_at =
                    Some(Instant::now() - Duration::from_secs_f32(since_send));
                runtime.work_started_at =
                    Some(Instant::now() - Duration::from_secs_f32(since_send));
            } else {
                runtime.turn_started_at = None;
                runtime.work_started_at = None;
            }
            runtime.in_flight_tools.clear();
            runtime.in_flight_since.clear();
            let mut live = |id: &str, name: &str, arguments: &str| {
                if busy {
                    runtime.in_flight_tools.insert(
                        id.to_string(),
                        ToolCall {
                            id: id.to_string(),
                            name: name.to_string(),
                            arguments: arguments.to_string(),
                            status: ToolCallStatus::Running,
                            result: None,
                            diff: None,
                            auto_approved_sensitive: false,
                        },
                    );
                    runtime
                        .in_flight_since
                        .insert(id.to_string(), Instant::now());
                }
            };
            live(
                "call-plan-followup",
                "update_plan",
                &plan_json(&[
                    ("Add a failing rounding test", step_statuses[0]),
                    ("Verify the total clamps to zero", step_statuses[1]),
                    ("Run checkout and webhook suites", step_statuses[2]),
                    ("Report the result", step_statuses[3]),
                ]),
            );
            if !read_done {
                live(
                    "call-read-refund",
                    "read_file",
                    r#"{"path":"src/checkout/order-totals.ts"}"#,
                );
            }
            if read_done && !edit_done {
                live(
                    "call-edit-refund",
                    "edit_file",
                    r#"{"path":"src/checkout/refund.test.ts"}"#,
                );
            }
            if edit_done && !run_done {
                live(
                    "call-run-suites",
                    "run_command",
                    r#"{"command":"pnpm vitest run src/checkout src/webhooks"}"#,
                );
            }
        }
        state.chat_messages = messages.into();
    }

    // Composer: the click at 5.95 focuses it, typing runs from 6.5, and the
    // prompt is submitted on Enter at 9.8.
    let typed = if (6.5..9.8).contains(&t) {
        let progress = (t - 6.5) / 3.3;
        let chars = (PROMPT.chars().count() as f32 * progress)
            .round()
            .clamp(0.0, PROMPT.chars().count() as f32) as usize;
        PROMPT.chars().take(chars).collect::<String>()
    } else {
        String::new()
    };
    if let Some(session) = state.pane_sessions.get_mut(&PANE_ID) {
        session.draft = typed.clone();
    }
    state.composer_focused = t >= 5.95;
    let caret = typed.chars().count();
    let controls = state.pane_controls_mut(PANE_ID);
    *controls.caret.borrow_mut() = caret;

    // The work run's plan unfolds while the follow-up streams, so the checklist
    // progress is visible beside the live tool activity.
    let fold = state.tool_fold.clone();
    let mut folds = fold.borrow_mut();
    folds.clear();
    if !apple_selected && t >= 10.0 {
        folds.insert(
            "work-run:call-plan-followup".to_string(),
            ToolDisplayMode::Expanded,
        );
    }
    drop(folds);

    // The side panel is closed until the Overview -> Review beat at 15.95, and
    // closes again at 21.25. The transition is seeded from the timeline's own
    // age so the real `SidePanelAnimation` draws it.
    let review_open = (15.95..21.25).contains(&t);
    let close_anim = (21.25..21.46).contains(&t);
    state.right_sidebar_open = review_open;
    state.side_panel_anim = None;
    if (15.95..16.16).contains(&t) {
        state.side_panel_anim = Some(SidePanelAnimation {
            started: Instant::now() - Duration::from_secs_f32(t - 15.95),
            from: 0.0,
            to: 1.0,
        });
    } else if close_anim {
        state.side_panel_anim = Some(SidePanelAnimation {
            started: Instant::now() - Duration::from_secs_f32(t - 21.25),
            from: 1.0,
            to: 0.0,
        });
    }

    if review_open {
        if !demo.review_opened {
            demo.review_opened = true;
            state.side_tabs = vec![SideTabKind::Review, SideTabKind::FileTab];
            state.active_side_tab = 0;
            state.side_review = Some((PANE_ID, demo.acme.clone()));
            state.side_file = Some(demo.totals.clone());
            state.side_file_tab = Some(demo.totals.clone());
            state.select_diff_file(PANE_ID, Some("src/checkout/order-totals.ts".to_string()));
            let controls = state.pane_controls_mut(PANE_ID);
            *controls.diff_refresh.borrow_mut() += 1;
            *controls.diff_sidebar.borrow_mut() = true;
            state.toggle_diff_wrap(PANE_ID);
        }
        if t >= 17.4 && !demo.refund_selected {
            demo.refund_selected = true;
            state.select_diff_file(PANE_ID, Some("src/checkout/refund.test.ts".to_string()));
        }
    } else if close_anim {
        // Keep the Review surface mounted while the panel travels out; it is
        // not visible, but the width transition needs the same content.
        state.side_review = Some((PANE_ID, demo.acme.clone()));
        state.side_tabs = vec![SideTabKind::Review, SideTabKind::FileTab];
        state.active_side_tab = 0;
    } else if t >= 21.46 {
        // The panel is gone: return the tab strip to its resting surface and
        // stop reading a working tree no surface shows.
        state.side_review = None;
        state.side_tabs = vec![SideTabKind::Overview];
        state.active_side_tab = 0;
    }

    *state.chrome_overview_open.borrow_mut() = (15.15..15.95).contains(&t);
    state.side_panel_maximized = false;
}

// ---------------------------------------------------------------------------
// Cursor overlay
// ---------------------------------------------------------------------------

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn ease_in_out(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

const CURSOR_PATH: &[(f32, (f32, f32))] = &[
    (0.0, (900.0, 900.0)),
    (0.8, (900.0, 900.0)),
    (1.62, (150.0, 253.0)),
    (1.8, (150.0, 253.0)),
    (2.8, (620.0, 780.0)),
    (3.9, (820.0, 926.0)),
    (6.0, (800.0, 920.0)),
    (6.35, (862.0, 942.0)),
    (9.9, (862.0, 942.0)),
    (10.9, (860.0, 890.0)),
    (14.6, (860.0, 890.0)),
    (15.15, (1523.0, 29.0)),
    (15.5, (1523.0, 29.0)),
    (15.95, (1263.0, 118.0)),
    (16.45, (1263.0, 118.0)),
    (17.1, (1418.0, 194.0)),
    (17.45, (1418.0, 194.0)),
    (18.3, (1080.0, 640.0)),
    (20.1, (1080.0, 700.0)),
    (20.85, (1579.0, 29.0)),
    (21.2, (1579.0, 29.0)),
    (21.9, (900.0, 900.0)),
    (23.6, (900.0, 900.0)),
];

const CLICKS: &[f32] = &[1.78, 6.0, 15.16, 15.98, 17.42, 21.18];

fn cursor_position(t: f32) -> (f32, f32) {
    let mut previous = CURSOR_PATH[0];
    for &(at, point) in &CURSOR_PATH[1..] {
        if t <= at {
            let span = (at - previous.0).max(0.001);
            let progress = ease_in_out(((t - previous.0) / span).clamp(0.0, 1.0));
            let x = previous.1 .0 + (point.0 - previous.1 .0) * progress;
            let y = previous.1 .1 + (point.1 - previous.1 .1) * progress;
            return (x, y);
        }
        previous = (at, point);
    }
    previous.1
}

fn click_age(t: f32) -> Option<f32> {
    CLICKS
        .iter()
        .filter(|&&at| t >= at && t - at < 0.42)
        .map(|&at| t - at)
        .min_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal))
}

fn cursor_alpha(t: f32) -> f32 {
    smoothstep(0.0, 0.35, t) * (1.0 - smoothstep(23.55, 23.92, t))
}

fn point_in_polygon(x: f32, y: f32, points: &[(f32, f32)]) -> bool {
    let mut inside = false;
    let mut j = points.len() - 1;
    for i in 0..points.len() {
        let (xi, yi) = points[i];
        let (xj, yj) = points[j];
        if ((yi > y) != (yj > y)) && (x < (xj - xi) * (y - yi) / (yj - yi) + xi) {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn blend(img: &mut image::RgbaImage, x: i32, y: i32, color: [f32; 3], alpha: f32) {
    if alpha <= 0.0 || x < 0 || y < 0 || x >= img.width() as i32 || y >= img.height() as i32 {
        return;
    }
    let pixel = img.get_pixel_mut(x as u32, y as u32);
    let a = alpha.clamp(0.0, 1.0);
    for channel in 0..3 {
        let dst = pixel[channel] as f32;
        pixel[channel] = (color[channel] * a + dst * (1.0 - a)).round() as u8;
    }
    pixel[3] = 255;
}

fn draw_polygon(img: &mut image::RgbaImage, points: &[(f32, f32)], color: [f32; 3], alpha: f32) {
    let min_x = points.iter().map(|p| p.0).fold(f32::INFINITY, f32::min) - 2.0;
    let max_x = points.iter().map(|p| p.0).fold(f32::NEG_INFINITY, f32::max) + 2.0;
    let min_y = points.iter().map(|p| p.1).fold(f32::INFINITY, f32::min) - 2.0;
    let max_y = points.iter().map(|p| p.1).fold(f32::NEG_INFINITY, f32::max) + 2.0;
    let x0 = min_x.floor() as i32;
    let x1 = max_x.ceil() as i32;
    let y0 = min_y.floor() as i32;
    let y1 = max_y.ceil() as i32;
    const SUB: i32 = 4;
    for py in y0..y1 {
        for px in x0..x1 {
            let mut hits = 0;
            for sy in 0..SUB {
                for sx in 0..SUB {
                    let x = px as f32 + (sx as f32 + 0.5) / SUB as f32;
                    let y = py as f32 + (sy as f32 + 0.5) / SUB as f32;
                    if point_in_polygon(x, y, points) {
                        hits += 1;
                    }
                }
            }
            if hits > 0 {
                blend(img, px, py, color, alpha * hits as f32 / (SUB * SUB) as f32);
            }
        }
    }
}

fn draw_click_pulse(img: &mut image::RgbaImage, center: (f32, f32), age: f32, fade: f32) {
    let progress = (age / 0.42).clamp(0.0, 1.0);
    let radius = 5.0 + progress * 20.0;
    let alpha = (1.0 - progress) * 0.55 * fade;
    let x0 = (center.0 - radius - 3.0).floor() as i32;
    let x1 = (center.0 + radius + 3.0).ceil() as i32;
    let y0 = (center.1 - radius - 3.0).floor() as i32;
    let y1 = (center.1 + radius + 3.0).ceil() as i32;
    for py in y0..y1 {
        for px in x0..x1 {
            let dx = px as f32 + 0.5 - center.0;
            let dy = py as f32 + 0.5 - center.1;
            let distance = (dx * dx + dy * dy).sqrt();
            let edge = 2.0;
            let outer = smoothstep(radius + edge, radius - edge, distance);
            let inner = smoothstep(radius - 1.1 + edge, radius - 1.1 - edge, distance);
            let ring = (outer - inner).clamp(0.0, 1.0);
            if ring > 0.0 {
                blend(img, px, py, [86.0, 148.0, 255.0], alpha * ring);
            }
            // A soft halo inside the ring makes the click readable on dense diffs.
            let halo = smoothstep(radius, 0.0, distance) * 0.05 * (1.0 - progress) * fade;
            if halo > 0.0 {
                blend(img, px, py, [86.0, 148.0, 255.0], halo);
            }
        }
    }
}

fn draw_cursor(
    path: &Path,
    center: (f32, f32),
    press: f32,
    pulse: Option<f32>,
    fade: f32,
) -> anyhow::Result<()> {
    let mut img = image::open(path)?.to_rgba8();
    if let Some(age) = pulse {
        draw_click_pulse(&mut img, center, age, fade);
    }
    let scale = 1.28 * (1.0 - press.clamp(0.0, 1.0) * 0.07);
    let raw = [
        (0.0f32, 0.0f32),
        (0.0, 16.5),
        (4.1, 12.9),
        (6.9, 19.2),
        (9.6, 18.0),
        (6.7, 12.0),
        (12.1, 12.0),
    ];
    let points: Vec<(f32, f32)> = raw
        .iter()
        .map(|(x, y)| (center.0 + x * scale, center.1 + y * scale))
        .collect();
    // Shadow: three low-alpha offset copies, then a dark outline and the white
    // body. This is a cursor asset drawn by the generator, not a mock widget.
    for (dx, dy, alpha) in [(2.2, 3.0, 0.12), (1.2, 2.0, 0.10), (0.5, 1.5, 0.08)] {
        let shadow: Vec<(f32, f32)> = points.iter().map(|(x, y)| (x + dx, y + dy)).collect();
        draw_polygon(&mut img, &shadow, [0.0, 0.0, 0.0], alpha * fade);
    }
    for (dx, dy) in [
        (-1.2, 0.0),
        (1.2, 0.0),
        (0.0, -1.2),
        (0.0, 1.2),
        (-0.9, -0.9),
        (0.9, -0.9),
        (-0.9, 0.9),
        (0.9, 0.9),
    ] {
        let outline: Vec<(f32, f32)> = points.iter().map(|(x, y)| (x + dx, y + dy)).collect();
        draw_polygon(&mut img, &outline, [10.0, 12.0, 16.0], 0.92 * fade);
    }
    draw_polygon(&mut img, &points, [250.0, 250.0, 252.0], 0.98 * fade);
    img.save(path)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Rendering
// ---------------------------------------------------------------------------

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

fn scroll_review(root: &mut Box<dyn Element>, app: &AppContext, pointer: Vector2F, delta: f32) {
    let mut ctx = goble_ui::EventContext::default();
    let _ = root.dispatch_event(
        &goble_ui::event::DispatchedEvent::MouseMove { position: pointer },
        &mut ctx,
        app,
    );
    let _ = root.dispatch_event(
        &goble_ui::event::DispatchedEvent::Scroll {
            delta: vec2f(0.0, delta),
            precise: true,
            position: None,
        },
        &mut ctx,
        app,
    );
}

fn render_at(
    assets: &raster::PreviewAssets,
    app: &AppContext,
    root: &mut Box<dyn Element>,
    state: &std::rc::Rc<std::cell::RefCell<UiState>>,
    demo: &mut Demo,
    t: f32,
    out: &Path,
    scale: f32,
) -> anyhow::Result<()> {
    apply_timeline(&mut state.borrow_mut(), demo, t);
    let (x, y) = cursor_position(t);
    let pointer = vec2f(x, y);
    // The review's wheel is driven through the real scrollable: the previous
    // painted frame gave it a viewport, the move seeds hover, and the wheel
    // travel is the app's own smooth scroll.
    if (18.0..20.1).contains(&t) {
        scroll_review(root, app, pointer, -52.0);
    }
    let commands = paint_frame(app, root, window(), Some(pointer));
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent)?;
    }
    raster::rasterize_to_png(assets, app, &commands, window(), scale, None, out)?;
    let press = click_age(t)
        .map(|age| smoothstep(0.0, 0.08, age) * (1.0 - smoothstep(0.1, 0.24, age)))
        .unwrap_or(0.0);
    let alpha = cursor_alpha(t);
    if alpha > 0.01 {
        draw_cursor(out, (x, y), press, click_age(t), alpha)?;
    }
    Ok(())
}

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|arg| arg == name)
        .and_then(|index| args.get(index + 1))
        .cloned()
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let frame_dir =
        PathBuf::from(arg_value(&args, "--frames").unwrap_or_else(|| format!("{OUT_DIR}/frames")));
    let poster = PathBuf::from(
        arg_value(&args, "--poster").unwrap_or_else(|| format!("{OUT_DIR}/goble-demo-poster.png")),
    );
    let stills_dir = arg_value(&args, "--stills").map(PathBuf::from);
    let scale = arg_value(&args, "--scale")
        .and_then(|value| value.parse::<f32>().ok())
        .unwrap_or(1.0);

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

    let demo = Demo::new(acme, orbit, atlas);
    let store = tempfile::tempdir()?;
    let desktop = Arc::new(DesktopState::new(
        Store::open_in_memory()?,
        ThreadStore::new(store.path())?,
    ));
    let app = AppContext {
        theme: Theme::dark(),
        ..AppContext::default()
    };
    app.set_window_size(window());
    let view = RootView::new(&app, &desktop, None);
    let state = view.state_rc();
    seed(&mut state.borrow_mut(), &demo, apple_pay_messages());
    let mut root: Box<dyn Element> = Box::new(view);
    let mut demo = demo;

    // Settle the shell before the first saved frame: the real window needs a
    // couple of frames for measured pane bounds and the responsive layout.
    apply_timeline(&mut state.borrow_mut(), &mut demo, 0.0);
    for _ in 0..3 {
        let _ = paint_frame(&app, &mut root, window(), Some(vec2f(900.0, 900.0)));
    }

    if let Some(dir) = stills_dir {
        std::fs::create_dir_all(&dir)?;
        for t in STILL_TIMES {
            let name = format!("t-{:05.2}.png", t);
            let path = dir.join(name);
            // Two warm frames make the diff read and the row cache current.
            let _ = paint_frame(&app, &mut root, window(), Some(vec2f(900.0, 900.0)));
            render_at(&assets, &app, &mut root, &state, &mut demo, t, &path, scale)?;
            println!("still {t:.2}s -> {}", path.display());
        }
        return Ok(());
    }

    std::fs::create_dir_all(&frame_dir)?;
    let started = Instant::now();
    for index in 0..FRAME_COUNT {
        let t = index as f32 / FPS as f32;
        let path = frame_dir.join(format!("frame-{index:05}.png"));
        render_at(&assets, &app, &mut root, &state, &mut demo, t, &path, scale)?;
        if (t - POSTER_TIME).abs() < 0.5 / FPS as f32 {
            if let Some(parent) = poster.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::copy(&path, &poster)?;
            println!("poster {t:.2}s -> {}", poster.display());
        }
        if index % 30 == 0 {
            println!(
                "frame {index:04}/{FRAME_COUNT} t={t:5.2}s elapsed={:?}",
                started.elapsed()
            );
        }
    }
    println!(
        "rendered {FRAME_COUNT} frames at {WIDTH}x{HEIGHT} scale {scale} into {}",
        frame_dir.display()
    );
    Ok(())
}
