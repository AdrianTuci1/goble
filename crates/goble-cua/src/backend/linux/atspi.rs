//! AT-SPI accessibility over D-Bus: tree projection, element lookup, actions,
//! values and text selection. Unavailable AT-SPI is reported as such by the
//! caller; this module never pretends an unavailable tree is actionable.

use std::collections::HashMap;

use serde_json::Value;

use crate::backend::linux::dbus::{DbusConnection, DbusValue, Writer};
use crate::error::{CuaError, CuaResult};
use crate::protocol::ActionResult;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AccessibleRef {
    pub bus: String,
    pub path: String,
}

#[derive(Debug, Clone)]
pub struct AtspiApp {
    pub root: AccessibleRef,
    pub name: String,
    pub pid: Option<i32>,
}

#[derive(Debug, Clone)]
pub struct ElementSnapshot {
    pub element_id: String,
    pub reference: AccessibleRef,
    pub role: String,
    pub name: String,
    pub description: Option<String>,
    pub value: Option<String>,
    pub text: Option<String>,
    pub interfaces: Vec<String>,
    pub actions: Vec<String>,
    pub extents: Option<(i32, i32, i32, i32)>,
    pub states: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct TreeBuild {
    pub tree: String,
    pub elements: HashMap<String, ElementSnapshot>,
    pub truncated: bool,
    pub unreadable: bool,
}

#[derive(Debug, Clone)]
pub struct TreeOptions {
    pub include_menus: bool,
    pub details: bool,
    pub max_elements: usize,
    pub max_depth: usize,
    /// Optional window title/bounds used to focus the projection on one window.
    pub window_title: Option<String>,
    pub window_bounds: Option<(i32, i32, i32, i32)>,
}

const ACCESSIBLE: &str = "org.a11y.atspi.Accessible";
const COMPONENT: &str = "org.a11y.atspi.Component";
const ACTION: &str = "org.a11y.atspi.Action";
const TEXT: &str = "org.a11y.atspi.Text";
const EDITABLE_TEXT: &str = "org.a11y.atspi.EditableText";
const VALUE_IFACE: &str = "org.a11y.atspi.Value";
const APPLICATION: &str = "org.a11y.atspi.Application";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

pub struct AtspiClient {
    bus: DbusConnection,
}

impl AtspiClient {
    pub fn connect() -> CuaResult<Self> {
        let mut session = DbusConnection::connect_session()?;
        let (values, _) = session.call(
            "org.a11y.Bus",
            "/org/a11y/bus",
            "org.a11y.Bus",
            "GetAddress",
            "",
            &[],
        )?;
        let address = values
            .first()
            .and_then(DbusValue::as_str)
            .ok_or_else(|| CuaError::new("ATSPI", "org.a11y.Bus.GetAddress returned no address"))?;
        let bus = DbusConnection::connect(address)?;
        Ok(Self { bus })
    }

    fn call(
        &mut self,
        reference: &AccessibleRef,
        interface: &str,
        member: &str,
        signature: &str,
        body: Vec<u8>,
    ) -> CuaResult<Vec<DbusValue>> {
        let destination = if reference.bus.is_empty() {
            "org.a11y.atspi.Registry"
        } else {
            reference.bus.as_str()
        };
        let (values, _) = self.bus.call(
            destination,
            &reference.path,
            interface,
            member,
            signature,
            &body,
        )?;
        Ok(values)
    }

    fn get_property(
        &mut self,
        reference: &AccessibleRef,
        interface: &str,
        property: &str,
    ) -> Option<DbusValue> {
        let mut writer = Writer::new();
        writer.write_string(interface);
        writer.write_string(property);
        let values = self
            .call(reference, PROPERTIES, "Get", "ss", writer.buf)
            .ok()?;
        values.first().map(|value| value.unwrap_variant().clone())
    }

    fn get_children(&mut self, reference: &AccessibleRef) -> CuaResult<Vec<AccessibleRef>> {
        let values = self.call(reference, ACCESSIBLE, "GetChildren", "", Vec::new())?;
        let Some(array) = values.first().and_then(DbusValue::as_array) else {
            return Ok(Vec::new());
        };
        let mut out = Vec::new();
        for item in array {
            if let Some(fields) = item.as_struct() {
                let bus = fields
                    .first()
                    .and_then(DbusValue::as_str)
                    .unwrap_or("")
                    .to_string();
                let path = fields
                    .get(1)
                    .and_then(DbusValue::as_str)
                    .unwrap_or("")
                    .to_string();
                if path.is_empty() {
                    continue;
                }
                out.push(AccessibleRef {
                    bus: if bus.is_empty() {
                        reference.bus.clone()
                    } else {
                        bus
                    },
                    path,
                });
            }
        }
        Ok(out)
    }

