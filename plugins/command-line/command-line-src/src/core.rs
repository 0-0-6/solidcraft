//! The command line itself: what a typed line means, which parameter is asked for next, and what
//! the panel shows. It knows nothing of WebAssembly; `Host` is the app, so it is tested natively.

use serde_json::{Map, Value, json};

include!(concat!(env!("OUT_DIR"), "/commands.rs"));

/// Lines of the log that are kept.
const LOG_LINES: usize = 40;
/// A row of the list is one line: longer text is cut.
const ROW_CHARS: usize = 150;
/// Rows the list shows at most.
const MAX_ROWS: usize = 60;

/// The app, as far as the command line needs it.
pub trait Host {
    /// `engine.describe` of a command: its label and the schema of its parameters.
    fn describe(&mut self, command: &str) -> Result<Value, String>;
    /// Runs a command with its parameters.
    fn run(&mut self, command: &str, args: &Value) -> Result<Value, String>;
}

/// One parameter of a command, read from its input schema.
#[derive(Clone, Debug, PartialEq)]
pub struct Param {
    pub name: String,
    /// The JSON types it takes: "number", "string", "array" and so on.
    pub types: Vec<String>,
    pub default: Option<Value>,
    /// Must be given: the schema requires it and has no default for it.
    pub required: bool,
    pub about: String,
    /// What the description says happens when it is left out ("Default: new.").
    pub usual: String,
    pub choices: Vec<String>,
}

/// What a command takes: its label, its parameters in the schema's order, and its one-line
/// parameter documentation for a command that has no schema yet.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Info {
    pub label: String,
    pub params: Vec<Param>,
    pub known: bool,
    pub doc: String,
}

