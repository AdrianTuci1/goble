//! Dedicated chat component catalog: one real chat component/state per page,
//! in dark and light, with measurement guides, a clean specimen and a measured
//! annotation of the same state.
//!
//! Every specimen is built by the production builder the transcript uses:
//! `ChatMessageBubble` for tool rows and their expanded bodies, the terminal
//! block for a command section, `build_plan_card` for the plan artifact and the
//! real work-thread fragment for the plan checklist, and
//! `build_changed_files_card` for the end-of-turn changes card. The guides read
//! the laid-out bounds; the numbers beside them come from the source constants
//! named in the page footer. Nothing here invents a measurement.
//!
//! Output:
//! * `docs/design/chat-components/<slug>-<theme>.png` (source pages, 2×)
//! * `docs/design/chat-components-catalog.pdf` (one component/state per page)
//!
//! Run: `cargo run -p goble-app --example component_catalog -- chat`
//!      `cargo run -p goble-app --example component_catalog -- chat tool`

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use anyhow::Context as _;
use flate2::write::ZlibEncoder;
use flate2::Compression;
use goble_core::harness::ToolCallStatus;
use goble_ui::elements::chat_content::{
    tool_fold_key, ChangedFile, ChangedFiles, ChatFragment, ChatPlan, ChatRole, PlanStep,
    PlanStepStatus, ToolCall,
    ToolDisplayMode, WorkStep, WorkStepStatus, WorkThread,
};
use goble_ui::elements::chat_message_bubble::build_plan_card;
use goble_ui::elements::{
    AppContext, ChatMessageBubble, ConstrainedBox, Element, LayoutContext, Point, SizeConstraint,
    TerminalData, TerminalFilter, TerminalMeta, TerminalStatus,
};
use goble_ui::geometry::{rectf, vec2f, Vector2F};
use goble_ui::platform::text_atlas::FontWeight;
use goble_ui::render::Renderer;
use goble_ui::theme::{ColorToken, FontFamily, Theme};
use goble_ui::ColorU;

use super::raster;
use super::GuideSpec;

const PAGE_WIDTH: f32 = 1000.0;
const PAGE_PAD: f32 = 44.0;
const SPEC_WIDTH: f32 = 760.0;
const SPEC_X: f32 = 102.0;
const PDF_WIDTH: f32 = 680.0;
const OUT_DIR: &str = "docs/design/chat-components";
const PDF_PATH: &str = "docs/design/chat-components-catalog.pdf";

// ---------------------------------------------------------------------------
// Page model
// ---------------------------------------------------------------------------

enum MetricValue {
    Text(String),
    Bounds,
}

struct Metric {
    label: &'static str,
    value: MetricValue,
}

fn metric(label: &'static str, value: impl Into<String>) -> Metric {
    Metric {
        label,
        value: MetricValue::Text(value.into()),
    }
}

fn bounds_metric(label: &'static str) -> Metric {
    Metric {
        label,
        value: MetricValue::Bounds,
    }
}

struct CatalogPage {
    slug: String,
    family: &'static str,
    state: &'static str,
    blurb: String,
    theme_label: &'static str,
    sources: &'static str,
    clean: Box<dyn Element>,
    annotated: Box<dyn Element>,
    guide: GuideSpec,
    metrics: Vec<Metric>,
    number: usize,
    total: usize,
    size: Option<Vector2F>,
    origin: Option<Point>,
    clean_size: Option<Vector2F>,
    ann_size: Option<Vector2F>,
    clean_origin: Vector2F,
    ann_origin: Vector2F,
    metrics_origin: Vector2F,
    footer_origin: Vector2F,
}

#[allow(clippy::too_many_arguments)]
fn make_page(
    slug: impl Into<String>,
    family: &'static str,
    state: &'static str,
    blurb: impl Into<String>,
    sources: &'static str,
    theme_label: &'static str,
    guide: GuideSpec,
    metrics: Vec<Metric>,
    build: impl Fn() -> Box<dyn Element>,
) -> CatalogPage {
    let clean = build();
    let annotated = build();
    CatalogPage {
        slug: slug.into(),
        family,
        state,
        blurb: blurb.into(),
        theme_label,
        sources,
        clean,
        annotated,
        guide,
        metrics,
        number: 0,
        total: 0,
        size: None,
        origin: None,
        clean_size: None,
        ann_size: None,
        clean_origin: Vector2F::zero(),
        ann_origin: Vector2F::zero(),
        metrics_origin: Vector2F::zero(),
        footer_origin: Vector2F::zero(),
    }
}

impl Element for CatalogPage {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let max = SizeConstraint::loose(vec2f(SPEC_WIDTH, 4000.0));
        let clean = self.clean.layout(max, ctx, app);
        let ann = self.annotated.layout(max, ctx, app);
        self.clean_size = Some(clean);
        self.ann_size = Some(ann);

        let header = 176.0;
        let clean_label = header + 10.0;
        let clean_y = clean_label + 22.0;
        self.clean_origin = vec2f(PAGE_PAD + 34.0, clean_y);
        let ann_label = clean_y + clean.y + 26.0;
        let ann_y = ann_label + 22.0 + 64.0;
        self.ann_origin = vec2f(SPEC_X, ann_y);
        let metrics_y = ann_y + ann.y + 40.0;
        self.metrics_origin = vec2f(PAGE_PAD, metrics_y);
        let metrics_h = 24.0 + self.metrics.len() as f32 * 20.0 + 8.0;
        let footer_y = metrics_y + metrics_h + 18.0;
        self.footer_origin = vec2f(PAGE_PAD, footer_y);
        let total_h = footer_y + 34.0;
        let size = vec2f(PAGE_WIDTH.max(constraint.max.x.min(PAGE_WIDTH)), total_h);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut goble_ui::elements::PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let Some(size) = self.size else { return };
        let Some(clean_size) = self.clean_size else { return };
        let Some(ann_size) = self.ann_size else { return };
        let Some(renderer) = ctx.renderer.as_mut() else {
            return;
        };
        let text = app.theme.color(ColorToken::Text);
        let muted = app.theme.color(ColorToken::Muted);
        let border = app.theme.color(ColorToken::Border);
        let focus = app.theme.color(ColorToken::Focus);
        let raised = app.theme.color(ColorToken::SurfaceRaised);