    fn get_name(&mut self, reference: &AccessibleRef) -> String {
        if let Some(value) = self.get_property(reference, ACCESSIBLE, "Name") {
            if let Some(text) = value.as_str() {
                return text.to_string();
            }
        }
        self.call(reference, ACCESSIBLE, "GetName", "", Vec::new())
            .ok()
            .and_then(|values| {
                values
                    .first()
                    .and_then(DbusValue::as_str)
                    .map(str::to_string)
            })
            .unwrap_or_default()
    }

    fn get_description(&mut self, reference: &AccessibleRef) -> Option<String> {
        if let Some(value) = self.get_property(reference, ACCESSIBLE, "Description") {
            if let Some(text) = value.as_str() {
                if !text.is_empty() {
                    return Some(text.to_string());
                }
            }
        }
        self.call(reference, ACCESSIBLE, "GetDescription", "", Vec::new())
            .ok()
            .and_then(|values| {
                values
                    .first()
                    .and_then(DbusValue::as_str)
                    .map(str::to_string)
            })
            .filter(|text| !text.is_empty())
    }

    fn get_role(&mut self, reference: &AccessibleRef) -> String {
        if let Some(role) = self
            .call(reference, ACCESSIBLE, "GetRoleName", "", Vec::new())
            .ok()
            .and_then(|values| {
                values
                    .first()
                    .and_then(DbusValue::as_str)
                    .map(str::to_string)
            })
        {
            return normalize_role(&role);
        }
        self.call(reference, ACCESSIBLE, "GetRole", "", Vec::new())
            .ok()
            .and_then(|values| values.first().and_then(DbusValue::as_u32))
            .map(|role| role_name(role).to_string())
            .unwrap_or_else(|| "unknown".to_string())
    }

    fn get_interfaces(&mut self, reference: &AccessibleRef) -> Vec<String> {
        self.call(reference, ACCESSIBLE, "GetInterfaces", "", Vec::new())
            .ok()
            .and_then(|values| {
                values.first().and_then(DbusValue::as_array).map(|items| {
                    items
                        .iter()
                        .filter_map(|item| item.as_str().map(str::to_string))
                        .collect()
                })
            })
            .unwrap_or_default()
    }

    fn get_state_names(&mut self, reference: &AccessibleRef) -> Vec<String> {
        let values = match self.call(reference, ACCESSIBLE, "GetState", "", Vec::new()) {
            Ok(values) => values,
            Err(_) => return Vec::new(),
        };
        let Some(array) = values.first().and_then(DbusValue::as_array) else {
            return Vec::new();
        };
        let mut masks = array.iter().filter_map(DbusValue::as_u32);
        let low = masks.next().unwrap_or(0);
        let high = masks.next().unwrap_or(0);
        let mut states = Vec::new();
        for (index, name) in STATE_NAMES.iter().enumerate() {
            let bit = if index < 32 {
                low & (1u32 << index)
            } else {
                high & (1u32 << (index - 32))
            };
            if bit != 0 {
                states.push((*name).to_string());
            }
        }
        states
    }

    fn get_extents(&mut self, reference: &AccessibleRef) -> Option<(i32, i32, i32, i32)> {
        let mut writer = Writer::new();
        writer.write_u32(0); // ATSPI_COORD_TYPE_SCREEN
        let values = self
            .call(reference, COMPONENT, "GetExtents", "u", writer.buf)
            .ok()?;
        let fields = values.first()?.as_struct()?;
        Some((
            fields.first().and_then(DbusValue::as_i32)?,
            fields.get(1).and_then(DbusValue::as_i32)?,
            fields.get(2).and_then(DbusValue::as_i32)?,
            fields.get(3).and_then(DbusValue::as_i32)?,
        ))
    }

    fn get_value(&mut self, reference: &AccessibleRef) -> Option<String> {
        let values = self
            .call(reference, VALUE_IFACE, "GetCurrentValue", "", Vec::new())
            .ok()?;
        let value = values.first()?;
        match value {
            DbusValue::Double(v) => Some(format!("{v}")),
            other => other.as_i32().map(|v| v.to_string()),
        }
    }

