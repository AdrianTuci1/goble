//! Inline credential-request cards in the transcript.
//!
//! An agent that needs an environment variable or GitHub repository access
//! calls the `request_credential` tool. That call is not another tool row: it
//! is this card, drawn where the request happened. The card is deliberately
//! narrower than the conversation column (the reference's roughly 540 pt) and
//! left aligned, so it reads as a note in the transcript rather than as another
//! full-width message or a composer.
//!
//! The card is data-driven: [`CredentialRequest::from_tool_call`] reads the
//! call's own arguments and result, and the host supplies whether the requested
//! credential is already in the environment (so a saved `MODAL_TOKEN_ID` or a
//! connected GitHub token turns the card into its done state and takes the
//! request action away).

use std::cell::RefCell;
use std::rc::Rc;

use goble_core::harness::ToolCallStatus;

use crate::color::ColorU;
use crate::elements::chat_content::ToolCall;
use crate::elements::chat_typography;
use crate::elements::conversation_list_item::clamp_to_lines;
use crate::elements::{
    AppContext, Border, Button, ButtonVariant, Container, CrossAxisAlignment, EdgeInsets, Element,
    EventContext, Expanded, Flex, Icon, LayoutContext, MainAxisSize, PaintContext, Point,
    SizeConstraint, Text,
};
use crate::event::DispatchedEvent;
use crate::geometry::{vec2f, Vector2F};
use crate::platform::text_atlas::{measure_text_family, FontWeight};
use crate::theme::{ColorToken, FontFamily};

/// The widest a card grows, in points: the reference's comfortable inline card
/// width, never the chat/composer width.
pub const CREDENTIAL_CARD_MAX_WIDTH: f32 = 540.0;

const CARD_RADIUS: f32 = 12.0;
const HAIRLINE: f32 = 1.0;
const PAD_X: f32 = 16.0;
const PAD_Y: f32 = 14.0;
const ICON_SIZE: f32 = 18.0;
const ICON_GAP: f32 = 10.0;
const ROW_GAP: f32 = 6.0;
const ACTION_GAP: f32 = 16.0;
const TITLE_SIZE: f32 = 14.0;
const TITLE_LINE: f32 = 20.0;
const META_SIZE: f32 = 12.0;
const META_LINE: f32 = 18.0;
const DESCRIPTION_SIZE: f32 = 13.0;
const DESCRIPTION_LINE: f32 = 20.0;
const ACTION_INK: ColorU = ColorU::new(0xff, 0xff, 0xff, 0xff);

/// What the agent asked the user to provide.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CredentialKind {
    /// An environment variable, e.g. `MODAL_TOKEN_ID`.
    EnvSecret,
    /// A GitHub account connection.
    GitHub,
}

impl CredentialKind {
    fn icon(self) -> &'static str {
        match self {
            Self::EnvSecret => "shield-lock",
            Self::GitHub => "github",
        }
    }

    /// The label the done state shows.
    fn done_label(self) -> &'static str {
        match self {
            Self::EnvSecret => "Added",
            Self::GitHub => "Connected",
        }
    }

    /// The request action's label.
    fn action_label(self) -> &'static str {
        match self {
            Self::EnvSecret => "Add env secret",
            Self::GitHub => "Add GitHub",
        }
    }
}

/// Where an environment secret belongs. The card states it in its meta line
/// and the host routes the add flow to the matching scope.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CredentialScope {
    Global,
    /// A named project/group, e.g. `[groups.production]`.
    Project(String),
}

impl CredentialScope {
    fn label(&self) -> String {
        match self {
            Self::Global => "Global".to_string(),
            Self::Project(name) if name.trim().is_empty() => "Project".to_string(),
            Self::Project(name) => format!("Project · {name}"),
        }
    }
}

/// One credential request parsed from the agent's tool event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CredentialRequest {
    /// The tool call's id: the app uses it for keyboard focus.
    pub id: String,
    pub kind: CredentialKind,
    /// The card's title, e.g. `Modal Token ID` or `GitHub`.
    pub title: String,
    /// The environment variable's name, without `$`.
    pub variable: Option<String>,
    pub scope: CredentialScope,
    /// The card's body. For GitHub this is the subtitle.
    pub description: String,
    /// Whether the tool's own result already says the credential was added or
    /// connected. A requested card carries `false` until the host reports it.
    pub satisfied: bool,
}