        // A thin accent rule identifies the sheet at a glance.
        renderer.fill_rect(rectf(0.0, 0.0, size.x, 3.0), focus);
        renderer.draw_text_with_font(
            vec2f(PAGE_PAD, 30.0),
            format!("GOBLE · CHAT COMPONENT CATALOG · {:02}", self.number),
            8.5,
            focus,
            f32::INFINITY,
            1.2,
            FontWeight::Medium,
            FontFamily::Mono,
            false,
        );
        renderer.draw_text_weighted(
            vec2f(PAGE_PAD, 46.0),
            self.family.to_string(),
            26.0,
            text,
            800.0,
            FontWeight::Bold,
        );
        renderer.draw_text_weighted(
            vec2f(PAGE_PAD, 80.0),
            self.state.to_string(),
            13.0,
            muted,
            800.0,
            FontWeight::Regular,
        );
        renderer.draw_text_weighted(
            vec2f(PAGE_PAD, 102.0),
            self.blurb.clone(),
            11.0,
            muted,
            820.0,
            FontWeight::Regular,
        );

        // Theme chip at the trailing edge.
        let chip = rectf(872.0, 30.0, 84.0, 22.0);
        renderer.fill_rect(chip, raised);
        renderer.stroke_rect(chip, border, 1.0, 11.0);
        renderer.draw_text_with_font(
            vec2f(884.0, 36.0),
            self.theme_label.to_uppercase(),
            8.5,
            muted,
            f32::INFINITY,
            1.2,
            FontWeight::Medium,
            FontFamily::Mono,
            false,
        );

        renderer.fill_rect(rectf(PAGE_PAD, 162.0, PAGE_WIDTH - PAGE_PAD * 2.0, 0.8), border);

        let mono = FontFamily::Mono;
        let section_lab = |renderer: &mut Renderer, y: f32, label: &str| {
            renderer.draw_text_with_font(
                vec2f(PAGE_PAD, y),
                label.to_string(),
                8.5,
                muted,
                f32::INFINITY,
                1.2,
                FontWeight::Medium,
                mono,
                false,
            );
        };

        self.clean.paint(self.clean_origin, ctx, app);
        let ann_rect = rectf(self.ann_origin.x, self.ann_origin.y, ann_size.x, ann_size.y);
        self.annotated.paint(self.ann_origin, ctx, app);

        // Re-borrow after the children painted: they may have taken the renderer
        // out of the paint context themselves.
        let Some(renderer) = ctx.renderer.as_mut() else {
            return;
        };
        section_lab(renderer, 186.0, "01 · CLEAN — AS DRAWN");
        section_lab(
            renderer,
            self.ann_origin.y - 84.0,
            "02 · ANNOTATED — MEASURED IN PT",
        );
        super::paint_guides(renderer, app, super::Rect::from_bounds(ann_rect), &self.guide);

        // Metrics table.
        section_lab(renderer, self.metrics_origin.y, "MEASURED VALUES");
        let mut y = self.metrics_origin.y + 18.0;
        for row in &self.metrics {
            renderer.fill_rect(
                rectf(PAGE_PAD, y - 5.0, PAGE_WIDTH - PAGE_PAD * 2.0, 0.6),
                border,
            );
            renderer.draw_text_with_font(
                vec2f(PAGE_PAD, y),
                row.label.to_string(),
                9.5,
                muted,
                f32::INFINITY,
                1.2,
                FontWeight::Regular,
                FontFamily::System,
                false,
            );
            let value = match &row.value {
                MetricValue::Text(value) => value.clone(),
                MetricValue::Bounds => format!("{:.1} × {:.1} pt", ann_size.x, ann_size.y),
            };
            renderer.draw_text_with_font(
                vec2f(PAGE_PAD + 190.0, y),
                value,
                9.5,
                text,
                PAGE_WIDTH - PAGE_PAD * 2.0 - 190.0,
                1.2,
                FontWeight::Medium,
                FontFamily::Mono,
                false,
            );
            y += 20.0;
        }

        // Footer: sources and folio.
        renderer.draw_text_with_font(
            vec2f(self.footer_origin.x, self.footer_origin.y),
            format!("Sources: {}", self.sources),
            8.2,
            muted,
            840.0,
            1.2,
            FontWeight::Regular,
            mono,
            false,
        );
        renderer.draw_text_with_font(
            vec2f(890.0, self.footer_origin.y),
            format!("{:02} / {}", self.number, self.total),
            8.5,
            muted,
            f32::INFINITY,
            1.2,
            FontWeight::Regular,
            mono,
            false,
        );
        let _ = clean_size;
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }
    fn origin(&self) -> Option<Point> {
        self.origin
    }
}

// ---------------------------------------------------------------------------
// Specimen builders
// ---------------------------------------------------------------------------

fn constrain(child: Box<dyn Element>, width: f32) -> Box<dyn Element> {
    ConstrainedBox::new(child).with_width(width).finish()
}

fn fold_for(call: &ToolCall, mode: ToolDisplayMode, group_open: bool) -> Rc<RefCell<HashMap<String, ToolDisplayMode>>> {
    let key = tool_fold_key(call, 0);
    let mut map = HashMap::new();
    map.insert(key.clone(), mode);
    if group_open {
        map.insert(format!("verb-group:{key}"), ToolDisplayMode::Expanded);
    }
    Rc::new(RefCell::new(map))
}

fn bubble_for(
    app: &AppContext,
    call: ToolCall,
    mode: ToolDisplayMode,
    group_open: bool,
    turn_running: bool,
    width: f32,
) -> Box<dyn Element> {
    let fold = fold_for(&call, mode, group_open);
    let bubble = ChatMessageBubble::new(ChatRole::Assistant, Vec::new())
        .with_tool_calls(vec![call])
        .with_tool_fold(fold)
        .with_turn_running(turn_running)
        .with_animations(true)
        .with_spinner_phase(0.38)
        .with_on_action(|_| {})
        .finish();
    let _ = app;
    constrain(bubble, width)
}

fn tool_call(name: &str, arguments: &str, status: ToolCallStatus, result: Option<&str>) -> ToolCall {
    ToolCall {
        id: format!("call-{name}"),
        name: name.to_string(),
        arguments: arguments.to_string(),
        status,
        result: result.map(str::to_string),
        diff: None,
        auto_approved_sensitive: false,
    }
}