pub fn info(reply: &Value) -> Info {
    let label = reply["label"].as_str().unwrap_or_default().to_string();
    let doc = reply["params"].as_str().unwrap_or_default().to_string();
    let schema = &reply["input"];
    let Some(properties) = schema["properties"].as_object() else {
        return Info { label, params: Vec::new(), known: schema.is_object(), doc };
    };
    let required: Vec<&str> = schema["required"].as_array().map(|r| r.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    let mut params: Vec<Param> = properties
        .iter()
        // A name the schema keeps only to say where it belongs instead.
        .filter(|(_, property)| !property["description"].as_str().is_some_and(|d| d.starts_with("Refused")))
        .map(|(name, property)| {
            // What stands beside a `$ref` (a default, a description) wins over what it points to.
            let target = resolved(schema, property, 0);
            let own = |key: &str| Some(&property[key]).filter(|v| !v.is_null()).or_else(|| Some(&target[key]).filter(|v| !v.is_null()));
            let default = own("default").cloned();
            let mut types = Vec::new();
            let mut choices = Vec::new();
            collect(schema, property, 0, &mut types, &mut choices);
            let about = own("description").or_else(|| own("title")).and_then(Value::as_str).unwrap_or_default().replace('\n', " ");
            Param {
                name: name.clone(),
                types,
                required: required.contains(&name.as_str()) && default.is_none(),
                default,
                usual: usual(&about),
                about: first_sentence(&about),
                choices,
            }
        })
        .collect();
    // What must be given comes first, in the order the schema requires it (length, width,
    // height); the options follow by name.
    let place = |p: &Param| required.iter().position(|r| *r == p.name).filter(|_| p.required).unwrap_or(usize::MAX);
    params.sort_by_key(place);
    Info { label, params, known: true, doc }
}

/// Follows a `$ref` into the schema's own definitions.
fn resolved<'a>(root: &'a Value, property: &'a Value, depth: usize) -> &'a Value {
    match property["$ref"].as_str().and_then(|r| r.strip_prefix("#/")) {
        Some(path) if depth < 4 => {
            let mut at = root;
            for part in path.split('/') {
                at = &at[part];
            }
            if at.is_null() { property } else { resolved(root, at, depth + 1) }
        }
        _ => property,
    }
}

fn collect(root: &Value, property: &Value, depth: usize, types: &mut Vec<String>, choices: &mut Vec<String>) {
    let property = resolved(root, property, depth);
    let mut add = |t: &str| {
        if t != "null" && !types.iter().any(|have| have == t) {
            types.push(t.to_string());
        }
    };
    match &property["type"] {
        Value::String(t) => add(t),
        Value::Array(list) => list.iter().filter_map(Value::as_str).for_each(&mut add),
        _ => {}
    }
    let mut choice = |value: &Value| {
        let text = value.as_str().map(String::from).unwrap_or_else(|| value.to_string());
        if !value.is_null() && !choices.contains(&text) {
            choices.push(text);
        }
    };
    if let Some(values) = property["enum"].as_array() {
        if property["type"].is_null() && values.iter().any(Value::is_string) {
            add("string");
        }
        values.iter().for_each(&mut choice);
    }
    if !property["const"].is_null() {
        if property["const"].is_string() {
            add("string");
        }
        choice(&property["const"]);
    }
    if depth < 3 {
        for key in ["anyOf", "oneOf"] {
            for option in property[key].as_array().into_iter().flatten() {
                collect(root, option, depth + 1, types, choices);
            }
        }
    }
}

fn first_sentence(text: &str) -> String {
    let end = text.find(". ").map_or(text.len(), |i| i + 1);
    clip(&text[..end], 110)
}

/// The description's own "Default: …" sentence, without the word.
fn usual(text: &str) -> String {
    let Some(at) = text.find("Default: ") else { return String::new() };
    let rest = &text[at + "Default: ".len()..];
    let end = rest.find(". ").unwrap_or(rest.len());
    clip(rest[..end].trim_end_matches('.'), 60)
}

fn clip(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// Which of the plugin's commands a typed name means.
#[derive(Debug, PartialEq)]
pub enum Found {
    One(&'static str),
    Many(Vec<&'static str>),
    None,
}

/// An exact id wins, then a single command whose last word is the name (`box`), then a single
/// one that starts with it, then a single one that holds it.
pub fn find(name: &str) -> Found {
    let name = name.to_lowercase();
    if let Some(id) = COMMANDS.iter().find(|id| **id == name) {
        return Found::One(id);
    }
    let tiers: [&dyn Fn(&str) -> bool; 3] =
        [&|id: &str| id.rsplit('.').next() == Some(name.as_str()), &|id: &str| id.starts_with(&name), &|id: &str| id.contains(&name)];
    let mut all: Vec<&'static str> = Vec::new();
    for tier in tiers {
        let hits: Vec<&'static str> = COMMANDS.iter().copied().filter(|id| tier(id)).collect();
        if hits.len() == 1 {
            return Found::One(hits[0]);
        }
        for hit in hits {
            if !all.contains(&hit) {
                all.push(hit);
            }
        }
    }
    if all.is_empty() { Found::None } else { Found::Many(all) }
}

/// Splits a line at spaces, keeping quoted text and bracketed JSON whole.
pub fn tokens(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut depth = 0usize;
    for c in line.chars() {
        match quote {
            Some(q) => {
                current.push(c);
                if c == q {
                    quote = None;
                }
            }
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                current.push(c);
            }
            None if matches!(c, '[' | '{' | '(') => {
                depth += 1;
                current.push(c);
            }
            None if matches!(c, ']' | '}' | ')') => {
                depth = depth.saturating_sub(1);
                current.push(c);
            }
            None if c.is_whitespace() && depth == 0 => {
                if !current.is_empty() {
                    out.push(std::mem::take(&mut current));
                }
            }
            None => current.push(c),
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

/// `name=value` for one of the command's parameters (any name when the command has no schema):
/// the parameter's name and the value's text. A parameter may be named by a start of its name
/// that no other parameter shares.
fn assignment<'a>(token: &'a str, info: &Info) -> Option<(String, &'a str)> {
    let (key, value) = token.split_once('=')?;
    let ident = !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !key.starts_with(|c: char| c.is_ascii_digit());
    if !ident {
        return None;
    }
    if !info.known || info.params.is_empty() {
        return Some((key.to_string(), value));
    }
    if let Some(p) = info.params.iter().find(|p| p.name == key) {
        return Some((p.name.clone(), value));
    }
    let mut starts = info.params.iter().filter(|p| p.name.starts_with(key));
    match (starts.next(), starts.next()) {
        (Some(p), None) => Some((p.name.clone(), value)),
        _ => None,
    }
}

fn unquoted(text: &str) -> &str {
    let t = text.trim();
    for q in ['"', '\''] {
        if t.len() >= 2 && t.starts_with(q) && t.ends_with(q) {
            return &t[1..t.len() - 1];
        }
    }
    t
}

/// The value a typed text means for a parameter of these types. Text that fits none of them is
/// passed on as text, so the app can say what is wrong with it (or read it as an expression).
pub fn value(types: &[String], text: &str) -> Value {
    let text = text.trim();
    let takes = |t: &str| types.is_empty() || types.iter().any(|have| have == t);
    if let Ok(parsed) = serde_json::from_str::<Value>(text) {
        let fits = match &parsed {
            Value::Number(n) => takes("number") || (takes("integer") && n.is_i64()),
            Value::Bool(_) => takes("boolean"),
            Value::Array(_) => takes("array"),
            Value::Object(_) => takes("object"),
            Value::String(_) => takes("string"),
            Value::Null => true,
        };
        if fits {
            return parsed;
        }
    }
    if takes("boolean") && !types.is_empty() {
        match text.to_lowercase().as_str() {
            "yes" | "y" | "on" | "true" | "1" => return Value::Bool(true),
            "no" | "n" | "off" | "false" | "0" => return Value::Bool(false),
            _ => {}
        }
    }
    if takes("array") && !types.is_empty() && !text.starts_with('[') {
        // `1,2,3` or `1 2 3` for a list.
        let items: Vec<Value> = text.split([',', ' ']).filter(|s| !s.trim().is_empty()).map(|item| value(&[], item)).collect();
        return Value::Array(items);
    }
    Value::String(unquoted(text).to_string())
}

fn shown(value: &Value) -> String {
    match value {
        Value::String(s) if !s.is_empty() && !s.contains(char::is_whitespace) && !s.contains('=') => s.clone(),
        other => other.to_string(),
    }
}

/// The line that runs `command` with `args`.
pub fn echo(command: &str, args: &Map<String, Value>) -> String {
    let mut line = command.to_string();
    for (name, value) in args {
        line.push_str(&format!(" {name}={}", shown(value)));
    }
    line
}

fn brief(reply: &Value) -> String {
    match reply {
        Value::Null => "done".into(),
        Value::Object(o) if o.is_empty() => "done".into(),
        // What a modelling command made: its feature's name, and a warning if it has one.
        Value::Object(o) if o.get("name").is_some_and(Value::is_string) => {
            let name = o["name"].as_str().unwrap_or_default();
            match o.get("warning").and_then(Value::as_str) {
                Some(warning) => clip(&format!("{name} (warning: {warning})"), 90),
                None => name.to_string(),
            }
        }
        other => clip(&other.to_string(), 90),
    }
}

/// What is kept between two keystrokes: every run of the plugin starts afresh.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    /// The command being filled in, if any.
    pub command: Option<String>,
    pub args: Map<String, Value>,
    /// The parameter the person clicked to set next.
    pub focus: Option<String>,
    /// The input field's text that is not yet entered.
    pub line: String,
    /// The start of the field's text that was already entered with `;`.
    pub consumed: String,
    /// Oldest first: the text, and for a command that ran, the line that runs it again.
    pub log: Vec<(String, Option<String>)>,
}

/// What the panel shows after an action.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct View {
    pub prompt: String,
    /// The input field's text.
    pub field: String,
    /// The list: each row's id and text.
    pub rows: Vec<(String, String)>,
}

impl State {
    pub fn from_json(value: &Value) -> Self {
        let text = |key: &str| value[key].as_str().unwrap_or_default().to_string();
        Self {
            command: value["command"].as_str().filter(|c| COMMANDS.contains(c)).map(String::from),
            args: value["args"].as_object().cloned().unwrap_or_default(),
            focus: value["focus"].as_str().map(String::from),
            line: text("line"),
            consumed: text("consumed"),
            log: value["log"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|entry| Some((entry["text"].as_str()?.to_string(), entry["line"].as_str().map(String::from))))
                .collect(),
        }
    }

    pub fn to_json(&self) -> Value {
        json!({
            "command": self.command,
            "args": self.args,
            "focus": self.focus,
            "line": self.line,
            "consumed": self.consumed,
            "log": self.log.iter().map(|(text, line)| json!({"text": text, "line": line})).collect::<Vec<_>>(),
        })
    }

    fn say(&mut self, text: impl Into<String>) {
        self.note(text.into(), None);
    }

    fn note(&mut self, text: String, line: Option<String>) {
        self.log.push((text, line));
        if self.log.len() > LOG_LINES {
            let extra = self.log.len() - LOG_LINES;
            self.log.drain(..extra);
        }
    }

    fn missing<'a>(&self, info: &'a Info) -> Option<&'a Param> {
        info.params.iter().find(|p| p.required && !self.args.contains_key(&p.name))
    }

    /// The parameter a bare value goes to: the one clicked, else the next one that must be given.
    fn current<'a>(&self, info: &'a Info) -> Option<&'a Param> {
        self.focus.as_ref().and_then(|name| info.params.iter().find(|p| &p.name == name)).or_else(|| self.missing(info))
    }

    fn set(&mut self, info: &Info, name: &str, text: &str) {
        let types = info.params.iter().find(|p| p.name == name).map(|p| p.types.clone()).unwrap_or_default();
        self.args.insert(name.to_string(), value(&types, text));
    }

    /// Inline arguments after a command's name: `name=value`, and bare values for the parameters
    /// in order, those that must be given first.
    fn inline(&mut self, info: &Info, rest: &[String]) -> Result<(), String> {
        for token in rest {
            if let Some((name, text)) = assignment(token, info) {
                self.set(info, &name, text);
                continue;
            }
            let next = self
                .missing(info)
                .or_else(|| info.params.iter().find(|p| !self.args.contains_key(&p.name)))
                .map(|p| p.name.clone())
                .ok_or_else(|| format!("`{token}`: no parameter is left for it; use name=value"))?;
            self.set(info, &next, token);
        }
        Ok(())
    }

    fn start(&mut self, host: &mut dyn Host, id: &'static str, rest: &[String], force: bool) {
        let info = match host.describe(id) {
            Ok(reply) => info(&reply),
            Err(e) => return self.say(format!("✗ {id}: {e}")),
        };
        self.command = Some(id.to_string());
        self.args.clear();
        self.focus = None;
        if let Err(e) = self.inline(&info, rest) {
            self.say(format!("✗ {e}"));
            return;
        }
        let complete = self.missing(&info).is_none();
        let nothing_to_ask = info.known && info.params.is_empty();
        if complete && (!rest.is_empty() || nothing_to_ask || force) {
            self.execute(host);
        } else if force {
            self.require(&info);
        }
    }

    fn require(&mut self, info: &Info) {
        if let Some(p) = self.missing(info) {
            self.say(format!("✗ {} is needed first", p.name));
        }
    }

    fn execute(&mut self, host: &mut dyn Host) {
        let Some(id) = self.command.clone() else { return };
        let line = echo(&id, &self.args);
        match host.run(&id, &Value::Object(self.args.clone())) {
            Ok(reply) => {
                self.note(format!("✓ {line}  →  {}", brief(&reply)), Some(line));
                self.command = None;
                self.args.clear();
                self.focus = None;
            }
            // The command stays, with what was entered, so a value can be put right.
            Err(e) => self.say(format!("✗ {line}: {e}")),
        }
    }

    /// One entered line. `force` runs the command with what it has, as Run now does. False when
    /// the line named no single command, so the text stays in the field to go on from.
    fn submit(&mut self, host: &mut dyn Host, text: &str, force: bool) -> bool {
        let text = text.trim();
        let Some(id) = self.command.clone() else {
            if text.is_empty() {
                return true;
            }
            if text == "help" || text == "?" {
                for line in HELP {
                    self.say(*line);
                }
                return true;
            }
            let all = tokens(text);
            let Some(name) = all.first() else { return true };
            return match find(name) {
                Found::One(id) => {
                    self.start(host, id, &all[1..], force);
                    true
                }
                Found::Many(hits) => {
                    self.say(format!("{} commands match `{name}`: keep typing, or click one", hits.len()));
                    false
                }
                Found::None => {
                    self.say(format!("✗ no command matches `{name}` (the plugin's manifest lists the ones it may run)"));
                    false
                }
            };
        };
        let info = match host.describe(&id) {
            Ok(reply) => info(&reply),
            Err(e) => {
                self.say(format!("✗ {id}: {e}"));
                return true;
            }
        };
        let was_missing = self.missing(&info).is_some();
        if text.is_empty() {
            if self.focus.take().is_some() && !force {
                return true;
            }
            if self.missing(&info).is_some() {
                self.require(&info);
            } else {
                self.execute(host);
            }
            return true;
        }
        let all = tokens(text);
        let assigned: Vec<(String, &str)> = all.iter().filter_map(|t| assignment(t, &info)).collect();
        if assigned.len() == all.len() {
            for (name, value) in assigned {
                self.set(&info, &name, value);
            }
        } else if let Some(name) = self.current(&info).map(|p| p.name.clone()) {
            self.set(&info, &name, text);
            self.focus = None;
        } else {
            self.say("✗ type name=value to set an option, or enter an empty line to run");
            return true;
        }
        let complete = self.missing(&info).is_none();
        if force {
            if complete { self.execute(host) } else { self.require(&info) }
        } else if complete && was_missing {
            // The last value that had to be given: run, as a command line does.
            self.execute(host);
        }
        true
    }

    /// The input field changed to `raw`. Each `;` enters what is before it, as the Enter button
    /// does, so a whole exchange can be typed without leaving the field.
    pub fn typed(&mut self, host: &mut dyn Host, raw: &str) -> View {
        if !raw.starts_with(&self.consumed) {
            self.consumed.clear();
        }
        let mut rest = raw[self.consumed.len()..].to_string();
        while let Some(at) = rest.find(';') {
            let entered: String = rest[..at].to_string();
            self.submit(host, &entered, false);
            self.consumed.push_str(&rest[..=at]);
            rest = rest[at + 1..].to_string();
        }
        self.line = rest;
        self.view(host, raw.to_string())
    }

    pub fn enter(&mut self, host: &mut dyn Host, force: bool) -> View {
        let line = std::mem::take(&mut self.line);
        self.consumed.clear();
        if !self.submit(host, &line, force) {
            self.line = line;
        }
        let field = self.line.clone();
        self.view(host, field)
    }

    pub fn cancel(&mut self, host: &mut dyn Host) -> View {
        if let Some(id) = self.command.take() {
            self.say(format!("{id} cancelled"));
        }
        self.args.clear();
        self.focus = None;
        self.line.clear();
        self.consumed.clear();
        self.view(host, String::new())
    }

    /// A click on a row of the list.
    pub fn pick(&mut self, host: &mut dyn Host, row: &str) -> View {
        self.consumed.clear();
        if let Some(name) = row.strip_prefix("param:") {
            if self.command.is_some() {
                self.focus = Some(name.to_string());
                self.line.clear();
            }
        } else if let Some(index) = row.strip_prefix("log:").and_then(|i| i.parse::<usize>().ok()) {
            if let (None, Some((_, Some(line)))) = (&self.command, self.log.get(index)) {
                self.line = line.clone();
            }
        } else if let Some(id) = COMMANDS.iter().copied().find(|id| *id == row) {
            self.command = None;
            self.line.clear();
            self.start(host, id, &[], false);
        }
        let field = self.line.clone();
        self.view(host, field)
    }

    pub fn view(&mut self, host: &mut dyn Host, field: String) -> View {
        let mut rows = Vec::new();
        let prompt = match self.command.clone() {
            Some(id) => match host.describe(&id) {
                Ok(reply) => {
                    let info = info(&reply);
                    let current = self.current(&info).map(|p| p.name.clone());
                    param_rows(&info, &self.args, current.as_deref(), &mut rows);
                    match self.current(&info) {
                        Some(p) => format!("{id} › {}{}:", p.name, hint(p, self.args.get(&p.name))),
                        None if info.params.is_empty() && !info.known => format!("{id} › name=value, or an empty line to run:"),
                        None => format!("{id} › empty line to run, or option=value:"),
                    }
                }
                Err(e) => format!("{id}: {e}"),
            },
            None => {
                let typed = tokens(&self.line);
                if let Some(name) = typed.first() {
                    match find(name) {
                        Found::One(id) => {
                            if let Ok(reply) = host.describe(id) {
                                let info = info(&reply);
                                rows.push((id.to_string(), format!("{id} — {}", info.label)));
                                let mut preview = State { command: Some(id.to_string()), ..State::default() };
                                // What is typed so far already shows as set.
                                let _ = preview.inline(&info, &typed[1..]);
                                param_rows(&info, &preview.args, None, &mut rows);
                            }
                        }
                        Found::Many(hits) => rows.extend(hits.iter().map(|id| (id.to_string(), id.to_string()))),
                        Found::None => rows.push(("none".into(), format!("no command matches `{name}`"))),
                    }
                }
                "Command (help for help):".to_string()
            }
        };
        for (index, (text, _)) in self.log.iter().enumerate().rev() {
            rows.push((format!("log:{index}"), text.clone()));
        }
        rows.truncate(MAX_ROWS);
        View { prompt, field, rows }
    }
}