impl CredentialRequest {
    /// Parse one tool call. Only credential-request tools yield a card; every
    /// other call is ignored. Both a generic `request_credential` (with a
    /// `kind` argument) and the direct `request_env_secret` /
    /// `request_github_access` spellings are understood, so a harness that
    /// names the request after its subject still drives the card.
    pub fn from_tool_call(call: &ToolCall) -> Option<Self> {
        let name = call.name.to_lowercase();
        let direct = match name.as_str() {
            "request_env_secret" | "request_environment_secret" => Some(CredentialKind::EnvSecret),
            "request_github_access" | "request_github" | "connect_github" => {
                Some(CredentialKind::GitHub)
            }
            "request_credential" | "request_secret" | "request_access" => None,
            _ => return None,
        };
        let arguments: serde_json::Value = if call.arguments.trim().is_empty() {
            serde_json::Value::Null
        } else {
            serde_json::from_str(&call.arguments).unwrap_or(serde_json::Value::Null)
        };
        let kind = direct.or_else(|| kind_from_arguments(&arguments, &name))?;
        let variable = string_argument(&arguments, &["variable", "key", "name", "env", "env_var"])
            .map(|value| value.trim().trim_start_matches('$').to_string())
            .filter(|value| !value.is_empty());
        let scope = scope_from_arguments(&arguments);
        let description = string_argument(
            &arguments,
            &["description", "reason", "detail", "prompt", "subtitle"],
        )
        .unwrap_or_else(|| default_description(kind));
        let title = string_argument(&arguments, &["title", "label"])
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| {
                if kind == CredentialKind::GitHub {
                    "GitHub".to_string()
                } else {
                    variable
                        .clone()
                        .unwrap_or_else(|| "Environment secret".to_string())
                }
            });
        Some(Self {
            id: call.id.clone(),
            kind,
            title,
            variable,
            scope,
            description,
            satisfied: result_satisfied(call),
        })
    }

    /// The meta line under an environment secret's title. GitHub has no meta
    /// line: its subtitle is the body.
    pub fn meta(&self) -> Option<String> {
        match self.kind {
            CredentialKind::GitHub => None,
            CredentialKind::EnvSecret => {
                let variable = self
                    .variable
                    .as_deref()
                    .map(|variable| format!("${variable}"))
                    .unwrap_or_else(|| "Environment Variable".to_string());
                Some(format!(
                    "Environment Variable · {variable} · {}",
                    self.scope.label()
                ))
            }
        }
    }

    pub fn action_label(&self) -> &'static str {
        self.kind.action_label()
    }

    pub fn done_label(&self) -> &'static str {
        self.kind.done_label()
    }

    /// Whether the host's environment already holds what the card requests.
    pub fn is_satisfied(&self, environment: &CredentialEnvironment) -> bool {
        if self.satisfied {
            return true;
        }
        match self.kind {
            CredentialKind::GitHub => environment.github_connected,
            CredentialKind::EnvSecret => self
                .variable
                .as_deref()
                .is_some_and(|variable| environment.env_keys.iter().any(|key| key == variable)),
        }
    }

    /// The app-level action a click or Enter reports.
    pub fn action(&self) -> CredentialAction {
        match self.kind {
            CredentialKind::GitHub => CredentialAction::ConnectGitHub,
            CredentialKind::EnvSecret => CredentialAction::AddEnvironmentSecret {
                variable: self.variable.clone(),
                title: self.title.clone(),
                scope: self.scope.clone(),
            },
        }
    }
}

fn kind_from_arguments(arguments: &serde_json::Value, name: &str) -> Option<CredentialKind> {
    let kind = string_argument(arguments, &["kind", "type", "credential", "provider"])
        .unwrap_or_default()
        .to_lowercase();
    if kind.contains("github") || kind.contains("repo") || name.contains("github") {
        return Some(CredentialKind::GitHub);
    }
    if kind.contains("env")
        || kind.contains("secret")
        || kind.contains("variable")
        || kind.contains("token")
    {
        return Some(CredentialKind::EnvSecret);
    }
    None
}

fn scope_from_arguments(arguments: &serde_json::Value) -> CredentialScope {
    let scope = string_argument(arguments, &["scope", "level"]).unwrap_or_default();
    let scope = scope.trim().to_lowercase();
    if scope.starts_with("project") || scope.starts_with("group") {
        let name = string_argument(arguments, &["project", "group", "scope_name"])
            .or_else(|| {
                scope
                    .strip_prefix("project:")
                    .or_else(|| scope.strip_prefix("group:"))
                    .map(str::to_string)
            })
            .map(|name| name.trim().to_string())
            .filter(|name| !name.is_empty())
            .unwrap_or_default();
        CredentialScope::Project(name)
    } else {
        CredentialScope::Global
    }
}

fn default_description(kind: CredentialKind) -> String {
    match kind {
        CredentialKind::GitHub => {
            "Access and clone GitHub repositories in remote projects. Connect your account to continue."
                .to_string()
        }
        CredentialKind::EnvSecret => {
            "This value is needed to run the task in your environment. Add it once and the agent can continue."
                .to_string()
        }
    }
}

fn string_argument(arguments: &serde_json::Value, names: &[&str]) -> Option<String> {
    names.iter().find_map(|name| {
        arguments
            .get(*name)
            .and_then(|value| value.as_str())
            .map(str::to_string)
    })
}

/// Whether the tool's result says the request is already fulfilled. Only an
/// explicit `added`/`connected`/`saved` flag (or a sentence that starts with
/// it) counts: a finished request does not by itself mean the user answered.
fn result_satisfied(call: &ToolCall) -> bool {
    if !matches!(
        call.status,
        ToolCallStatus::Finished | ToolCallStatus::Running
    ) {
        return false;
    }
    let Some(result) = call.result.as_deref() else {
        return false;
    };
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(result) {
        for key in ["added", "connected", "saved"] {
            if value.get(key).and_then(|flag| flag.as_bool()) == Some(true) {
                return true;
            }
        }
        if let Some(status) = value.get("status").and_then(|status| status.as_str()) {
            if matches!(
                status.to_lowercase().as_str(),
                "added" | "connected" | "saved"
            ) {
                return true;
            }
        }
    }
    let lower = result.trim().to_lowercase();
    lower.starts_with("added") || lower.starts_with("connected") || lower.starts_with("saved")
}

/// What the host knows about stored credentials this frame, so a card whose
/// request is already satisfied shows its done state without asking again.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CredentialEnvironment {
    /// Environment-variable keys/names and network-secret placeholder names.
    pub env_keys: Vec<String>,
    /// Whether a GitHub token is stored.
    pub github_connected: bool,
}