fn terminal_data(
    command: &str,
    output: &str,
    status: TerminalStatus,
    prompt: Option<&str>,
) -> TerminalData {
    let mut meta = TerminalMeta::new("~/goble/workspace").with_branch("feat/desktop-redesign");
    if let Some(prompt) = prompt {
        meta = meta.with_prompt(prompt);
    }
    meta = meta.with_duration("2.4s");
    TerminalData::for_section(command, output, meta, status)
}

/// A terminal fragment rendered through the chat's own terminal plumbing. The
/// per-block filter is marked hovered so the real copy/filter controls are in
/// the shot (they are hover-only in the product).
fn terminal_bubble(app: &AppContext, data: TerminalData, width: f32) -> Box<dyn Element> {
    let key = data.filter_key();
    let filter = TerminalFilter::default();
    filter.set_hovered(true);
    let filters = Rc::new(RefCell::new(HashMap::from([(key, filter)])));
    let bubble = ChatMessageBubble::new(ChatRole::Assistant, vec![ChatFragment::terminal(data)])
        .with_terminal_filters(filters)
        .with_on_copy_terminal(Some(Rc::new(RefCell::new(|_| {}))))
        .with_animations(true)
        .with_spinner_phase(0.38)
        .finish();
    let _ = app;
    constrain(bubble, width)
}

fn plan_card(app: &AppContext, plan: &ChatPlan, width: f32) -> Box<dyn Element> {
    let card = build_plan_card(
        app,
        plan,
        Rc::new(RefCell::new(|_: String| {})),
    );
    constrain(card, width)
}

/// The real plan chain: the harness `update_plan` call in a message whose
/// chain header states the progress. `open` seeds the app-owned run fold.
fn plan_chain_bubble(app: &AppContext, plan: &ChatPlan, open: bool, width: f32) -> Box<dyn Element> {
    let steps = plan
        .steps
        .iter()
        .map(|step| {
            serde_json::json!({
                "step": step.content,
                "status": match step.status {
                    PlanStepStatus::Done => "completed",
                    PlanStepStatus::InProgress => "in_progress",
                    PlanStepStatus::Pending => "pending",
                },
            })
        })
        .collect::<Vec<_>>();
    let arguments = serde_json::json!({
        "explanation": plan.title,
        "summary": plan.description,
        "plan": steps,
    })
    .to_string();
    let call = ToolCall {
        id: plan.key.clone(),
        name: "update_plan".to_string(),
        arguments,
        status: ToolCallStatus::Running,
        result: None,
        diff: None,
        auto_approved_sensitive: false,
    };
    let key = format!("work-run:{}", plan.key);
    let fold = if open {
        HashMap::from([(key, ToolDisplayMode::Expanded)])
    } else {
        HashMap::new()
    };
    let started = (chrono::Utc::now() - chrono::Duration::seconds(134)).to_rfc3339();
    let bubble = ChatMessageBubble::new(ChatRole::Assistant, Vec::new())
        .with_tool_calls(vec![call])
        .with_tool_fold(Rc::new(RefCell::new(fold)))
        .with_work_span(Some(started), None)
        .with_turn_running(true)
        .with_animations(false)
        .finish();
    let _ = app;
    constrain(bubble, width)
}

fn work_thread_bubble(app: &AppContext, thread: WorkThread, open: bool, width: f32) -> Box<dyn Element> {
    let key = thread.key.clone();
    let fold = Rc::new(RefCell::new(HashMap::from([(key, open)])));
    let bubble = ChatMessageBubble::new(
        ChatRole::Assistant,
        vec![ChatFragment::work_thread(thread)],
    )
    .with_card_fold(fold)
    .with_animations(false)
    .finish();
    let _ = app;
    constrain(bubble, width)
}

fn changes_card(app: &AppContext, summary: &ChangedFiles, open: bool, width: f32) -> Box<dyn Element> {
    let card = goble_ui::build_changed_files_card(
        app,
        summary,
        Rc::new(RefCell::new(open)),
        Rc::new(RefCell::new(|| {})),
        Rc::new(RefCell::new(|_: String| {})),
    );
    constrain(card, width)
}

fn changed_files() -> ChangedFiles {
    ChangedFiles {
        files: vec![
            ChangedFile {
                path: "crates/goble-ui/src/elements/chat_content/tool_call.rs".into(),
                added: 42,
                removed: 7,
                status: 'M',
            },
            ChangedFile {
                path: "apps/desktop/src/ui/chat/transcript/tool_body.rs".into(),
                added: 31,
                removed: 0,
                status: 'A',
            },
            ChangedFile {
                path: "docs/design/chat-components.md".into(),
                added: 9,
                removed: 2,
                status: 'M',
            },
        ],
    }
}

// ---------------------------------------------------------------------------
// Page definitions
// ---------------------------------------------------------------------------

fn build_pages(app: &AppContext) -> Vec<CatalogPage> {
    let mut pages = Vec::new();
    build_tool_pages(app, &mut pages);
    build_terminal_pages(app, &mut pages);
    build_bash_pages(app, &mut pages);
    build_plan_pages(app, &mut pages);
    build_changes_pages(app, &mut pages);
    pages
}

const TOOL_SOURCES: &str = "crates/goble-ui/src/elements/chat_message_bubble/{tool_call,tool_body}.rs · chat_typography.rs · goble-core/src/harness/presentation.rs";

fn tool_guide() -> GuideSpec {
    GuideSpec::full("14 / 400")
        .with_pad(16.0, 10.0)
        .with_edge()
}