fn hint(p: &Param, set: Option<&Value>) -> String {
    let mut parts = Vec::new();
    if !p.choices.is_empty() {
        parts.push(p.choices.join("|"));
    } else if !p.types.is_empty() {
        parts.push(p.types.join("|"));
    }
    let text = if parts.is_empty() { String::new() } else { format!(" ({})", parts.join(", ")) };
    match set.or(p.default.as_ref()) {
        Some(v) => format!("{text} <{}>", shown(v)),
        None if !p.usual.is_empty() => format!("{text} <{}>", p.usual),
        None => text,
    }
}

fn param_rows(info: &Info, args: &Map<String, Value>, current: Option<&str>, rows: &mut Vec<(String, String)>) {
    // A row is one line tall, so the one-line documentation only stands in for a missing schema.
    if !info.known && !info.doc.is_empty() {
        rows.push(("doc".into(), format!("  {}", clip(&info.doc, ROW_CHARS))));
    }
    for p in &info.params {
        let mark = if current == Some(p.name.as_str()) {
            "▸"
        } else if args.contains_key(&p.name) {
            "✓"
        } else {
            " "
        };
        let state = match (args.get(&p.name), &p.default) {
            (Some(v), _) => format!(" = {}", shown(v)),
            (None, Some(d)) => format!(" = {} (default)", shown(d)),
            (None, None) if p.required => " (needed)".to_string(),
            (None, None) if !p.usual.is_empty() => format!(" = {} (default)", p.usual),
            (None, None) => String::new(),
        };
        let kind = if p.choices.is_empty() { p.types.join("|") } else { p.choices.join("|") };
        let about = if p.about.is_empty() { String::new() } else { format!(" — {}", p.about) };
        rows.push((format!("param:{}", p.name), clip(&format!("{mark} {}{state}   [{}]{about}", p.name, clip(&kind, 40)), ROW_CHARS)));
    }
    // Parameters given that the schema does not name.
    for (name, v) in args.iter().filter(|(name, _)| !info.params.iter().any(|p| &p.name == *name)) {
        rows.push((format!("param:{name}"), format!("✓ {name} = {}", shown(v))));
    }
}