impl CredentialEnvironment {
    pub fn new(
        env_keys: impl IntoIterator<Item = impl Into<String>>,
        github_connected: bool,
    ) -> Self {
        Self {
            env_keys: env_keys.into_iter().map(Into::into).collect(),
            github_connected,
        }
    }
}

/// The gesture a card reports to the app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CredentialAction {
    AddEnvironmentSecret {
        variable: Option<String>,
        title: String,
        scope: CredentialScope,
    },
    ConnectGitHub,
}

/// The app callback a card's action reports through.
pub type CredentialActionCallback = Rc<RefCell<dyn FnMut(CredentialAction)>>;

/// One inline credential card. Build it from a [`CredentialRequest`]; the
/// caller passes whether the request is already satisfied.
pub struct CredentialCard {
    request: CredentialRequest,
    satisfied: bool,
    focused: bool,
    keys_enabled: bool,
    on_action: Option<Rc<RefCell<dyn FnMut()>>>,
    root: Option<Box<dyn Element>>,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl CredentialCard {
    pub fn new(request: CredentialRequest, satisfied: bool) -> Self {
        Self {
            request,
            satisfied,
            focused: false,
            keys_enabled: true,
            on_action: None,
            root: None,
            size: None,
            origin: None,
        }
    }

    pub fn with_on_action<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_action = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Draw the focus ring and let Enter/Space fire the action. The app owns
    /// the flag, so a Tab focus survives the per-frame rebuild.
    pub fn with_focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    /// Whether the card's own keys are live. Off while the composer or another
    /// surface owns the keyboard.
    pub fn with_keys_enabled(mut self, enabled: bool) -> Self {
        self.keys_enabled = enabled;
        self
    }

    /// Box this card as the element tree expects it.
    pub fn finish(self) -> Box<dyn Element> {
        Box::new(self)
    }

    fn build(&self, app: &AppContext) -> Box<dyn Element> {
        let icon_color = app.theme.color(ColorToken::Muted);
        let header = Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(ICON_GAP)
            .with_child(
                Icon::new(self.request.kind.icon())
                    .with_size(ICON_SIZE)
                    .with_color(icon_color)
                    .finish(),
            )
            .with_child(
                Expanded::new(
                    ClampedText::new(
                        self.request.title.clone(),
                        TITLE_SIZE,
                        TITLE_LINE / TITLE_SIZE,
                        1,
                        FontWeight::SemiBold,
                        chat_typography::chat_font(app),
                        app.theme.color(ColorToken::Text),
                    )
                    .finish(),
                )
                .finish(),
            )
            .finish();

        // The LEFT column owns the whole request: the icon + title row, the
        // meta line and the description. The action lives in its own RIGHT
        // column, aligned to the top of the card beside the title row, so it
        // never sits under the description.
        let mut details = Flex::column()
            .with_main_axis_size(MainAxisSize::Min)
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_spacing(ROW_GAP)
            .with_child(header);

        if let Some(meta) = self.request.meta() {
            details = details.with_child(
                ClampedText::new(
                    meta,
                    META_SIZE,
                    META_LINE / META_SIZE,
                    1,
                    FontWeight::Regular,
                    chat_typography::chat_font(app),
                    app.theme.color(ColorToken::Muted),
                )
                .finish(),
            );
        }

        let description_lines = match self.request.kind {
            CredentialKind::EnvSecret => 3,
            CredentialKind::GitHub => 1,
        };
        details = details.with_child(
            ClampedText::new(
                self.request.description.clone(),
                DESCRIPTION_SIZE,
                DESCRIPTION_LINE / DESCRIPTION_SIZE,
                description_lines,
                FontWeight::Regular,
                chat_typography::chat_font(app),
                app.theme.color(ColorToken::Muted),
            )
            .finish(),
        );

        let left = Expanded::new(details.finish()).finish();

        // The done state is the second column's only content: a quiet muted
        // label, no check glyph or success colour, and no second "Added"
        // anywhere else on the card.
        let action = if self.satisfied {
            Text::new(self.request.done_label())
                .with_font_family(chat_typography::chat_font(app))
                .with_font_size(12.0)
                .with_line_height(1.4)
                .with_weight(FontWeight::Medium)
                .with_theme_color(ColorToken::Muted, app)
                .finish()
        } else {
            let action = self.on_action.clone();
            Button::new(
                Text::new(self.request.action_label())
                    .with_color(ACTION_INK)
                    .with_font_family(chat_typography::chat_font(app))
                    .with_font_size(13.0)
                    .with_weight(FontWeight::Medium)
                    .finish(),
            )
            .with_variant(ButtonVariant::Primary)
            .with_pill_radius()
            .with_primary_color(crate::elements::live_accent(app))
            .with_on_click(move || {
                if let Some(callback) = action.as_ref() {
                    (callback.borrow_mut())();
                }
            })
            .finish()
        };
        let right = Flex::column()
            .with_main_axis_size(MainAxisSize::Min)
            .with_cross_axis_alignment(CrossAxisAlignment::End)
            .with_child(action)
            .finish();

        let column = Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Start)
            .with_spacing(ACTION_GAP)
            .with_child(left)
            .with_child(right)
            .finish();

        let body = Container::new(column)
            .with_padding(EdgeInsets::new(PAD_X, PAD_Y, PAD_X, PAD_Y))
            .finish();

        let border_color = if self.focused {
            app.theme.color(ColorToken::Focus)
        } else {
            app.theme.color(ColorToken::Border)
        };
        // The environment-secret request is the reference's "grey inside"
        // card: a raised neutral surface against the transcript. The GitHub
        // request is the same card outline with no fill at all, so the
        // transcript shows through and only the hairline frames it.
        let background = match self.request.kind {
            CredentialKind::EnvSecret => {
                crate::elements::Fill::Solid(app.theme.color(ColorToken::SurfaceRaised))
            }
            CredentialKind::GitHub => crate::elements::Fill::None,
        };
        Container::new(body)
            .with_background(background)
            .with_border(
                Border::all(if self.focused { 2.0 } else { HAIRLINE })
                    .with_border_color(border_color),
            )
            .with_corner_radius(CARD_RADIUS)
            .finish()
    }