fn build_tool_pages(app: &AppContext, pages: &mut Vec<CatalogPage>) {
    // Preparing / running / done / error / stopped, all on the same real
    // execute parent. The parent's verb is the status the product shows.
    let status_cases: [(&str, &str, ToolCallStatus, Option<&str>, &str); 5] = [
        (
            "tool-run-preparing",
            "Preparing · collapsed",
            ToolCallStatus::Pending,
            None,
            "The store's Pending state. The parent reads Running while a call is prepared; Goble has no separate preparing glyph, so this is the shape the frame really draws.",
        ),
        (
            "tool-run-running",
            "Running · collapsed",
            ToolCallStatus::Running,
            None,
            "The live parent: the verb is Running, the member's name shimmers in the real animated frame. In a still frame the shimmer is frozen at phase 0.38.",
        ),
        (
            "tool-run-done",
            "Done · collapsed · anatomy",
            ToolCallStatus::Finished,
            Some("test result: ok. 214 passed; 0 failed"),
            "The measured anatomy of the collapsed tool run: the parent reads Ran, the chevron points right and the member body stays folded. The guides measure the real row band and its 16 / 10 pt transcript inset.",
        ),
        (
            "tool-run-error",
            "Error · collapsed",
            ToolCallStatus::Error,
            Some("error: could not compile `goble-ui`"),
            "A failed run keeps the aggregate row and appends the failed count in the Error ink; the member's own Error detail is only visible when the run is opened.",
        ),
        (
            "tool-run-stopped",
            "Stopped · collapsed",
            ToolCallStatus::Error,
            Some("stopped by the user"),
            "A user stop is recorded as Error with the stop result. There is no separate stopped token in ToolCallStatus, so the row paints the same Error ink as a failure.",
        ),
    ];
    for (slug, state, status, result, blurb) in status_cases {
        let run = || {
            let call = tool_call(
                "run_command",
                r#"{"command":"cargo test -p goble-ui --lib"}"#,
                status,
                result,
            );
            bubble_for(app, call, ToolDisplayMode::Collapsed, false, status != ToolCallStatus::Finished, SPEC_WIDTH)
        };
        pages.push(make_page(
            slug,
            "Tool run · parent row",
            state,
            blurb,
            TOOL_SOURCES,
            app.theme.name,
            tool_guide(),
            vec![
                bounds_metric("Measured lane band"),
                metric("Type", "14 pt / 400 · line 24"),
                metric("Verb", if matches!(status, ToolCallStatus::Pending | ToolCallStatus::Running) { "Running N commands" } else { "Ran N commands" }),
                metric("Chevron", "12 pt · follows the text"),
                metric("Failed suffix", "Error token, appended after ·"),
                metric("Band inset", "16 pt horizontal · 10 pt vertical"),
            ],
            run,
        ));
    }

    // The opened parent shows its real member row. The member body stays folded.
    let expanded = || {
        let call = tool_call(
            "run_command",
            r#"{"command":"cargo test -p goble-ui --lib"}"#,
            ToolCallStatus::Finished,
            Some("test result: ok. 214 passed; 0 failed"),
        );
        bubble_for(app, call, ToolDisplayMode::Collapsed, true, false, SPEC_WIDTH)
    };
    pages.push(make_page(
        "tool-run-expanded",
        "Tool run · parent row",
        "Expanded · member visible",
        "Opening the parent draws the member row under it at the run's own 22 pt indent. Clicking that member is what opens the command body; the parent fold does not open it for you.",
        TOOL_SOURCES,
        app.theme.name,
        GuideSpec::full("14 / 400")
            .with_pad(16.0, 10.0)
            .with_edge(),
        vec![
            bounds_metric("Measured lane band"),
            metric("Parent type", "14 pt / 400 · line 24"),
            metric("Member gap", "2 pt between run blocks"),
            metric("Member indent", "chat_typography::BODY_INDENT 22 pt"),
            metric("Chevron", "12 pt · follows the text"),
            metric("Status ink", "Muted parent and member"),
        ],
        expanded,
    ));

    // A standalone call object: a spawn call ends a run and keeps its own row
    // even folded.
    let standalone = || {
        let call = tool_call(
            "create_agent",
            r#"{"name":"catalog-auditor","description":"Audit the real chat builders"}"#,
            ToolCallStatus::Finished,
            Some("agent created"),
        );
        bubble_for(app, call, ToolDisplayMode::Collapsed, false, false, SPEC_WIDTH)
    };
    pages.push(make_page(
        "tool-call-generic",
        "Tool call · standalone row",
        "Collapsed · standalone family",
        "A call that ends a run keeps its own row while folded: the verb, the argument it names and the disclosure chevron. This is the real spawn row; the product draws no tool glyph on it.",
        TOOL_SOURCES,
        app.theme.name,
        GuideSpec::full("14 / 400")
            .with_pad(16.0, 10.0)
            .with_edge(),
        vec![
            bounds_metric("Measured lane band"),
            metric("Verb", "Create agent 14 pt / 400"),
            metric("Subject", "catalog-auditor · same 14 pt run"),
            metric("Chevron", "12 pt · follows the text"),
            metric("Row line", "24 pt (BODY_SIZE 14 × BODY_LH 24/14)"),
            metric("Hover band", "inset 6/4 · radius 6"),
        ],
        standalone,
    ));

    // Expanded body of a standalone call.
    let body = || {
        let call = tool_call(
            "web_fetch",
            r#"{"url":"https://docs.goble.dev/chat/transcript"}"#,
            ToolCallStatus::Finished,
            Some("Chat transcript\n\nTool rows carry the verb, operand and detail.\nExpanded bodies draw the captured result in a bordered card.\n\nSections: rows · bodies · cards · terminal blocks"),
        );
        bubble_for(app, call, ToolDisplayMode::Expanded, false, false, SPEC_WIDTH)
    };
    pages.push(make_page(
        "tool-call-expanded",
        "Tool call · expanded body",
        "Expanded · result card",
        "An opened standalone call draws the same row over the real body card: 4 pt below the row, a 1 pt border, the card radius and the 11 pt mono result flow.",
        TOOL_SOURCES,
        app.theme.name,
        GuideSpec::full("11 / 400 mono")
            .with_pad(16.0, 10.0)
            .with_edge(),
        vec![
            bounds_metric("Measured lane band"),
            metric("Body gap", "4 pt below the row"),
            metric("Card border", "1 pt Border"),
            metric("Card radius", "chat_typography::card_radius = 16 pt"),
            metric("Card padding", "12 left/top/bottom · 16 right"),
            metric("Body type", "11 pt mono · line 16 (CODE_SMALL_LH)"),
        ],
        body,
    ));

    // File row: the compact ACTION is verb-only; the path and diff live in the
    // expanded detail underneath.
    let file = || {
        let diff = "--- a/crates/goble-ui/src/views/chat_view/changed_files_card.rs\n+++ b/crates/goble-ui/src/views/chat_view/changed_files_card.rs\n@@ -1,2 +1,4 @@\n-old row\n+new row\n+second line\n+third line\n";
        let call = ToolCall {
            id: "call-edit-file".into(),
            name: "edit_file".into(),
            arguments: r#"{"path":"crates/goble-ui/src/views/chat_view/changed_files_card.rs"}"#.into(),
            status: ToolCallStatus::Finished,
            result: Some("edited".into()),
            diff: Some(diff.into()),
            auto_approved_sensitive: false,
        };
        // A file row is not a fold. Drawing it in Expanded mode makes the run
        // step transparent, so the row itself (not the "Edited 1 file" parent)
        // is the specimen.
        bubble_for(app, call, ToolDisplayMode::Expanded, false, false, SPEC_WIDTH)
    };
    pages.push(make_page(
        "tool-call-file",
        "Tool call · file row",
        "Static file row · edit",
        "The compact file row is the verb alone: no filename, path, file-type icon or content. The full path, the recorded diff and the +added/−removed counts belong to the expanded detail underneath; a click on the row opens the file.",
        TOOL_SOURCES,
        app.theme.name,
        GuideSpec::full("14 / 400")
            .with_pad(16.0, 10.0)
            .with_edge(),
        vec![
            bounds_metric("Measured lane band"),
            metric("Compact row", "verb only, no filename or icon"),
            metric("Detail", "full path · diff · +Success / −Error"),
            metric("Row line", "24 pt"),
            metric("Body", "expanded card under the row"),
        ],
        file,
    ));
}