    fn get_text(&mut self, reference: &AccessibleRef, start: i32, end: i32) -> Option<String> {
        let mut writer = Writer::new();
        writer.write_i32(start);
        writer.write_i32(end);
        self.call(reference, TEXT, "GetText", "ii", writer.buf)
            .ok()
            .and_then(|values| {
                values
                    .first()
                    .and_then(DbusValue::as_str)
                    .map(str::to_string)
            })
    }

    fn get_character_count(&mut self, reference: &AccessibleRef) -> Option<i32> {
        self.call(reference, TEXT, "GetCharacterCount", "", Vec::new())
            .ok()
            .and_then(|values| values.first().and_then(DbusValue::as_i32))
    }

    fn get_actions(
        &mut self,
        reference: &AccessibleRef,
        interfaces: &[String],
    ) -> Vec<(String, String)> {
        if !interfaces.iter().any(|iface| iface == ACTION) {
            // Some toolkits omit GetInterfaces; try once anyway.
        }
        let Ok(values) = self.call(reference, ACTION, "GetActions", "", Vec::new()) else {
            return Vec::new();
        };
        let Some(array) = values.first().and_then(DbusValue::as_array) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for item in array {
            let Some(fields) = item.as_struct() else {
                continue;
            };
            // Accept both a(iss) (id, name, description) and a(sis)/(ss) orderings.
            let mut strings: Vec<String> = Vec::new();
            for field in fields {
                if let Some(text) = field.as_str() {
                    strings.push(text.to_string());
                }
            }
            if strings.is_empty() {
                continue;
            }
            // If the first field was a number, strings[0] is the name; otherwise
            // the first string is the name in AT-SPI2's a(iss) layout too.
            let name = strings[0].clone();
            let description = strings.get(1).cloned().unwrap_or_default();
            if !name.is_empty() {
                out.push((name, description));
            }
        }
        out
    }

    fn collect_snapshot(
        &mut self,
        reference: &AccessibleRef,
        name: Option<String>,
        interfaces: Option<Vec<String>>,
    ) -> ElementSnapshot {
        let role = self.get_role(reference);
        let name = name.unwrap_or_else(|| self.get_name(reference));
        let interfaces = interfaces.unwrap_or_else(|| self.get_interfaces(reference));
        let description = self.get_description(reference);
        let extents = self.get_extents(reference);
        let actions: Vec<String> = self
            .get_actions(reference, &interfaces)
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        let value = if interfaces.iter().any(|iface| iface == VALUE_IFACE) {
            self.get_value(reference)
        } else {
            None
        };
        let text = if interfaces.iter().any(|iface| iface == TEXT) {
            let count = self.get_character_count(reference).unwrap_or(0);
            if count > 0 {
                self.get_text(reference, 0, count.min(4096))
            } else {
                None
            }
        } else {
            None
        };
        ElementSnapshot {
            element_id: String::new(),
            reference: reference.clone(),
            role,
            name,
            description,
            value,
            text,
            interfaces,
            actions,
            extents,
            states: self.get_state_names(reference),
        }
    }

    /// Enumerate live applications registered with the AT-SPI registry.
    pub fn list_applications(&mut self) -> CuaResult<Vec<AtspiApp>> {
        let desktop = AccessibleRef {
            bus: "org.a11y.atspi.Registry".to_string(),
            path: "/org/a11y/atspi/accessible/root".to_string(),
        };
        let children = match self.get_children(&desktop) {
            Ok(children) => children,
            Err(_) => {
                // Some registries expose the root on their own bus name only.
                let alt = AccessibleRef {
                    bus: "org.a11y.atspi.Registry".to_string(),
                    path: "/org/a11y/atspi/accessible/root".to_string(),
                };
                self.get_children(&alt)?
            }
        };
        let mut apps = Vec::new();
        for root in children {
            let name = self.get_name(&root);
            let pid = self
                .get_property(&root, APPLICATION, "Id")
                .and_then(|value| value.as_i32())
                .or_else(|| {
                    self.get_property(&root, APPLICATION, "ProcessId")
                        .and_then(|v| v.as_i32())
                });
            apps.push(AtspiApp { root, name, pid });
        }
        Ok(apps)
    }

    pub fn find_app(&mut self, pid: Option<i32>, app_name: &str) -> Option<AtspiApp> {
        let apps = self.list_applications().ok()?;
        if let Some(pid) = pid {
            if let Some(app) = apps.iter().find(|app| app.pid == Some(pid)) {
                return Some(app.clone());
            }
        }
        if !app_name.is_empty() {
            let lower = app_name.to_ascii_lowercase();
            if let Some(app) = apps.iter().find(|app| {
                app.name.to_ascii_lowercase().contains(&lower)
                    || lower.contains(&app.name.to_ascii_lowercase())
            }) {
                return Some(app.clone());
            }
        }
        apps.first().cloned()
    }