    fn fire_action(&self) {
        if self.satisfied {
            return;
        }
        if let Some(callback) = self.on_action.as_ref() {
            (callback.borrow_mut())();
        }
    }
}

impl Element for CredentialCard {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        if self.root.is_none() {
            self.root = Some(self.build(app));
        }
        let size = self.root.as_mut().unwrap().layout(constraint, ctx, app);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        if let Some(root) = self.root.as_mut() {
            root.paint(origin, ctx, app);
        }
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }

    fn dispatch_event(
        &mut self,
        event: &DispatchedEvent,
        ctx: &mut EventContext,
        app: &AppContext,
    ) -> bool {
        if self.keys_enabled && self.focused {
            if let DispatchedEvent::KeyDown { key, modifiers } = event {
                if !modifiers.ctrl
                    && !modifiers.command
                    && !modifiers.alt
                    && matches!(key.as_str(), "Enter" | " " | "Space")
                {
                    self.fire_action();
                    return true;
                }
            }
        }
        // The action is the button's own click target; the rest of the card
        // is read-only text, so a press on the description can select it
        // without opening the add flow.
        if let Some(root) = self.root.as_mut() {
            root.dispatch_event(event, ctx, app)
        } else {
            false
        }
    }
}

/// One run of text clamped to a line budget with an ellipsis. The card is
/// measured at its real lane width, so a long title or meta ends in `…`
/// instead of painting over the row below it.
struct ClampedText {
    text: String,
    rendered: String,
    font_size: f32,
    line_height: f32,
    max_lines: usize,
    weight: FontWeight,
    family: FontFamily,
    color: ColorU,
    wrap_width: f32,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl ClampedText {
    fn new(
        text: impl Into<String>,
        font_size: f32,
        line_height: f32,
        max_lines: usize,
        weight: FontWeight,
        family: FontFamily,
        color: ColorU,
    ) -> Self {
        let text = text.into();
        Self {
            rendered: text.clone(),
            text,
            font_size,
            line_height,
            max_lines,
            weight,
            family,
            color,
            wrap_width: f32::INFINITY,
            size: None,
            origin: None,
        }
    }
}

impl Element for ClampedText {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        _ctx: &mut LayoutContext,
        _app: &AppContext,
    ) -> Vector2F {
        let width = constraint.max.x.max(0.0);
        self.wrap_width = width;
        self.rendered = clamp_to_lines(
            &self.text,
            self.font_size,
            self.line_height,
            width,
            self.max_lines,
        );
        let mut size = measure_text_family(
            &self.rendered,
            self.font_size,
            self.line_height,
            width,
            self.weight,
            self.family,
            false,
        );
        size.x = size.x.max(constraint.min.x).min(constraint.max.x);
        size.y = size.y.max(constraint.min.y).min(constraint.max.y);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, _app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let Some(renderer) = ctx.renderer.as_mut() else {
            return;
        };
        renderer.draw_text_with_font(
            origin,
            self.rendered.clone(),
            self.font_size,
            self.color,
            self.wrap_width,
            self.line_height,
            self.weight,
            self.family,
            false,
        );
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::elements::EventContext;
    use crate::render::{RenderCommand, Renderer};
    use crate::test_util::render_element;
    use crate::theme::Theme;
    use goble_core::harness::ToolCallStatus;

    fn call(name: &str, arguments: &str, result: Option<&str>) -> ToolCall {
        ToolCall {
            id: "call-1".to_string(),
            name: name.to_string(),
            arguments: arguments.to_string(),
            status: if result.is_some() {
                ToolCallStatus::Finished
            } else {
                ToolCallStatus::Running
            },
            result: result.map(str::to_string),
            diff: None,
        }
    }

    fn env_request() -> CredentialRequest {
        CredentialRequest {
            id: "env-1".to_string(),
            kind: CredentialKind::EnvSecret,
            title: "Modal Token ID".to_string(),
            variable: Some("MODAL_TOKEN_ID".to_string()),
            scope: CredentialScope::Global,
            description: "Modal needs this token to run the training job on a GPU. Add it once so the agent can continue without putting the value in the chat.".to_string(),
            satisfied: false,
        }
    }

    fn github_request() -> CredentialRequest {
        CredentialRequest {
            id: "gh-1".to_string(),
            kind: CredentialKind::GitHub,
            title: "GitHub".to_string(),
            variable: None,
            scope: CredentialScope::Global,
            description: "Access and clone GitHub repositories in remote projects. Connect your account to continue.".to_string(),
            satisfied: false,
        }
    }

    fn texts(commands: &[RenderCommand]) -> Vec<String> {
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    fn icons(commands: &[RenderCommand]) -> Vec<String> {
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawIcon { name, .. } => Some(name.clone()),
                _ => None,
            })
            .collect()
    }