const TERMINAL_SOURCES: &str = "crates/goble-ui/src/elements/terminal_block/{block,data,filter}.rs · ChatMessageBubble::terminal_plumbing";

fn terminal_guide() -> GuideSpec {
    GuideSpec::full("13 / 400 mono")
        .with_pad(16.0, 10.0)
        .with_edge()
}

fn build_terminal_pages(app: &AppContext, pages: &mut Vec<CatalogPage>) {
    let running = || {
        let data = terminal_data(
            "cargo test -p goble-ui --lib",
            "test pane::row_001 ... ok\ntest pane::row_002 ... ok\ntest pane::row_003 ... ok",
            TerminalStatus::Running,
            Some("~/goble/workspace"),
        );
        terminal_bubble(app, data, SPEC_WIDTH)
    };
    pages.push(make_page(
        "terminal-command-running",
        "Terminal command",
        "Running · prompt, cwd, copy",
        "The in-chat terminal section: a mono prompt row carrying the working directory, branch and duration, then the real ❯ command line and its output. The copy and filter controls are hover-only, so this specimen shows the block's real hover state.",
        TERMINAL_SOURCES,
        app.theme.name,
        terminal_guide(),
        vec![
            bounds_metric("Measured lane band"),
            metric("Content width", "728 pt (760 − 2 × 16 band)"),
            metric("Prompt row", "13 pt mono · Muted · 420 pt cap"),
            metric("Command line", "❯ Accent prefix · 13 pt mono"),
            metric("Body type", "13 pt mono · line-height 1.4 (18.2)"),
            metric("Header spacing", "8 pt"),
            metric("Controls", "copy/filter 24 × 24 · hover-only"),
            metric("Running mark", "3 pt Accent pole at the left edge"),
        ],
        running,
    ));

    let done = || {
        let data = terminal_data(
            "cargo test -p goble-ui --lib",
            "test pane::row_001 ... ok\ntest pane::row_002 ... ok\ntest result: ok. 214 passed; 0 failed",
            TerminalStatus::Success,
            Some("~/goble/workspace"),
        );
        terminal_bubble(app, data, SPEC_WIDTH)
    };
    pages.push(make_page(
        "terminal-command-done",
        "Terminal command",
        "Done · success",
        "A successful command keeps the same prompt and ❯ line; the running pole is gone and the block is not washed. The terminal block has no status word in its header.",
        TERMINAL_SOURCES,
        app.theme.name,
        terminal_guide(),
        vec![
            bounds_metric("Measured lane band"),
            metric("Content width", "728 pt (760 − 2 × 16 band)"),
            metric("Prompt row", "13 pt mono · Muted"),
            metric("Command", "❯ Accent prefix · 13 pt mono"),
            metric("Output", "13 pt mono · 18.2 line"),
            metric("State", "Success · no pole, no wash"),
            metric("Controls", "copy/filter visible on hover"),
        ],
        done,
    ));

    let failed = || {
        let data = terminal_data(
            "cargo test -p goble-ui --lib",
            "test pane::row_007 ... FAILED\nerror: test failed, to rerun pass `-p goble-ui --lib`\nexit code: 101",
            TerminalStatus::Error,
            Some("~/goble/workspace"),
        );
        terminal_bubble(app, data, SPEC_WIDTH)
    };
    pages.push(make_page(
        "terminal-command-failed",
        "Terminal command",
        "Error · wash + pole",
        "A failed command washes the whole section with the Error token at alpha 22 and stands the 3 pt Error pole on its left edge. The output itself carries the stderr lines and exit code.",
        TERMINAL_SOURCES,
        app.theme.name,
        terminal_guide(),
        vec![
            bounds_metric("Measured lane band"),
            metric("Failure wash", "Error token · alpha 22"),
            metric("Flag pole", "3 pt Error"),
            metric("Prompt row", "13 pt mono · Muted"),
            metric("Output", "13 pt mono · 18.2 line"),
            metric("Exit code", "captured in the output text"),
        ],
        failed,
    ));

    // The command line the prompt itself reported, with the hover actions.
    let prompt = || {
        let data = terminal_data(
            "cargo fmt --all -- --check",
            "Diff in crates/goble-ui/src/elements/chat_content/tool_call.rs:14\n+    let row = tool_call_header(\n-    let row = tool_call_header(",
            TerminalStatus::Running,
            Some("goble on feat/desktop-redesign"),
        );
        terminal_bubble(app, data, SPEC_WIDTH)
    };
    pages.push(make_page(
        "terminal-command-prompt",
        "Terminal command · prompt",
        "Running · shell prompt",
        "When the shell reports its prompt, TerminalMeta draws it in place of the plain path: the prompt, the branch and the duration share the one mono header row. The copy action carries the block's full text.",
        TERMINAL_SOURCES,
        app.theme.name,
        terminal_guide(),
        vec![
            bounds_metric("Measured lane band"),
            metric("Prompt", "user-supplied string · replaces path"),
            metric("Branch", "git:(feat/desktop-redesign)"),
            metric("Duration", "2.4s"),
            metric("Copy", "full_text(command + output)"),
            metric("Filter", "line-kind tray · 24 pt button"),
        ],
        prompt,
    ));
}