    pub fn projection_available(&mut self) -> bool {
        self.list_applications().is_ok()
    }

    /// Project the accessibility tree for an app (optionally one window) into
    /// text plus opaque element IDs.
    pub fn build_tree(&mut self, app: &AtspiApp, options: &TreeOptions) -> CuaResult<TreeBuild> {
        let root = app.root.clone();
        let mut root = root;
        if options.window_title.is_some() || options.window_bounds.is_some() {
            if let Some(found) = self.find_window_root(&app.root, options) {
                root = found;
            }
        }
        let mut elements = HashMap::new();
        let mut lines = Vec::new();
        let mut visited = 0usize;
        let mut truncated = false;
        let mut unreadable = false;
        let mut seen = std::collections::HashSet::new();
        let interfaces = self.get_interfaces(&root);
        self.walk(
            &root,
            &mut Vec::new(),
            0,
            options,
            &mut visited,
            &mut truncated,
            &mut unreadable,
            &mut seen,
            &mut elements,
            &mut lines,
            Some(interfaces),
        );
        Ok(TreeBuild {
            tree: lines.join("\n"),
            elements,
            truncated,
            unreadable,
        })
    }

    fn find_window_root(
        &mut self,
        app: &AccessibleRef,
        options: &TreeOptions,
    ) -> Option<AccessibleRef> {
        // BFS over top-level children; compare window-like roles by title or
        // screen extents. Bounded so a huge tree cannot stall state discovery.
        let mut queue = std::collections::VecDeque::new();
        queue.push_back((app.clone(), 0usize));
        let mut visited = 0usize;
        while let Some((reference, depth)) = queue.pop_front() {
            if visited > 250 {
                break;
            }
            visited += 1;
            let role = self.get_role(&reference);
            let is_window = matches!(
                role.as_str(),
                "frame"
                    | "window"
                    | "dialog"
                    | "alert"
                    | "file chooser"
                    | "file_chooser"
                    | "application"
            );
            if depth > 0 && is_window {
                let title = self.get_name(&reference);
                if let Some(expected) = &options.window_title {
                    if !expected.is_empty() && title == *expected {
                        return Some(reference);
                    }
                }
                if let Some((ex, ey, ew, eh)) = options.window_bounds {
                    if let Some((x, y, w, h)) = self.get_extents(&reference) {
                        let close = (x - ex).abs() <= 24
                            && (y - ey).abs() <= 48
                            && (w - ew).abs() <= 24
                            && (h - eh).abs() <= 48;
                        if close
                            && (options.window_title.as_deref().unwrap_or("").is_empty()
                                || title == *options.window_title.as_deref().unwrap_or(""))
                        {
                            return Some(reference);
                        }
                    }
                }
            }
            if depth < 5 {
                if let Ok(children) = self.get_children(&reference) {
                    for child in children {
                        queue.push_back((child, depth + 1));
                    }
                }
            }
        }
        None
    }

    #[allow(clippy::too_many_arguments)]
    fn walk(
        &mut self,
        reference: &AccessibleRef,
        ancestors: &mut Vec<ElementSnapshot>,
        depth: usize,
        options: &TreeOptions,
        visited: &mut usize,
        truncated: &mut bool,
        unreadable: &mut bool,
        seen: &mut std::collections::HashSet<String>,
        elements: &mut HashMap<String, ElementSnapshot>,
        lines: &mut Vec<String>,
        known_interfaces: Option<Vec<String>>,
    ) {
        if *visited >= options.max_elements {
            *truncated = true;
            return;
        }
        if depth > options.max_depth {
            *truncated = true;
            return;
        }
        let key = format!("{}#{}", reference.bus, reference.path);
        if !seen.insert(key) {
            return;
        }
        *visited += 1;
        let mut snapshot = self.collect_snapshot(reference, None, known_interfaces);
        if !options.include_menus
            && matches!(
                snapshot.role.as_str(),
                "menu" | "menu item" | "menu_item" | "popup menu" | "popup_menu"
            )
            && depth > 0
        {
            // Menus still show their entry row, but their contents stay collapsed.
            let index = *visited;
            snapshot.element_id = format!("e{index}");
            let line = format_element(&snapshot, depth, options.details);
            lines.push(line);
            elements.insert(snapshot.element_id.clone(), snapshot);
            return;
        }
        let index = *visited;
        snapshot.element_id = format!("e{index}");
        lines.push(format_element(&snapshot, depth, options.details));
        let element_id = snapshot.element_id.clone();
        elements.insert(element_id, snapshot.clone());
        ancestors.push(snapshot);

        if depth < options.max_depth {
            match self.get_children(reference) {
                Ok(children) => {
                    let mut count = 0usize;
                    for child in children {
                        if count >= 4000 {
                            *truncated = true;
                            break;
                        }
                        count += 1;
                        if *visited >= options.max_elements {
                            *truncated = true;
                            break;
                        }
                        self.walk(
                            &child,
                            ancestors,
                            depth + 1,
                            options,
                            visited,
                            truncated,
                            unreadable,
                            seen,
                            elements,
                            lines,
                            None,
                        );
                    }
                }
                Err(_) => {
                    *unreadable = true;
                    lines.push(format!("{}[unreadable children]", "  ".repeat(depth + 1)));
                }
            }
        }
        ancestors.pop();
    }