    fn commands_for(card: CredentialCard, width: f32) -> Vec<RenderCommand> {
        let app = AppContext::default();
        render_element(&mut card.finish(), vec2f(width, 500.0), &app)
    }

    #[test]
    fn a_request_tool_call_parses_to_the_card_it_draws() {
        let env = call(
            "request_credential",
            r#"{"kind":"environment_variable","title":"Modal Token ID","variable":"MODAL_TOKEN_ID","scope":"global","description":"Needed to deploy."}"#,
            None,
        );
        let request = CredentialRequest::from_tool_call(&env).expect("an env request");
        assert_eq!(request.kind, CredentialKind::EnvSecret);
        assert_eq!(request.title, "Modal Token ID");
        assert_eq!(request.variable.as_deref(), Some("MODAL_TOKEN_ID"));
        assert_eq!(
            request.meta().as_deref(),
            Some("Environment Variable · $MODAL_TOKEN_ID · Global")
        );

        let github = call(
            "request_github_access",
            r#"{"description":"Clone the repo."}"#,
            None,
        );
        let request = CredentialRequest::from_tool_call(&github).expect("a GitHub request");
        assert_eq!(request.kind, CredentialKind::GitHub);
        assert_eq!(request.title, "GitHub");
        assert_eq!(request.description, "Clone the repo.");

        let ordinary = call("read_file", r#"{"path":"src/lib.rs"}"#, None);
        assert!(CredentialRequest::from_tool_call(&ordinary).is_none());
    }

    #[test]
    fn an_added_or_connected_result_stops_the_request() {
        let added = call(
            "request_credential",
            r#"{"kind":"environment_variable","variable":"MODAL_TOKEN_ID"}"#,
            Some(r#"{"added":true}"#),
        );
        assert!(CredentialRequest::from_tool_call(&added).unwrap().satisfied);

        let connected = call(
            "request_credential",
            r#"{"kind":"github"}"#,
            Some("Connected as @octocat"),
        );
        assert!(
            CredentialRequest::from_tool_call(&connected)
                .unwrap()
                .satisfied
        );
    }

    #[test]
    fn the_env_card_draws_the_shield_title_meta_description_and_accent_action() {
        let mut app = AppContext::default();
        app.theme.custom_accent = Some(ColorU::hex(0x8b5cf6));
        let mut card = CredentialCard::new(env_request(), false);
        let commands = render_element(&mut card.finish(), vec2f(540.0, 500.0), &app);
        let texts = texts(&commands);
        for expected in [
            "Modal Token ID",
            "Environment Variable · $MODAL_TOKEN_ID · Global",
            "Add env secret",
        ] {
            assert!(
                texts.iter().any(|text| text == expected),
                "draws {expected:?}: {texts:?}"
            );
        }
        assert!(
            texts
                .iter()
                .any(|text| text.contains("Modal needs this token")),
            "the description is drawn: {texts:?}"
        );
        assert!(
            icons(&commands).iter().any(|icon| icon == "shield-lock"),
            "the env card leads with the shield: {:?}",
            icons(&commands)
        );
        let accent = crate::elements::live_accent(&app);
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::FillRect { color, .. } if *color == accent
            )),
            "the action uses the live Appearance accent, not a hardcoded colour"
        );
    }

    #[test]
    fn the_github_card_draws_the_mark_title_subtitle_and_add_github() {
        let app = AppContext::default();
        let mut card = CredentialCard::new(github_request(), false);
        let commands = render_element(&mut card.finish(), vec2f(540.0, 500.0), &app);
        let texts = texts(&commands);
        for expected in ["GitHub", "Add GitHub"] {
            assert!(
                texts.iter().any(|text| text == expected),
                "draws {expected:?}: {texts:?}"
            );
        }
        assert!(
            texts
                .iter()
                .any(|text| text.contains("Access and clone GitHub repositories")),
            "the subtitle is drawn: {texts:?}"
        );
        assert!(
            icons(&commands).iter().any(|icon| icon == "github"),
            "the GitHub mark is drawn: {:?}",
            icons(&commands)
        );
        assert!(
            !texts.iter().any(|text| text == "Add env secret"),
            "the GitHub card uses its own action"
        );
    }

    /// The two cards share one frame — same hairline, radius, padding and
    /// typography — but only the environment secret is filled. In dark and
    /// light, and in both the requesting and already-added states, the secret
    /// keeps the raised grey interior and GitHub stays transparent with only
    /// its border on the transcript.
    #[test]
    fn the_secret_card_is_grey_inside_and_the_github_card_is_border_only() {
        for theme in [Theme::dark(), Theme::light()] {
            let app = AppContext {
                theme,
                ..AppContext::default()
            };
            let theme_name = app.theme.name;
            for satisfied in [false, true] {
                for (label, request) in [("secret", env_request()), ("github", github_request())] {
                    let mut card = CredentialCard::new(request.clone(), satisfied);
                    let commands = render_element(&mut card.finish(), vec2f(540.0, 500.0), &app);
                    let card = card_rect(&commands);

                    // One hairline, in the border token, on the standard radius.
                    let (width, color) = card_outline(&commands, card);
                    assert!(
                        (width - HAIRLINE).abs() < 0.01,
                        "{label}/{theme_name}: the card keeps a 1 pt border, got {width}"
                    );
                    assert_eq!(
                        color,
                        app.theme.color(ColorToken::Border),
                        "{label}/{theme_name}: the inactive border is the quiet border token"
                    );
                    let radius = commands
                        .iter()
                        .find_map(|command| match command {
                            RenderCommand::StrokeRect {
                                rect,
                                corner_radius,
                                ..
                            } if rect == &card => Some(*corner_radius),
                            _ => None,
                        })
                        .unwrap();
                    assert!(
                        (radius - CARD_RADIUS).abs() < 0.01,
                        "{label}/{theme_name}: the card keeps the standard radius"
                    );

                    // Only the environment secret paints the card's interior.
                    let fills: Vec<ColorU> = commands
                        .iter()
                        .filter_map(|command| match command {
                            RenderCommand::FillRect {
                                rect,
                                color,
                                corner_radius,
                            } if rect == &card && (corner_radius - CARD_RADIUS).abs() < 0.01 => {
                                Some(*color)
                            }
                            _ => None,
                        })
                        .collect();
                    if request.kind == CredentialKind::EnvSecret {
                        assert_eq!(
                            fills,
                            vec![app.theme.color(ColorToken::SurfaceRaised)],
                            "{label}/{theme_name}: the secret is filled with the raised grey surface"
                        );
                        assert_ne!(
                            fills[0],
                            app.theme.color(ColorToken::ContentBg),
                            "{label}/{theme_name}: the secret interior is distinct from the transcript"
                        );
                    } else {
                        assert!(
                            fills.is_empty(),
                            "{label}/{theme_name}: the GitHub card has no interior fill, got {fills:?}"
                        );
                    }

                    // The same inner padding on both cards: the title starts at
                    // the padded top, and the description at the padded left.
                    let title_top = commands
                        .iter()
                        .find_map(|command| match command {
                            RenderCommand::DrawText { origin, text, .. }
                                if text == &request.title =>
                            {
                                Some(origin.y)
                            }
                            _ => None,
                        })
                        .unwrap_or_else(|| panic!("{label}/{theme_name}: title is drawn"));
                    assert!(
                        (title_top - (card.min_y() + PAD_Y)).abs() < 0.01,
                        "{label}/{theme_name}: the title starts at the card's top padding, {title_top} vs {}",
                        card.min_y() + PAD_Y
                    );
                    let description_prefix: String = request.description.chars().take(20).collect();
                    let (description_origin, description_size, description_weight) = commands
                        .iter()
                        .find_map(|command| match command {
                            RenderCommand::DrawText {
                                origin,
                                text,
                                font_size,
                                font_weight,
                                ..
                            } if text.starts_with(&description_prefix) => {
                                Some((*origin, *font_size, *font_weight))
                            }
                            _ => None,
                        })
                        .unwrap_or_else(|| panic!("{label}/{theme_name}: description is drawn"));
                    assert!(
                        (description_origin.x - (card.min_x() + PAD_X)).abs() < 0.01,
                        "{label}/{theme_name}: the description starts at the card's left padding"
                    );
                    assert!(
                        (description_size - DESCRIPTION_SIZE).abs() < 0.01
                            && description_weight == FontWeight::Regular,
                        "{label}/{theme_name}: the description keeps the card's typography"
                    );

                    // The action stays the same live-accent pill while the
                    // request is open, and disappears once it is satisfied.
                    let accent = crate::elements::live_accent(&app);
                    let action_fills: Vec<(crate::geometry::RectF, f32)> = commands
                        .iter()
                        .filter_map(|command| match command {
                            RenderCommand::FillRect {
                                rect,
                                color,
                                corner_radius,
                            } if *color == accent => Some((*rect, *corner_radius)),
                            _ => None,
                        })
                        .collect();
                    assert_eq!(
                        action_fills.len(),
                        usize::from(!satisfied),
                        "{label}/{theme_name}: the accent action is unchanged by the fill"
                    );
                    if let Some((rect, radius)) = action_fills.first() {
                        assert!(
                            (radius - rect.height() / 2.0).abs() < 0.01,
                            "{label}/{theme_name}: the action is a full pill ({radius} vs half of {})",
                            rect.height()
                        );
                    }
                }
            }
        }
    }

    fn card_rect(commands: &[RenderCommand]) -> crate::geometry::RectF {
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::StrokeRect {
                    rect,
                    corner_radius,
                    ..
                } if (*corner_radius - CARD_RADIUS).abs() < 0.01 => Some(*rect),
                _ => None,
            })
            .max_by(|a, b| (a.width() * a.height()).total_cmp(&(b.width() * b.height())))
            .expect("the credential card draws its frame")
    }

    fn card_outline(commands: &[RenderCommand], card: crate::geometry::RectF) -> (f32, ColorU) {
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::StrokeRect {
                    rect, color, width, ..
                } if rect == &card => Some((*width, *color)),
                _ => None,
            })
            .expect("the credential card draws its border")
    }

    #[test]
    fn done_cards_show_only_the_muted_label_in_the_second_column() {
        for (mut request, label, absent) in [
            (env_request(), "Added", "Add env secret"),
            (github_request(), "Connected", "Add GitHub"),
        ] {
            request.satisfied = true;
            let app = AppContext::default();
            let mut card = CredentialCard::new(request, true);
            let commands = render_element(&mut card.finish(), vec2f(540.0, 500.0), &app);
            let texts = texts(&commands);
            assert!(
                texts.iter().any(|text| text == label),
                "the done label {label:?} is drawn: {texts:?}"
            );
            assert!(
                !icons(&commands).iter().any(|icon| icon == "check"),
                "the done state has no check glyph: {:?}",
                icons(&commands)
            );
            assert!(
                !commands.iter().any(|command| match command {
                    RenderCommand::DrawIcon { color, .. }
                    | RenderCommand::DrawText { color, .. } => {
                        *color == app.theme.color(ColorToken::Success)
                    }
                    RenderCommand::FillRect { color, .. }
                    | RenderCommand::StrokeRect { color, .. } => {
                        *color == app.theme.color(ColorToken::Success)
                    }
                    _ => false,
                }),
                "the done state uses no success/green colour"
            );
            assert!(
                !texts.iter().any(|text| text == absent),
                "the request action is gone: {texts:?}"
            );
            let card = card_rect(&commands);
            let (done_origin, done_color) = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText {
                        origin,
                        text,
                        color,
                        ..
                    } if text == label => Some((*origin, *color)),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("{label:?} is drawn"));
            assert_eq!(
                done_color,
                app.theme.color(ColorToken::Muted),
                "the done label is muted, not accent/green"
            );
            assert!(
                done_origin.x > card.min_x() + card.width() / 2.0,
                "the done label sits in the right column: {done_origin:?} in {card:?}"
            );
            assert!(
                (done_origin.y - (card.min_y() + PAD_Y)).abs() < 0.01,
                "the done label is aligned to the title row: {done_origin:?} vs {}",
                card.min_y() + PAD_Y
            );
        }
    }

    /// The action is the card's second column: it starts at the title row's
    /// top and sits to the right of the whole left block, never under the
    /// description. It is flush with the card's right padding.
    #[test]
    fn the_action_is_a_top_aligned_right_column_beside_the_text() {
        let mut app = AppContext::default();
        app.theme.custom_accent = Some(ColorU::hex(0xf97316));
        for (request, label) in [
            (env_request(), "Add env secret"),
            (github_request(), "Add GitHub"),
        ] {
            let mut card = CredentialCard::new(request.clone(), false);
            let commands = render_element(&mut card.finish(), vec2f(540.0, 500.0), &app);
            let card = card_rect(&commands);
            let title = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText { origin, text, .. } if text == &request.title => {
                        Some(*origin)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("{}: title is drawn", request.title));
            let description_prefix: String = request.description.chars().take(20).collect();
            let description = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText { origin, text, .. }
                        if text.starts_with(&description_prefix) =>
                    {
                        Some(*origin)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("{}: description is drawn", request.title));
            let accent = crate::elements::live_accent(&app);
            let (action, radius) = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::FillRect {
                        rect,
                        color,
                        corner_radius,
                    } if *color == accent => Some((*rect, *corner_radius)),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("{}: accent action is drawn", request.title));

            assert!(
                texts(&commands).iter().any(|text| text == label),
                "{}: the action label is {label:?}",
                request.title
            );
            assert!(
                (action.height() / 2.0 - radius).abs() < 0.01,
                "{}: the pill radius is half its height: {action:?} r{radius}",
                request.title
            );
            assert!(
                (action.min_y() - title.y).abs() < 0.01,
                "{}: the action aligns to the title row top: {:?} vs {title:?}",
                request.title,
                action
            );
            assert!(
                action.min_y() <= description.y,
                "{}: the action starts no lower than the description, so it is not pushed under it: {action:?} vs {description:?}",
                request.title
            );
            assert!(
                action.min_x() > title.x && action.min_x() > card.min_x() + card.width() / 2.0,
                "{}: the action is the right column: {action:?} vs title {title:?}",
                request.title
            );
            assert!(
                (action.max_x() - (card.max_x() - PAD_X)).abs() < 0.01,
                "{}: the action is flush to the card's right padding: {action:?} in {card:?}",
                request.title
            );
            assert!(
                (description.x - (card.min_x() + PAD_X)).abs() < 0.01,
                "{}: the description stays in the left column at the card padding",
                request.title
            );
        }
    }

    fn action_pill(commands: &[RenderCommand]) -> Option<(crate::geometry::RectF, ColorU)> {
        commands.iter().find_map(|command| match command {
            RenderCommand::FillRect {
                rect,
                color,
                corner_radius,
            } if rect.height() > 20.0 && (corner_radius - rect.height() / 2.0).abs() < 0.01 => {
                Some((*rect, *color))
            }
            _ => None,
        })
    }

    /// The button is the live Appearance accent in every palette, and both its
    /// hover and pressed fills are derived from that same accent.
    #[test]
    fn the_action_takes_the_live_accent_and_shifts_on_hover_and_press() {
        for base in [Theme::dark(), Theme::light()] {
            let theme_name = base.name;
            for accent in [0x2f71e3, 0x8b5cf6, 0xf97316, 0x10b981] {
                let accent = ColorU::hex(accent);
                let app = AppContext {
                    theme: base
                        .clone()
                        .with_overrides(None, None, Some(accent), None, None),
                    ..AppContext::default()
                };
                let mut card = CredentialCard::new(env_request(), false).finish();
                card.layout(
                    SizeConstraint::loose(vec2f(540.0, 500.0)),
                    &mut LayoutContext::default(),
                    &app,
                );

                let paint = |card: &mut Box<dyn Element>, ctx: &mut PaintContext| {
                    card.paint(vec2f(0.0, 0.0), ctx, &app);
                    ctx.renderer
                        .take()
                        .map(|renderer| renderer.commands().to_vec())
                        .unwrap_or_default()
                };

                let mut ctx = PaintContext::new(Renderer::new());
                let commands = paint(&mut card, &mut ctx);
                let (action, fill) = action_pill(&commands)
                    .unwrap_or_else(|| panic!("{theme_name}/{accent:?}: the action pill is drawn"));
                assert_eq!(
                    fill, accent,
                    "{theme_name}/{accent:?}: the resting fill is the custom Appearance accent"
                );

                let center = vec2f(
                    (action.min_x() + action.max_x()) / 2.0,
                    (action.min_y() + action.max_y()) / 2.0,
                );
                let mut hover_ctx = PaintContext::new(Renderer::new());
                hover_ctx.cursor_inside = true;
                hover_ctx.cursor_position = center;
                let hovered = paint(&mut card, &mut hover_ctx);
                let hover_fill = action_pill(&hovered)
                    .unwrap_or_else(|| {
                        panic!("{theme_name}/{accent:?}: the hovered action is drawn")
                    })
                    .1;
                assert_ne!(
                    hover_fill, accent,
                    "{theme_name}/{accent:?}: hover shifts the fill"
                );
                assert_eq!(
                    hover_fill,
                    accent.mix(&app.theme.color(ColorToken::Text), 0.08),
                    "{theme_name}/{accent:?}: hover lifts the accent"
                );

                let mut event_ctx = EventContext::default();
                assert!(
                    card.dispatch_event(
                        &DispatchedEvent::MouseDown {
                            position: center,
                            button: 0,
                        },
                        &mut event_ctx,
                        &app,
                    ),
                    "{theme_name}/{accent:?}: the action takes the press"
                );
                let mut pressed_ctx = PaintContext::new(Renderer::new());
                pressed_ctx.cursor_inside = true;
                pressed_ctx.cursor_position = center;
                let pressed = paint(&mut card, &mut pressed_ctx);
                let pressed_fill = action_pill(&pressed)
                    .unwrap_or_else(|| {
                        panic!("{theme_name}/{accent:?}: the pressed action is drawn")
                    })
                    .1;
                assert_ne!(
                    pressed_fill, hover_fill,
                    "{theme_name}/{accent:?}: press deepens the hovered fill"
                );
                assert_eq!(
                    pressed_fill,
                    accent.mix(&app.theme.color(ColorToken::Bg), 0.18),
                    "{theme_name}/{accent:?}: press sinks the accent toward the background"
                );
            }
        }
    }

    #[test]
    fn a_saved_value_satisfies_the_card_even_without_a_tool_result() {
        let env = env_request();
        assert!(env.is_satisfied(&CredentialEnvironment::new(["MODAL_TOKEN_ID"], false)));
        assert!(!env.is_satisfied(&CredentialEnvironment::new(["OTHER_KEY"], false)));
        let github = github_request();
        assert!(github.is_satisfied(&CredentialEnvironment::new(Vec::<String>::new(), true)));
    }

    #[test]
    fn a_long_title_and_meta_clamp_with_an_ellipsis_at_a_narrow_width() {
        let mut request = env_request();
        request.title =
            "A very long environment secret title that cannot possibly fit on one line".to_string();
        request.variable =
            Some("A_VERY_LONG_ENVIRONMENT_VARIABLE_NAME_THAT_ALSO_CANNOT_FIT".to_string());
        let app = AppContext::default();
        let mut card = CredentialCard::new(request, false);
        let commands = render_element(&mut card.finish(), vec2f(300.0, 500.0), &app);
        let texts = texts(&commands);
        assert!(
            texts.iter().any(|text| text.ends_with('…')),
            "a long title/meta ends in an ellipsis: {texts:?}"
        );
        assert!(
            !texts
                .iter()
                .any(|text| text.contains("cannot possibly fit")),
            "the overflow is cut, not painted under the next row: {texts:?}"
        );
    }

    #[test]
    fn a_narrow_card_wraps_its_description_and_stays_inside_the_width() {
        let app = AppContext::default();
        let mut card = CredentialCard::new(env_request(), false);
        let size = card.layout(
            SizeConstraint::loose(vec2f(320.0, 500.0)),
            &mut LayoutContext::default(),
            &app,
        );
        assert!(size.x <= 320.0, "the card fits the narrow lane: {size:?}");
        let title_commands = commands_for(CredentialCard::new(env_request(), false), 320.0);
        let text_heights: Vec<f32> = title_commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText {
                    text,
                    line_height,
                    font_size,
                    ..
                } if text.contains("Modal needs this token") => Some(font_size * line_height),
                _ => None,
            })
            .collect();
        assert!(
            !text_heights.is_empty(),
            "the description is still drawn at a narrow width"
        );
    }

    #[test]
    fn a_focused_card_draws_a_focus_ring_and_enter_fires_the_action() {
        let app = AppContext::default();
        let fired = Rc::new(RefCell::new(false));
        let fired_clone = fired.clone();
        let mut card = CredentialCard::new(env_request(), false)
            .with_focused(true)
            .with_on_action(move || *fired_clone.borrow_mut() = true);
        card.layout(
            SizeConstraint::loose(vec2f(540.0, 500.0)),
            &mut LayoutContext::default(),
            &app,
        );
        card.paint(vec2f(0.0, 0.0), &mut PaintContext::default(), &app);
        let mut ctx = EventContext::default();
        let handled = card.dispatch_event(
            &DispatchedEvent::KeyDown {
                key: "Enter".to_string(),
                modifiers: crate::event::ModifiersState::none(),
            },
            &mut ctx,
            &app,
        );
        assert!(handled, "the focused card consumes Enter");
        assert!(*fired.borrow(), "Enter fires the card's action");
    }
}