const BASH_SOURCES: &str = "crates/goble-ui/src/elements/chat_message_bubble/{tool_body,tool_call}.rs · terminal_block/{data,line}.rs · chat_typography.rs";

fn bash_call(output: &str, exit_code: i64, status: ToolCallStatus) -> ToolCall {
    bash_call_streams(output, "", exit_code, status)
}

/// A command whose harness result separates stdout from stderr and states the
/// exit code, exactly as the expanded card reads it (stdout + stderr in one
/// output block, exit code in the footer).
fn bash_call_streams(
    stdout: &str,
    stderr: &str,
    exit_code: i64,
    status: ToolCallStatus,
) -> ToolCall {
    let result = serde_json::json!({
        "stdout": stdout,
        "stderr": stderr,
        "exit_code": exit_code,
    })
    .to_string();
    tool_call(
        "run_command",
        r#"{"command":"cargo test -p goble-ui --lib 2>&1"}"#,
        status,
        Some(&result),
    )
}

fn bash_guide() -> GuideSpec {
    GuideSpec::full("11 / 400 mono")
        .with_pad(16.0, 10.0)
        .with_edge()
}

fn build_bash_pages(app: &AppContext, pages: &mut Vec<CatalogPage>) {
    let multi = || {
        let output = "running 214 tests\ntest pane::row_001 ... ok\ntest pane::row_002 ... ok\ntest pane::row_003 ... ok\ntest result: ok. 214 passed; 0 failed; 0 ignored\n\nFinished `test` profile [unoptimized + debuginfo] in 4.21s";
        let call = bash_call(output, 0, ToolCallStatus::Finished);
        bubble_for(app, call, ToolDisplayMode::Expanded, false, false, SPEC_WIDTH)
    };
    pages.push(make_page(
        "bash-output-multiline",
        "Bash output",
        "Multi-line stdout · done",
        "The expanded execute call: the command is the one-line mono header (copy control at the trailing edge), and the captured stdout sits directly beneath it in the 11 pt mono viewport. No Command/Output caption is drawn; the status/exit footer closes the card.",
        BASH_SOURCES,
        app.theme.name,
        bash_guide(),
        vec![
            bounds_metric("Measured lane band"),
            metric("Content width", "728 pt (760 − 2 × 16 band)"),
            metric("Command header", "one line · 11 pt mono · right-clipped"),
            metric("Command → output", "6 pt · no section caption"),
            metric("Footer", "status: done · exit code: 0"),
            metric("Divider above footer", "1 pt · 8 pt above"),
            metric("Card padding", "12 / 12 / 16 / 12 pt"),
            metric("Viewport cap", "128 pt inner height, then scroll"),
        ],
        multi,
    ));

    let long = || {
        let output = "{\"id\":\"chat.completion\",\"object\":\"chat.completion\",\"created\":1767225600,\"model\":\"deepseek-chat\",\"choices\":[{\"index\":0,\"message\":{\"role\":\"assistant\",\"content\":\"The long line below is one captured stdout line; the card wraps it at the transcript width instead of clipping it at the card edge.\"},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":18432,\"completion_tokens\":512,\"total_tokens\":18944}}";
        let call = bash_call(output, 0, ToolCallStatus::Finished);
        bubble_for(app, call, ToolDisplayMode::Expanded, false, false, SPEC_WIDTH)
    };
    pages.push(make_page(
        "bash-output-wrapping",
        "Bash output",
        "Long line · wrapping",
        "One over-wide stdout line. The body is an inline flow at 11 pt mono, so the token wraps inside the card's content width; the card viewport is capped and scrolls vertically when the output is taller.",
        BASH_SOURCES,
        app.theme.name,
        bash_guide(),
        vec![
            bounds_metric("Measured lane band"),
            metric("Content width", "728 pt (760 − 2 × 16 band)"),
            metric("Wrap", "InlineText at card content width"),
            metric("Body type", "11 pt mono · line 16"),
            metric("Card content", "700 pt (728 − 12 − 16 padding)"),
            metric("Viewport", "128 pt max · Scrollable::Vertical"),
            metric("Footer", "status: done · exit code: 0"),
        ],
        long,
    ));

    let stderr = || {
        let call = bash_call_streams("test pane::row_007 ... FAILED", "thread 'pane::row_007' panicked at crates/goble-ui/src/elements/chat_content/tool_body.rs:214:\nassertion `left == right` failed\n  left: 236.0\n right: 240.0\nerror: test failed, to rerun pass `-p goble-ui --lib`", 101, ToolCallStatus::Error);
        bubble_for(app, call, ToolDisplayMode::Expanded, false, false, SPEC_WIDTH)
    };
    pages.push(make_page(
        "bash-output-stderr",
        "Bash output",
        "stderr + exit code · error",
        "The same command card after a failure: the command header stays one clipped line, stdout and stderr share the output block directly beneath it, and the footer states the failed status and exit code. No Command/Output/Stderr caption is drawn.",
        BASH_SOURCES,
        app.theme.name,
        bash_guide(),
        vec![
            bounds_metric("Measured lane band"),
            metric("Content width", "728 pt (760 − 2 × 16 band)"),
            metric("Status footer", "failed · Error token · exit code: 101"),
            metric("Output", "stdout + stderr · 11 pt mono"),
            metric("Header", "command clipped to one line"),
            metric("Viewport cap", "128 pt then scroll"),
        ],
        stderr,
    ));
}

const PLAN_SOURCES: &str = "crates/goble-ui/src/elements/chat_message_bubble/{plan_card,bubble}.rs · chat_content/{plan,cards}.rs";