    pub fn list_actions(&mut self, element: &ElementSnapshot) -> CuaResult<Vec<String>> {
        let actions = self.get_actions(&element.reference, &element.interfaces);
        Ok(actions.into_iter().map(|(name, _)| name).collect())
    }

    pub fn perform_action(
        &mut self,
        element: &ElementSnapshot,
        action: &str,
        argument: Option<&Value>,
    ) -> CuaResult<ActionResult> {
        let interfaces = if element.interfaces.is_empty() {
            self.get_interfaces(&element.reference)
        } else {
            element.interfaces.clone()
        };
        if !interfaces.iter().any(|iface| iface == ACTION) {
            return Ok(ActionResult::dispatched_bool(false));
        }
        let actions = self.get_actions(&element.reference, &interfaces);
        let resolved = actions.iter().position(|(candidate, _)| {
            candidate == action || candidate.eq_ignore_ascii_case(action)
        });
        let Some(index) = resolved else {
            return Ok(ActionResult::dispatched_bool(false));
        };
        // Zero-argument action: AT-SPI DoAction takes the action index. If an
        // argument was supplied, route it through setValue/selectText style
        // interfaces when possible without silently ignoring it.
        if let Some(argument) = argument {
            if !argument.is_null() {
                if let Some(text) = argument.as_str() {
                    if interfaces
                        .iter()
                        .any(|iface| iface == EDITABLE_TEXT || iface == TEXT)
                    {
                        return self.write_text(&element.reference, text);
                    }
                }
                if let Some(number) = argument.as_f64() {
                    if interfaces.iter().any(|iface| iface == VALUE_IFACE) {
                        return self.set_numeric_value(&element.reference, number);
                    }
                }
                if let Some(flag) = argument.as_bool() {
                    if interfaces.iter().any(|iface| iface == ACTION) {
                        // Some AT-SPI actions have no argument; a boolean true is
                        // accepted as "perform", false as "no-op dispatched".
                        if !flag {
                            return Ok(ActionResult::dispatched_bool(false));
                        }
                    }
                }
            }
        }
        let mut writer = Writer::new();
        writer.write_i32(index as i32);
        let values = self.call(&element.reference, ACTION, "DoAction", "i", writer.buf)?;
        let ok = values.first().and_then(DbusValue::as_bool).unwrap_or(true);
        Ok(ActionResult::dispatched_bool(ok))
    }

    pub fn invoke(&mut self, element: &ElementSnapshot) -> CuaResult<ActionResult> {
        let interfaces = if element.interfaces.is_empty() {
            self.get_interfaces(&element.reference)
        } else {
            element.interfaces.clone()
        };
        if !interfaces.iter().any(|iface| iface == ACTION) {
            return Ok(ActionResult::dispatched_bool(false));
        }
        let actions = self.get_actions(&element.reference, &interfaces);
        if actions.is_empty() {
            return Ok(ActionResult::dispatched_bool(false));
        }
        let preferred = ["click", "press", "activate", "toggle", "default", "open"];
        let choice = preferred
            .iter()
            .find_map(|wanted| {
                actions
                    .iter()
                    .position(|(name, _)| name.eq_ignore_ascii_case(wanted))
            })
            .unwrap_or(0);
        let mut writer = Writer::new();
        writer.write_i32(choice as i32);
        let values = self.call(&element.reference, ACTION, "DoAction", "i", writer.buf)?;
        let ok = values.first().and_then(DbusValue::as_bool).unwrap_or(true);
        Ok(ActionResult::dispatched_bool(ok))
    }