/// One line, run at once: a command's name, then `name=value` or bare values. For programs,
/// and for the entry's own form.
pub fn exec(host: &mut dyn Host, line: &str) -> Result<Value, String> {
    let all = tokens(line);
    let name = all.first().ok_or("an empty line")?;
    if name == "help" || name == "?" {
        return Ok(json!({"help": HELP, "commands": COMMANDS}));
    }
    let id = match find(name) {
        Found::One(id) => id,
        Found::Many(hits) => return Err(format!("`{name}` matches {} commands: {}", hits.len(), hits.join(", "))),
        Found::None => return Err(format!("no command matches `{name}`")),
    };
    let info = info(&host.describe(id)?);
    let mut state = State { command: Some(id.to_string()), ..State::default() };
    state.inline(&info, &all[1..])?;
    if let Some(p) = state.missing(&info) {
        return Err(format!("{id} needs {}", p.name));
    }
    let reply = host.run(id, &Value::Object(state.args.clone()))?;
    Ok(json!({"command": id, "args": state.args, "reply": reply}))
}

const HELP: &[&str] = &[
    "Type a command's name, or part of it (`box` finds solid.box), then Enter. The list shows its parameters and defaults.",
    "Each value it needs is asked for in turn. `name=value` sets any option at any time; click a parameter to set that one next.",
    "An empty line runs the command with the defaults that are left; Run now does the same at any point; Cancel drops it.",
    "One line also works: `solid.box length=40 width=20 height=5`, or bare values in order: `solid.box 40 20 5`.",
    "`;` enters a line without leaving the field: `box;40;20;5;`. Click a ✓ line in the log to bring its command back.",
];

#[cfg(test)]
mod tests;