fn plan_sample() -> ChatPlan {
    ChatPlan {
        key: "plan-catalog".into(),
        title: "Ship the chat component catalog".into(),
        description: "Render every chat component from its real builder, measure the painted bounds, and publish one annotated page per component/state in dark and light.".into(),
        steps: vec![
            PlanStep::done("Audit the real chat builders"),
            PlanStep::done("Wire the measurement guides"),
            PlanStep::in_progress("Render the catalog pages"),
            PlanStep::pending("Review dark and light pages"),
        ],
    }
}

fn work_thread_sample(running: bool) -> WorkThread {
    WorkThread::new(
        "work-thread-catalog",
        "2m 14s",
        vec![
            WorkStep::new("Audit the real chat builders", WorkStepStatus::Done),
            WorkStep::new("Wire the measurement guides", WorkStepStatus::Done),
            WorkStep::new(
                "Render the catalog pages",
                if running {
                    WorkStepStatus::Active
                } else {
                    WorkStepStatus::Done
                },
            ),
            WorkStep::new(
                if running { "Review dark and light pages" } else { "Publish the PDF" },
                if running {
                    WorkStepStatus::Pending
                } else {
                    WorkStepStatus::Done
                },
            ),
        ],
    )
}

fn build_plan_pages(app: &AppContext, pages: &mut Vec<CatalogPage>) {
    let card = || plan_card(app, &plan_sample(), SPEC_WIDTH);
    pages.push(make_page(
        "plan-card",
        "Plan · step card",
        "Fit width · rows only",
        "The card body is only the step rows: no title, description, status word or separator. It sizes to its longest step (max 560 pt) and stays left-aligned in the transcript; the chain header above owns the progress.",
        PLAN_SOURCES,
        app.theme.name,
        GuideSpec::full("14 / 400")
            .with_pad(12.0, 4.0)
            .with_edge()
            .with_radius(10.0),
        vec![
            bounds_metric("Measured plan card"),
            metric("Width", "content-fit · max 560 pt"),
            metric("Radius", "10 pt"),
            metric("Border", "1 pt Border"),
            metric("Padding", "12 horizontal · 4 vertical"),
            metric("Step text", "14 pt / 400 · line 22"),
            metric("Status marks", "16 pt · gap 10"),
            metric("Separators", "none"),
        ],
        card,
    ));

    let collapsed = || plan_chain_bubble(app, &plan_sample(), false, SPEC_WIDTH);
    pages.push(make_page(
        "plan-checklist-collapsed",
        "Plan · chain header",
        "Collapsed · progress",
        "The real plan run folded to its chain header: elapsed time, disclosure chevron, live status mark and the done/total step count. Clicking the header toggles the step list; the progress stays visible when collapsed.",
        PLAN_SOURCES,
        app.theme.name,
        GuideSpec::full("14 / 400")
            .with_pad(16.0, 10.0)
            .with_edge(),
        vec![
            bounds_metric("Measured lane band"),
            metric("Header type", "14 pt / 400 · line 22"),
            metric("Chevron", "12 pt"),
            metric("Plan mark", "16 pt · spinner/circled check/empty circle"),
            metric("Progress", "14 pt / 500 Text"),
            metric("Controls", "whole chain header toggles the step list"),
        ],
        collapsed,
    ));

    let expanded = || plan_chain_bubble(app, &plan_sample(), true, SPEC_WIDTH);
    pages.push(make_page(
        "plan-checklist-expanded",
        "Plan · steps expanded",
        "Expanded · step rows",
        "Opening the chain header reveals only the real step rows, with no header, title, description or rules between them: done circled check, active spinner, pending empty circle, all in one 16 pt mark column.",
        PLAN_SOURCES,
        app.theme.name,
        GuideSpec::full("14 / 400")
            .with_pad(16.0, 10.0)
            .with_edge(),
        vec![
            bounds_metric("Measured lane band"),
            metric("Card casing", "1 pt Border · radius 10"),
            metric("Card width", "content-fit · max 560 pt"),
            metric("Step row", "padding 3 · 22 pt line"),
            metric("Status mark", "16 pt · gap 10"),
            metric("Rules", "none between rows"),
            metric("Marks", "done circled check · active spinner · pending circle"),
        ],
        expanded,
    ));
}

const CHANGES_SOURCES: &str = "crates/goble-ui/src/views/chat_view/changed_files_card.rs · chat_typography.rs";

fn build_changes_pages(app: &AppContext, pages: &mut Vec<CatalogPage>) {
    let collapsed = || changes_card(app, &changed_files(), false, SPEC_WIDTH);
    pages.push(make_page(
        "changes-card-collapsed",
        "Changes card",
        "Collapsed · header",
        "The end-of-turn changes card folded to its header: “3 files changed”, the +added/−removed counts, the disclosure chevron and the Review action. The whole header is one click target.",
        CHANGES_SOURCES,
        app.theme.name,
        GuideSpec::full("14 / 500 · 13 / 400")
            .with_pad(16.0, 7.0)
            .with_edge()
            .with_radius(12.0),
        vec![
            bounds_metric("Measured changes card"),
            metric("Radius", "12 pt"),
            metric("Border", "1 pt"),
            metric("Header padding", "16 horizontal · 7 vertical"),
            metric("Title", "14 pt / 500 · line 20"),
            metric("Counts", "+Success / −Error · 13 pt"),
            metric("Review", "12 pt · radius 7 · 1 pt casing"),
        ],
        collapsed,
    ));

    let expanded = || changes_card(app, &changed_files(), true, SPEC_WIDTH);
    pages.push(make_page(
        "changes-card-expanded",
        "Changes card",
        "Expanded · file rows",
        "Expanding draws one real row per changed file: type icon, bold filename, tail-ellipsized directory path and the counts flush right, with a 1 pt rule between rows and the card's bottom radius intact.",
        CHANGES_SOURCES,
        app.theme.name,
        GuideSpec::full("13 / 400")
            .with_pad(16.0, 6.0)
            .with_edge()
            .with_radius(12.0),
        vec![
            bounds_metric("Measured changes card"),
            metric("Header", "same 16 / 7 band as collapsed"),
            metric("File row", "padding 16 / 6 · 20 pt line"),
            metric("Icon", "15 pt · 8 pt gap"),
            metric("Filename", "13 pt / 600 Text"),
            metric("Directory", "13 pt / 400 Muted · tail ellipsis"),
            metric("Counts", "13 pt · 6 pt between + and −"),
            metric("Rules", "1 pt between file rows"),
        ],
        expanded,
    ));
}