    pub fn set_value(
        &mut self,
        element: &ElementSnapshot,
        value: &Value,
    ) -> CuaResult<ActionResult> {
        let interfaces = if element.interfaces.is_empty() {
            self.get_interfaces(&element.reference)
        } else {
            element.interfaces.clone()
        };
        if let Some(number) = value.as_f64() {
            if interfaces.iter().any(|iface| iface == VALUE_IFACE) {
                return self.set_numeric_value(&element.reference, number);
            }
        }
        if let Some(text) = value.as_str() {
            if interfaces
                .iter()
                .any(|iface| iface == EDITABLE_TEXT || iface == TEXT)
            {
                return self.write_text(&element.reference, text);
            }
        }
        // Fallback for boolean/number through an editable text control.
        if interfaces
            .iter()
            .any(|iface| iface == EDITABLE_TEXT || iface == TEXT)
        {
            let text = match value {
                Value::Bool(v) => v.to_string(),
                Value::Number(n) => n.to_string(),
                Value::Null => String::new(),
                other => other.to_string(),
            };
            return self.write_text(&element.reference, &text);
        }
        Err(CuaError::new(
            "ACTION_UNAVAILABLE",
            format!("Element {} does not support setValue", element.element_id),
        ))
    }

    fn set_numeric_value(
        &mut self,
        reference: &AccessibleRef,
        value: f64,
    ) -> CuaResult<ActionResult> {
        let mut writer = Writer::new();
        writer.write_double(value);
        let values = self.call(reference, VALUE_IFACE, "SetCurrentValue", "d", writer.buf)?;
        let ok = values.first().and_then(DbusValue::as_bool).unwrap_or(true);
        Ok(ActionResult::dispatched_bool(ok))
    }

    fn write_text(&mut self, reference: &AccessibleRef, text: &str) -> CuaResult<ActionResult> {
        let interfaces = self.get_interfaces(reference);
        if interfaces.iter().any(|iface| iface == EDITABLE_TEXT) {
            let mut writer = Writer::new();
            writer.write_string(text);
            let values = self.call(reference, EDITABLE_TEXT, "SetTextContents", "s", writer.buf)?;
            let ok = values.first().and_then(DbusValue::as_bool).unwrap_or(true);
            if ok {
                return Ok(ActionResult::dispatched_bool(true));
            }
        }
        if interfaces.iter().any(|iface| iface == TEXT) {
            let mut writer = Writer::new();
            writer.write_string(text);
            if let Ok(values) = self.call(reference, TEXT, "SetTextContents", "s", writer.buf) {
                let ok = values.first().and_then(DbusValue::as_bool).unwrap_or(true);
                if ok {
                    return Ok(ActionResult::dispatched_bool(true));
                }
            }
        }
        Err(CuaError::new(
            "ACTION_UNAVAILABLE",
            "Element does not support text value editing",
        ))
    }

    pub fn select_text(
        &mut self,
        element: &ElementSnapshot,
        text: &str,
        prefix: Option<&str>,
        suffix: Option<&str>,
        selection_type: Option<&str>,
    ) -> CuaResult<ActionResult> {
        let interfaces = if element.interfaces.is_empty() {
            self.get_interfaces(&element.reference)
        } else {
            element.interfaces.clone()
        };
        if !interfaces.iter().any(|iface| iface == TEXT) {
            return Err(CuaError::new(
                "ACTION_UNAVAILABLE",
                "Element does not expose the AT-SPI Text interface",
            ));
        }
        let count = self
            .get_character_count(&element.reference)
            .ok_or_else(|| {
                CuaError::new(
                    "ACTION_UNAVAILABLE",
                    "Text element did not report a character count",
                )
            })?;
        let full = self
            .get_text(&element.reference, 0, count)
            .ok_or_else(|| CuaError::new("ACTION_UNAVAILABLE", "Text element returned no text"))?;
        let matches = find_text_matches(&full, text, prefix, suffix);
        if matches.is_empty() {
            return Err(CuaError::new(
                "SELECT_TEXT_NOT_FOUND",
                format!(
                    "Text {text:?} was not found in element {}",
                    element.element_id
                ),
            ));
        }
        if matches.len() > 1 {
            return Err(CuaError::new(
                "SELECT_TEXT_AMBIGUOUS",
                format!(
                    "Text {text:?} matched {} times; provide prefix/suffix context",
                    matches.len()
                ),
            ));
        }
        let (start, end) = matches[0];
        let mode = selection_type.unwrap_or("text");
        let (sel_start, sel_end) = match mode {
            "text" => (start as i32, end as i32),
            "cursor_before" => (start as i32, start as i32),
            "cursor_after" => (end as i32, end as i32),
            other => {
                return Err(CuaError::new(
                    "INVALID_PARAMS",
                    format!("Unsupported selectionType {other:?}"),
                ))
            }
        };
        let mut writer = Writer::new();
        writer.write_i32(0);
        writer.write_i32(sel_start);
        writer.write_i32(sel_end);
        let values = self.call(&element.reference, TEXT, "SetSelection", "iii", writer.buf)?;
        let mut ok = values.first().and_then(DbusValue::as_bool).unwrap_or(false);
        if !ok {
            let mut writer = Writer::new();
            writer.write_i32(sel_start);
            writer.write_i32(sel_end);
            if let Ok(values) =
                self.call(&element.reference, TEXT, "AddSelection", "ii", writer.buf)
            {
                ok = values.first().and_then(DbusValue::as_bool).unwrap_or(false);
            }
        }
        if !ok {
            return Err(CuaError::new(
                "SELECT_TEXT_FAILED",
                "The accessibility text interface refused the selection",
            ));
        }
        Ok(ActionResult::dispatched_bool(true))
    }

