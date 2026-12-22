//! Command Line: a docked panel for SolidCraft where a command is typed as its name, its inputs
//! and its options, on one line or asked for one at a time.
//!
//! The app draws the panel; this component only gets the events (a change of the input field, a
//! press of a button, a click on a row) and answers with the panel's new texts. Every run starts
//! afresh, so what is being typed is kept in the plugin's per-user settings between runs.

pub mod core;

#[cfg(target_arch = "wasm32")]
mod guest {
    wit_bindgen::generate!({ path: "wit", world: "panel-plugin" });

    use super::core::{self, Host, State, View};
    use craft::plugin::types::{Datum, FieldFailure, PluginError, Value as Cell};
    use craft::plugin::ui::{
        self, ButtonSpec, Declarations, DockZone, Field, FieldKind, FormSpec, Layout, ListSpec, Node, PanelSpec, UiEvent, Widget,
    };
    use craft::plugin::{commands, user_storage};
    use serde_json::{Value, json};

    const PANEL: &str = "cli";
    const STATE: &str = "state";

    struct App;

    impl Host for App {
        fn describe(&mut self, command: &str) -> Result<Value, String> {
            self.run("engine.describe", &json!({"command": command}))
        }

        fn run(&mut self, command: &str, args: &Value) -> Result<Value, String> {
            let reply = commands::run(command, &args.to_string()).map_err(reason)?;
            serde_json::from_str(&reply).map_err(|e| e.to_string())
        }
    }

    fn reason(error: PluginError) -> String {
        match error {
            PluginError::CommandFailed(f) => f.reason,
            PluginError::PermissionDenied(what) => format!("not allowed: {what}"),
            PluginError::LimitExceeded(what) => format!("limit reached: {what}"),
            PluginError::InvalidInput(f) | PluginError::InvalidManifest(f) => format!("{}: {}", f.field, f.reason),
            PluginError::Trap(what) | PluginError::Unsupported(what) => what,
            PluginError::Cancelled => "cancelled".into(),
        }
    }

    struct Plugin;

    impl exports::craft::plugin::entry::Guest for Plugin {
        fn execute(entry: String, params: String) -> Result<String, PluginError> {
            let params: Value = serde_json::from_str(&params).map_err(|e| invalid("params", e))?;
            let mut app = App;
            if entry == "exec" {
                let line = params["line"].as_str().ok_or_else(|| invalid("line", "the line to run"))?;
                return core::exec(&mut app, line).map(|reply| reply.to_string()).map_err(|e| invalid("line", e));
            }
            let mut state = load()?;
            let view = match entry.as_str() {
                "open" => {
                    ui::show_panel(PANEL, true)?;
                    let field = format!("{}{}", state.consumed, state.line);
                    state.view(&mut app, field)
                }
                "type" => state.typed(&mut app, &text(&params["value"])),
                "enter" => state.enter(&mut app, false),
                "run" => state.enter(&mut app, true),
                "cancel" => state.cancel(&mut app),
                "pick" => state.pick(&mut app, params["row"].as_str().unwrap_or_default()),
                _ => return Err(invalid("entry", format!("no entry `{entry}`"))),
            };
            user_storage::set(STATE, &state.to_json().to_string())?;
            show(&view)?;
            Ok(json!({"prompt": view.prompt, "rows": view.rows.len()}).to_string())
        }
    }

    /// A text field's value in a panel event: `{"text": "…"}`.
    fn text(value: &Value) -> String {
        value["text"].as_str().or_else(|| value.as_str()).unwrap_or_default().to_string()
    }

    fn load() -> Result<State, PluginError> {
        let stored = user_storage::get(STATE)?;
        let value = stored.and_then(|text| serde_json::from_str::<Value>(&text).ok()).unwrap_or(Value::Null);
        Ok(State::from_json(&value))
    }

    fn show(view: &View) -> Result<(), PluginError> {
        let cell = |path: String, text: &str| Datum { path, value: Cell::Text(text.to_string()) };
        let mut cells = vec![cell("/cli/prompt".into(), &view.prompt), cell("/cli/line".into(), &view.field)];
        for (row, (id, label)) in view.rows.iter().enumerate() {
            cells.push(cell(format!("/out/{row}/id"), id));
            cells.push(cell(format!("/out/{row}/label"), label));
        }
        ui::clear_data(PANEL)?;
        ui::set_data(PANEL, &cells)
    }

    impl exports::craft::plugin::ui_provider::Guest for Plugin {
        /// The same panel as `runtime.ui` in plugin.json.
        fn describe() -> Declarations {
            let button = |label: &str, entry: &str| ButtonSpec { label: label.into(), icon: None, entry: entry.into() };
            let field = |key: &str, label: &str, on_change: Option<&str>| Field {
                key: key.into(),
                label: label.into(),
                kind: FieldKind::Text,
                choices: vec![],
                on_change: on_change.map(Into::into),
            };
            let nodes = vec![
                Node { widget: Widget::Group(vec![1, 2, 3]) },
                Node {
                    widget: Widget::Form(FormSpec {
                        bind: "/cli".into(),
                        fields: vec![field("prompt", "Prompt", None), field("line", "Command", Some("type"))],
                    }),
                },
                Node { widget: Widget::Toolbar(vec![button("Enter", "enter"), button("Run now", "run"), button("Cancel", "cancel")]) },
                Node { widget: Widget::ItemList(ListSpec { bind: "/out".into(), on_select: Some("pick".into()) }) },
            ];
            let panel = PanelSpec {
                id: PANEL.into(),
                title: "Command Line".into(),
                zones: vec![DockZone::Bottom, DockZone::Right],
                layout: Layout { root: 0, nodes },
            };
            Declarations { ui_version: 1, panels: vec![panel], workspaces: vec![] }
        }

        fn on_event(_event: UiEvent) -> Result<(), PluginError> {
            Ok(())
        }

        fn on_enter(_workspace: String) -> Result<(), PluginError> {
            Ok(())
        }

        fn on_exit(_workspace: String) -> Result<(), PluginError> {
            Ok(())
        }
    }

    fn invalid(field: &str, reason: impl ToString) -> PluginError {
        PluginError::InvalidInput(FieldFailure { field: field.into(), reason: reason.to_string() })
    }

    export!(Plugin);
}