// ---------------------------------------------------------------------------
// Rendering + PDF
// ---------------------------------------------------------------------------

struct PdfPage {
    png: PathBuf,
    width: f32,
    height: f32,
}

fn render_pages(
    assets: &raster::PreviewAssets,
    app: &AppContext,
    pages: Vec<CatalogPage>,
    theme: &str,
    out_dir: &Path,
    pdf_pages: &mut Vec<PdfPage>,
) -> anyhow::Result<()> {
    for page in pages {
        let slug = page.slug.clone();
        let mut boxed: Box<dyn Element> = Box::new(page);
        let size = raster::layout_size(&mut boxed, vec2f(PAGE_WIDTH, 40000.0), app);
        let path = out_dir.join(format!("{slug}-{theme}.png"));
        let commands = raster::render_commands(&mut boxed, vec2f(PAGE_WIDTH, 40000.0), app);
        raster::rasterize_to_png(assets, app, &commands, size, 2.0, None, &path)?;
        // The page's own title is painted on the image; keep one line for the
        // PDF metadata and the index.
        pdf_pages.push(PdfPage {
            png: path,
            width: size.x,
            height: size.y,
        });
    }
    Ok(())
}

fn pdf_escape(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('(', "\\(")
        .replace(')', "\\)")
}

fn write_pdf(pages: &[PdfPage], out: &Path) -> anyhow::Result<()> {
    let mut objects: Vec<Option<Vec<u8>>> = Vec::new();
    // 1 catalog, 2 pages, 3 info; then page/content/image triples.
    objects.push(Some(b"<< /Type /Catalog /Pages 2 0 R >>".to_vec()));
    objects.push(None); // pages tree, filled after the page objects exist
    let info = format!(
        "<< /Title ({}) /Author (Goble) /Subject (Chat component catalog, measured) /Creator (goble-app component_catalog -- chat) /Producer (Goble PDF writer) >>",
        pdf_escape("Goble chat component catalog")
    );
    objects.push(Some(info.into_bytes()));

    let mut kids: Vec<String> = Vec::new();
    for (index, page) in pages.iter().enumerate() {
        let page_id = 4 + index * 3;
        let content_id = page_id + 1;
        let image_id = page_id + 2;
        kids.push(format!("{page_id} 0 R"));

        let page_h = PDF_WIDTH * (page.height / page.width).max(0.01);
        let content = format!(
            "q\n{:.4} 0 0 {:.4} 0 0 cm\n/Im0 Do\nQ\n",
            PDF_WIDTH, page_h
        );
        objects.push(Some(
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {:.4} {:.4}] /Resources << /XObject << /Im0 {image_id} 0 R >> >> /Contents {content_id} 0 R >>",
                PDF_WIDTH, page_h
            )
            .into_bytes(),
        ));
        objects.push(Some(
            format!(
                "<< /Length {} >>\nstream\n{}endstream",
                content.len(),
                content
            )
            .into_bytes(),
        ));

        let img = image::open(&page.png)
            .with_context(|| format!("open page image {}", page.png.display()))?
            .to_rgb8();
        let (w, h) = (img.width(), img.height());
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(img.as_raw())?;
        let data = encoder.finish()?;
        let mut stream = format!(
            "<< /Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode /Length {} >>\nstream\n",
            data.len()
        )
        .into_bytes();
        stream.extend_from_slice(&data);
        stream.extend_from_slice(b"\nendstream");
        objects.push(Some(stream));
    }

    let kids = kids.join(" ");
    objects[1] = Some(format!("<< /Type /Pages /Count {} /Kids [{}] >>", pages.len(), kids).into_bytes());

    let mut buf: Vec<u8> = Vec::new();
    buf.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");
    let mut offsets = vec![0usize; objects.len() + 1];
    for (index, object) in objects.iter().enumerate() {
        let id = index + 1;
        offsets[id] = buf.len();
        buf.extend_from_slice(format!("{id} 0 obj\n").as_bytes());
        buf.extend_from_slice(object.as_ref().expect("object filled"));
        buf.extend_from_slice(b"\nendobj\n");
    }
    let xref = buf.len();
    buf.extend_from_slice(format!("xref\n0 {}\n", objects.len() + 1).as_bytes());
    buf.extend_from_slice(b"0000000000 65535 f \n");
    for id in 1..=objects.len() {
        buf.extend_from_slice(format!("{:010} 00000 n \n", offsets[id]).as_bytes());
    }
    buf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R /Info 3 0 R >>\nstartxref\n{}\n%%EOF\n",
            objects.len() + 1,
            xref
        )
        .as_bytes(),
    );
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(out, &buf)?;
    Ok(())
}

pub fn generate(assets: &raster::PreviewAssets) -> anyhow::Result<()> {
    let out_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../")
        .join(OUT_DIR);
    std::fs::create_dir_all(&out_dir)?;
    let only = std::env::args().nth(2);
    let mut pdf_pages = Vec::new();

    // Dark first, to learn the page count for the folio.
    let dark_app = AppContext {
        theme: Theme::dark(),
        ..AppContext::default()
    };
    let mut dark_pages = build_pages(&dark_app);
    if let Some(filter) = &only {
        dark_pages.retain(|page| page.slug.starts_with(filter.as_str()));
    }
    let total = dark_pages.len() * 2;
    for (index, page) in dark_pages.iter_mut().enumerate() {
        page.number = index + 1;
        page.total = total;
    }
    render_pages(assets, &dark_app, dark_pages, "dark", &out_dir, &mut pdf_pages)?;

    let light_app = AppContext {
        theme: Theme::light(),
        ..AppContext::default()
    };
    let mut light_pages = build_pages(&light_app);
    if let Some(filter) = &only {
        light_pages.retain(|page| page.slug.starts_with(filter.as_str()));
    }
    for (index, page) in light_pages.iter_mut().enumerate() {
        page.number = total / 2 + index + 1;
        page.total = total;
    }
    render_pages(assets, &light_app, light_pages, "light", &out_dir, &mut pdf_pages)?;

    let pdf = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../")
        .join(PDF_PATH);
    write_pdf(&pdf_pages, &pdf)?;
    println!("wrote {} ({} pages)", pdf.display(), pdf_pages.len());
    Ok(())
}