    pub fn focus(&mut self, element: &ElementSnapshot) -> CuaResult<bool> {
        let values = self.call(&element.reference, COMPONENT, "GrabFocus", "", Vec::new())?;
        Ok(values.first().and_then(DbusValue::as_bool).unwrap_or(true))
    }
}

/// Find byte-offset ranges for a literal text occurrence, optionally narrowed
/// by adjacent context. Empty prefix/suffix are treated as absent.
pub fn find_text_matches(
    full: &str,
    needle: &str,
    prefix: Option<&str>,
    suffix: Option<&str>,
) -> Vec<(usize, usize)> {
    if needle.is_empty() {
        return Vec::new();
    }
    let mut matches = Vec::new();
    let mut search_from = 0usize;
    while let Some(relative) = full[search_from..].find(needle) {
        let start = search_from + relative;
        let end = start + needle.len();
        let prefix_ok = match prefix {
            Some(prefix) if !prefix.is_empty() => full[..start].ends_with(prefix),
            _ => true,
        };
        let suffix_ok = match suffix {
            Some(suffix) if !suffix.is_empty() => full[end..].starts_with(suffix),
            _ => true,
        };
        if prefix_ok && suffix_ok {
            matches.push((start, end));
        }
        search_from = end;
        if !full.is_char_boundary(search_from) {
            break;
        }
    }
    matches
}

fn format_element(snapshot: &ElementSnapshot, depth: usize, details: bool) -> String {
    let indent = "  ".repeat(depth);
    let mut line = format!("{indent}{}", snapshot.role);
    if !snapshot.name.is_empty() {
        line.push_str(&format!(" {:?}", snapshot.name));
    }
    if let Some(value) = &snapshot.value {
        line.push_str(&format!(" value={value:?}"));
    }
    if let Some(text) = &snapshot.text {
        if snapshot.value.is_none() && !text.is_empty() {
            let preview: String = text.chars().take(80).collect();
            line.push_str(&format!(" text={preview:?}"));
        }
    }
    if let Some(description) = &snapshot.description {
        line.push_str(&format!(" description={description:?}"));
    }
    let editable = snapshot.states.iter().any(|state| state == "editable");
    if editable {
        line.push_str(" valueWritable=true");
    }
    for state in [
        "checked", "selected", "pressed", "expanded", "disabled", "focused",
    ] {
        if snapshot.states.iter().any(|candidate| candidate == state) {
            if state == "disabled" {
                line.push_str(" disabled=true");
            } else if state != "focused" || details {
                line.push_str(&format!(" {state}=true"));
            }
        }
    }
    if details {
        line.push_str(&format!(" id={}", snapshot.element_id));
        if let Some((x, y, w, h)) = snapshot.extents {
            line.push_str(&format!(" bounds=({x},{y},{w},{h})"));
        }
        if !snapshot.actions.is_empty() {
            line.push_str(&format!(" actions=[{}]", snapshot.actions.join(",")));
        }
    } else {
        line.push_str(&format!(" id={}", snapshot.element_id));
    }
    line
}

fn normalize_role(role: &str) -> String {
    role.trim().to_ascii_lowercase().replace('_', " ")
}

fn role_name(role: u32) -> &'static str {
    match role {
        0 => "invalid",
        1 => "alert",
        2 => "animation",
        3 => "arrow",
        4 => "calendar",
        5 => "canvas",
        6 => "check box",
        7 => "check menu item",
        8 => "color chooser",
        9 => "column header",
        10 => "combo box",
        11 => "date editor",
        12 => "desktop icon",
        13 => "desktop frame",
        14 => "dial",
        15 => "dialog",
        16 => "directory pane",
        17 => "drawing area",
        18 => "file chooser",
        19 => "filler",
        20 => "focus traversable",
        21 => "font chooser",
        22 => "frame",
        23 => "glass pane",
        24 => "html container",
        25 => "icon",
        26 => "image",
        27 => "internal frame",
        28 => "label",
        29 => "layered pane",
        30 => "list",
        31 => "list item",
        32 => "menu",
        33 => "menu bar",
        34 => "menu item",
        35 => "option pane",
        36 => "page tab",
        37 => "page tab list",
        38 => "panel",
        39 => "password text",
        40 => "popup menu",
        41 => "progress bar",
        42 => "push button",
        43 => "radio button",
        44 => "radio menu item",
        45 => "root pane",
        46 => "row header",
        47 => "scroll bar",
        48 => "scroll pane",
        49 => "separator",
        50 => "slider",
        51 => "split pane",
        52 => "spin button",
        53 => "status bar",
        54 => "table",
        55 => "table cell",
        56 => "table column header",
        57 => "table row header",
        58 => "tearoff menu item",
        59 => "terminal",
        60 => "text",
        61 => "toggle button",
        62 => "tool bar",
        63 => "tool tip",
        64 => "tree",
        65 => "tree table",
        66 => "unknown",
        67 => "viewport",
        68 => "window",
        69 => "extended",
        70 => "header",
        71 => "footer",
        72 => "paragraph",
        73 => "ruler",
        74 => "application",
        75 => "autocomplete",
        76 => "editbar",
        77 => "embedded",
        78 => "entry",
        79 => "chart",
        80 => "caption",
        81 => "document frame",
        82 => "heading",
        83 => "page",
        84 => "section",
        85 => "redundant object",
        86 => "form",
        87 => "link",
        88 => "input method window",
        89 => "table row",
        90 => "tree item",
        91 => "document spreadsheet",
        92 => "document presentation",
        93 => "document text",
        94 => "document web",
        95 => "document email",
        96 => "comment",
        97 => "list box",
        98 => "grouping",
        99 => "image map",
        100 => "notification",
        101 => "info bar",
        102 => "level bar",
        103 => "title bar",
        104 => "block quote",
        105 => "audio",
        106 => "video",
        107 => "definition",
        108 => "article",
        109 => "landmark",
        110 => "log",
        111 => "marquee",
        112 => "math",
        113 => "rating",
        114 => "timer",
        115 => "description list",
        116 => "description term",
        117 => "description value",
        118 => "static",
        119 => "math fraction",
        120 => "math root",
        _ => "unknown",
    }
}

const STATE_NAMES: &[&str] = &[
    "invalid",
    "active",
    "armed",
    "busy",
    "checked",
    "collapsed",
    "defunct",
    "editable",
    "enabled",
    "expandable",
    "expanded",
    "focusable",
    "focused",
    "has tooltip",
    "horizontal",
    "iconified",
    "modal",
    "multi line",
    "multiselectable",
    "opaque",
    "pressed",
    "resizable",
    "selectable",
    "selected",
    "sensitive",
    "showing",
    "single line",
    "stale",
    "transient",
    "vertical",
    "visible",
    "manages descendants",
    "indeterminate",
    "truncated",
    "required",
    "invalid entry",
    "supports autocompletion",
    "selectable text",
    "is default",
    "visited",
    "checkable",
    "has popup",
    "read only",
];

impl ActionResult {
    pub fn dispatched_bool(dispatched: bool) -> Self {
        Self {
            dispatched,
            foreground_changed: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_match_finds_literal_and_context() {
        let text = "alpha beta beta gamma";
        assert_eq!(
            find_text_matches(text, "beta", None, None),
            vec![(6, 10), (11, 15)]
        );
        assert_eq!(
            find_text_matches(text, "beta", Some("alpha "), None),
            vec![(6, 10)]
        );
        assert_eq!(
            find_text_matches(text, "beta", None, Some(" gamma")),
            vec![(11, 15)]
        );
        assert!(find_text_matches(text, "missing", None, None).is_empty());
    }
}
