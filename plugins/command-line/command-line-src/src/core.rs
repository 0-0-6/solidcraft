//! The command line itself: `Name input input Option=value`. What a typed line means, what is
//! asked for next, and what the panel shows. It knows nothing of WebAssembly; `Host` is the app,
//! so it is tested natively. The names, inputs and options are the table in `verbs.txt`.

use std::sync::OnceLock;

use serde_json::{Map, Value, json};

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
    /// Its coordinates are plain numbers, or it is a plain number that is a length: SolidCraft
    /// reads those in mm, whatever unit the design has.
    pub mm: bool,
}

impl Param {
    /// The value it has when it is left out, as text; empty when the app does not say.
    fn unset(&self) -> String {
        self.default.as_ref().map_or_else(|| self.usual.clone(), |d| d.as_str().map_or_else(|| d.to_string(), String::from))
    }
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
            let coordinates = items(schema, property, 0);
            let text = |t: &[String]| t.iter().any(|t| t == "string");
            let mm = if coordinates.is_empty() { !text(&types) && about.contains("in mm") } else { !text(&coordinates) };
            Param {
                name: name.clone(),
                mm,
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

/// The types of what a point's list holds, at any depth of lists.
fn items(root: &Value, property: &Value, depth: usize) -> Vec<String> {
    let property = resolved(root, property, 0);
    let mut out = Vec::new();
    if depth > 5 {
        return out;
    }
    if property["items"].is_object() {
        let inner = items(root, &property["items"], depth + 1);
        if inner.is_empty() {
            collect(root, &property["items"], 0, &mut out, &mut Vec::new());
        }
        out.extend(inner);
    }
    for key in ["anyOf", "oneOf"] {
        for option in property[key].as_array().into_iter().flatten() {
            out.extend(items(root, option, depth + 1));
        }
    }
    out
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

/// How the text typed for an input or option is read, and where it comes from when it is not
/// typed.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// As the command's schema says.
    Schema,
    Text,
    Choice(Vec<String>),
    Point,
    /// This many points or more.
    Points(usize),
    /// A direction in space.
    Dir,
    /// A place in space, as a construction command refers to it.
    At,
    /// A plane by name, or the n-th selected face.
    Plane(usize),
    /// The sketches of a loft.
    Sketches,
    Names,
    Edges,
    Faces,
    Face,
    Bodies,
    Body,
    /// The selected bodies after the first.
    Tools,
    Ents,
    /// Everything that is selected.
    Selection,
    /// The n-th selected piece of sketch geometry.
    Ent(usize),
}

impl Kind {
    fn of(text: &str) -> Self {
        match text {
            "" => Kind::Schema,
            "text" | "name" => Kind::Text,
            "point" => Kind::Point,
            "points1" => Kind::Points(1),
            "points2" => Kind::Points(2),
            "dir" => Kind::Dir,
            "at" => Kind::At,
            "plane1" => Kind::Plane(0),
            "plane2" => Kind::Plane(1),
            "sketches" => Kind::Sketches,
            "names" => Kind::Names,
            "edges" => Kind::Edges,
            "faces" => Kind::Faces,
            "face" => Kind::Face,
            "bodies" => Kind::Bodies,
            "body" => Kind::Body,
            "tools" => Kind::Tools,
            "ents" => Kind::Ents,
            "selection" => Kind::Selection,
            "ent1" => Kind::Ent(0),
            "ent2" => Kind::Ent(1),
            "ent3" => Kind::Ent(2),
            choices => Kind::Choice(choices.split('|').map(String::from).collect()),
        }
    }

    /// Takes any number of values.
    fn list(&self) -> bool {
        matches!(
            self,
            Kind::Points(_) | Kind::Sketches | Kind::Names | Kind::Edges | Kind::Faces | Kind::Bodies | Kind::Tools | Kind::Ents | Kind::Selection
        )
    }

    /// Comes from what is selected in the view when it is not typed: what to select.
    fn selects(&self) -> Option<&'static str> {
        Some(match self {
            Kind::Edges => "edges",
            Kind::Faces => "faces",
            Kind::Face => "a face",
            Kind::Bodies => "bodies",
            Kind::Body => "a body",
            Kind::Tools => "more bodies",
            Kind::Ents | Kind::Ent(_) => "sketch geometry",
            Kind::Selection => "something",
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Slot {
    pub name: String,
    pub kind: Kind,
    /// The value an empty line takes, until the command has been used.
    pub default: Option<String>,
}

/// One command of the command line: a row of `verbs.txt`.
#[derive(Clone, Debug, PartialEq)]
pub struct Verb {
    pub name: String,
    pub others: Vec<String>,
    pub id: String,
    pub inputs: Vec<Slot>,
    pub options: Vec<Slot>,
    /// Always sent.
    pub fixed: Vec<(String, String)>,
}

pub fn verbs() -> &'static [Verb] {
    static VERBS: OnceLock<Vec<Verb>> = OnceLock::new();
    VERBS.get_or_init(|| include_str!("../../verbs.txt").lines().filter_map(verb).collect())
}

fn verb(line: &str) -> Option<Verb> {
    let line = line.trim_end();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let mut columns = line.split(" |").map(str::trim);
    let mut names = columns.next()?.split(',').map(|n| n.trim().to_string());
    let name = names.next()?;
    let id = columns.next()?.to_string();
    let (mut inputs, mut fixed) = (Vec::new(), Vec::new());
    for word in columns.next().unwrap_or_default().split_whitespace() {
        match word.split_once('!') {
            Some((name, value)) => fixed.push((name.to_string(), value.to_string())),
            None => inputs.push(slot(word)),
        }
    }
    let options = columns.next().unwrap_or_default().split_whitespace().map(slot).collect();
    Some(Verb { name, others: names.collect(), id, inputs, options, fixed })
}

fn slot(word: &str) -> Slot {
    let (word, default) = word.split_once('=').map_or((word, None), |(w, d)| (w, Some(d.to_string())));
    let (name, kind) = word.split_once(':').unwrap_or((word, ""));
    Slot { name: name.to_string(), kind: Kind::of(kind), default }
}

/// Names are compared without case, `_` and `-`.
fn plain(name: &str) -> String {
    name.chars().filter(|c| !matches!(c, '_' | '-')).flat_map(char::to_lowercase).collect()
}

/// `top_radius` as it is shown: `TopRadius`.
fn title(name: &str) -> String {
    name.split('_')
        .map(|word| {
            let mut chars = word.chars();
            chars.next().map(|c| c.to_uppercase().collect::<String>() + chars.as_str()).unwrap_or_default()
        })
        .collect()
}

/// Which command a typed name means.
#[derive(Debug, PartialEq)]
pub enum Found {
    One(&'static Verb),
    Many(Vec<&'static Verb>),
    None,
}

/// A command's own name, another name of it or its SolidCraft id wins; then a single name that
/// starts with the text; then a single one that holds it.
pub fn find(text: &str) -> Found {
    let text = plain(text);
    if text.is_empty() {
        return Found::None;
    }
    if let Some(v) = verbs().iter().find(|v| plain(&v.name) == text || v.others.iter().any(|o| plain(o) == text) || plain(&v.id) == text) {
        return Found::One(v);
    }
    let starts = |v: &&Verb| plain(&v.name).starts_with(&text) || v.others.iter().any(|o| plain(o).starts_with(&text));
    let mut hits: Vec<&'static Verb> = verbs().iter().filter(starts).collect();
    if hits.is_empty() {
        hits = verbs().iter().filter(|v| plain(&v.name).contains(&text) || plain(&v.id).contains(&text)).collect();
    }
    match hits.len() {
        0 => Found::None,
        1 => Found::One(hits[0]),
        _ => Found::Many(hits),
    }
}

/// Splits text at the places `cut` says, but not inside quotes or brackets.
fn split(text: &str, cut: impl Fn(char) -> bool) -> Vec<String> {
    let (mut out, mut current) = (Vec::new(), String::new());
    let (mut quote, mut depth) = (None, 0usize);
    for c in text.chars() {
        match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                }
            }
            None => match c {
                '"' => quote = Some(c),
                '[' | '{' | '(' => depth += 1,
                ']' | '}' | ')' => depth = depth.saturating_sub(1),
                _ if depth == 0 && cut(c) => {
                    out.push(std::mem::take(&mut current));
                    continue;
                }
                _ => {}
            },
        }
        current.push(c);
    }
    out.push(current);
    out
}

pub fn tokens(line: &str) -> Vec<String> {
    split(line, char::is_whitespace).into_iter().filter(|t| !t.is_empty()).collect()
}

/// Where the text up to an Enter ends, and where the text after it starts: a `;`, or two spaces,
/// outside quotes and brackets.
fn enter_at(text: &str) -> Option<(usize, usize)> {
    let (mut quote, mut depth, mut space) = (false, 0usize, None);
    for (at, c) in text.char_indices() {
        if quote || depth > 0 {
            space = None;
        }
        match c {
            '"' => quote = !quote,
            '[' | '{' | '(' if !quote => depth += 1,
            ']' | '}' | ')' if !quote => depth = depth.saturating_sub(1),
            ';' if !quote && depth == 0 => return Some((at, at + 1)),
            ' ' if !quote && depth == 0 => {
                if let Some(first) = space {
                    return Some((first, at + 1));
                }
                space = Some(at);
                continue;
            }
            _ => {}
        }
        space = None;
    }
    None
}

fn unquoted(text: &str) -> &str {
    let t = text.trim();
    t.strip_prefix('"').and_then(|t| t.strip_suffix('"')).unwrap_or(t)
}

/// Text as it is typed on a line: in quotes when it holds a space.
fn quoted(text: &str) -> String {
    let whole = text.starts_with(['[', '{', '"']);
    if !whole && (text.is_empty() || text.contains([' ', ';', '='])) { format!("\"{text}\"") } else { text.to_string() }
}

/// The value a typed text means for a parameter of these types. A number for a parameter that
/// also takes an expression goes as text, which the app reads in the design's own units.
pub fn value(types: &[String], text: &str) -> Value {
    let quoted = text.trim().starts_with('"');
    let text = unquoted(text);
    let takes = |t: &str| types.iter().any(|have| have == t);
    if quoted && (takes("string") || types.is_empty()) {
        return json!(text);
    }
    if let Ok(parsed) = serde_json::from_str::<Value>(text) {
        let fits = match &parsed {
            Value::Number(_) if takes("string") => return json!(text),
            Value::Number(n) => types.is_empty() || takes("number") || (takes("integer") && n.is_i64()),
            Value::Bool(_) => types.is_empty() || takes("boolean"),
            Value::Array(_) => types.is_empty() || takes("array"),
            Value::Object(_) => types.is_empty() || takes("object"),
            Value::String(_) | Value::Null => false,
        };
        if fits {
            return parsed;
        }
    }
    if takes("boolean") {
        match text.to_lowercase().as_str() {
            "yes" | "y" | "on" | "1" => return json!(true),
            "no" | "n" | "off" | "0" => return json!(false),
            _ => {}
        }
    }
    if takes("array") && !takes("string") {
        return Value::Array(split(text, |c| c == ',').iter().map(|item| value(&[], item)).collect());
    }
    json!(text)
}

/// A choice, by its start and in any case; other text as it is.
fn choice(choices: &[String], text: &str) -> String {
    let typed = plain(text);
    let exact = choices.iter().find(|c| plain(c) == typed);
    let mut starts = choices.iter().filter(|c| !typed.is_empty() && plain(c).starts_with(&typed));
    exact.or_else(|| starts.next()).cloned().unwrap_or_else(|| text.to_string())
}

/// What reading a line's points needs.
struct Reading {
    /// Millimetres in one of the design's units.
    unit: f64,
    /// The last point given in numbers, which `@dx,dy` goes from.
    before: Option<Vec<f64>>,
}

impl Reading {
    /// `x,y`, `x,y,z`, or `@dx,dy` from the point before; a point's name as text. Coordinates go
    /// as text, which SolidCraft reads in the design's unit; `mm` ones must be numbers in mm.
    fn point(&mut self, text: &str, mm: bool) -> Result<Value, String> {
        let (relative, body) = text.strip_prefix('@').map_or((false, text), |rest| (true, rest));
        if body.starts_with(['[', '{']) {
            return serde_json::from_str(body).map_err(|_| format!("`{text}` is not a point"));
        }
        let parts: Vec<String> = split(body, |c| c == ',').iter().map(|p| unquoted(p).to_string()).collect();
        if parts.len() < 2 && !relative && body.parse::<f64>().is_err() {
            return Ok(json!(unquoted(body)));
        }
        if !(2..=3).contains(&parts.len()) || parts.iter().any(String::is_empty) {
            return Err(format!("`{text}` is not a point: type it as x,y or x,y,z"));
        }
        let mut at: Option<Vec<f64>> = parts.iter().map(|p| p.parse().ok().filter(|v: &f64| v.is_finite())).collect();
        if relative {
            let (Some(at), Some(from)) = (&mut at, &self.before) else {
                return Err(format!("`{text}` needs numbers, and a point in numbers before it"));
            };
            at.iter_mut().zip(from).for_each(|(d, f)| *d += f);
        }
        self.before = at.clone();
        match at {
            Some(at) if mm => Ok(json!(at.iter().map(|v| v * self.unit).collect::<Vec<_>>())),
            Some(at) => Ok(Value::Array(at.iter().map(|v| json!(v.to_string())).collect())),
            None if mm => Err(format!("`{text}` must be plain numbers here")),
            None => Ok(json!(parts)),
        }
    }
}

fn direction(text: &str) -> Result<Value, String> {
    let (sign, axis) = text.strip_prefix('-').map_or((1, text), |rest| (-1, rest));
    if let Some(at) = ["x", "y", "z"].iter().position(|a| axis.eq_ignore_ascii_case(a)) {
        return Ok(json!((0..3).map(|i| if i == at { sign } else { 0 }).collect::<Vec<i32>>()));
    }
    let parts: Option<Vec<f64>> = text.split(',').map(|p| p.trim().parse().ok()).collect();
    parts.filter(|p| p.len() == 3).map(|p| json!(p)).ok_or_else(|| format!("`{text}` is not a direction: type X, Y, Z or x,y,z"))
}

fn names(texts: &[String]) -> Vec<Value> {
    texts.iter().flat_map(|t| split(t, |c| c == ',')).map(|n| unquoted(&n).to_string()).filter(|n| !n.is_empty()).map(|n| json!(n)).collect()
}

fn typed_value(slot: &Slot, info: &Info, texts: &[String], reading: &mut Reading) -> Result<Value, String> {
    let first = texts.first().map(String::as_str).unwrap_or_default();
    let param = info.params.iter().find(|p| p.name == slot.name);
    let mm = param.is_some_and(|p| p.mm);
    Ok(match &slot.kind {
        Kind::Schema => match param {
            Some(p) if !p.choices.is_empty() && !p.types.iter().any(|t| t == "number") => json!(choice(&p.choices, unquoted(first))),
            Some(p) => match value(&p.types, first) {
                Value::Number(n) if mm => json!(n.as_f64().unwrap_or_default() * reading.unit),
                other => other,
            },
            None => value(&[], first),
        },
        Kind::Choice(choices) => json!(choice(choices, unquoted(first))),
        Kind::Text => json!(unquoted(first)),
        Kind::Point => reading.point(first, mm)?,
        Kind::Points(_) => Value::Array(texts.iter().map(|t| reading.point(t, mm)).collect::<Result<_, _>>()?),
        Kind::Dir => direction(first)?,
        Kind::At => match reading.point(first, true)? {
            Value::Array(at) if at.len() == 3 => json!({"point": at}),
            Value::Object(reference) => Value::Object(reference),
            _ => return Err(format!("`{first}` is not a place: type it as x,y,z")),
        },
        Kind::Plane(_) if first.starts_with('{') => value(&[], first),
        Kind::Plane(_) => json!({"plane": unquoted(first)}),
        Kind::Sketches => Value::Array(names(texts).into_iter().map(|n| json!({"sketch": n})).collect()),
        Kind::Face => reading.point(first, true)?,
        Kind::Edges | Kind::Faces => Value::Array(texts.iter().map(|t| reading.point(t, true)).collect::<Result<_, _>>()?),
        Kind::Names | Kind::Bodies | Kind::Tools | Kind::Ents => Value::Array(names(texts)),
        Kind::Selection => Value::Array(names(texts).into_iter().map(|n| json!({"type": "body", "name": n})).collect()),
        Kind::Body | Kind::Ent(_) => json!(unquoted(first)),
    })
}

/// Refuses a wrong value where it is typed, before the command is complete.
fn check(slot: &Slot, info: &Info, text: &str) -> Result<(), String> {
    typed_value(slot, info, &[text.to_string()], &mut Reading { unit: 1.0, before: Some(vec![0.0; 3]) }).map(|_| ())
}

fn millimetres(unit: &str) -> f64 {
    match unit {
        "cm" => 10.0,
        "m" => 1000.0,
        "in" => 25.4,
        "ft" => 304.8,
        _ => 1.0,
    }
}

/// What is selected in the view, sorted by what commands take.
#[derive(Clone, Debug, Default, PartialEq)]
struct Picked {
    edges: Vec<Value>,
    faces: Vec<Value>,
    /// The body of each face.
    face_bodies: Vec<String>,
    bodies: Vec<String>,
    ents: Vec<String>,
    all: Vec<Value>,
}

impl Picked {
    fn of(reply: &Value) -> Self {
        let mut picked = Picked::default();
        let mut on = Vec::new();
        for item in reply["items"].as_array().into_iter().flatten() {
            let text = |key: &str| item[key].as_str().unwrap_or_default().to_string();
            picked.all.push(item.clone());
            match item["type"].as_str().unwrap_or_default() {
                "edge" => {
                    picked.edges.push(json!({"body": item["body"], "index": item["index"]}));
                    on.push(text("body"));
                }
                "face" => {
                    picked.faces.push(item["point"].clone());
                    picked.face_bodies.push(text("body"));
                    on.push(text("body"));
                }
                "body" => picked.bodies.push(text("name")),
                "sketch_curve" | "sketch_point" => picked.ents.push(text("id")),
                "sketch_midpoint" => picked.ents.push(format!("mid:{}", text("id"))),
                _ => {}
            }
        }
        // A click in the view picks a face or an edge: its body is meant where a body is asked for.
        if picked.bodies.is_empty() {
            for body in on {
                if !picked.bodies.contains(&body) {
                    picked.bodies.push(body);
                }
            }
        }
        picked
    }

    fn fill(&self, kind: &Kind) -> Option<Value> {
        let some = |list: Vec<Value>| (!list.is_empty()).then_some(Value::Array(list));
        match kind {
            Kind::Edges => some(self.edges.clone()),
            Kind::Faces => some(self.faces.clone()),
            Kind::Face => self.faces.first().cloned(),
            Kind::Plane(n) => self.faces.get(*n).map(|at| json!({"face": at, "body": self.face_bodies.get(*n)})),
            Kind::Bodies => some(self.bodies.iter().map(|b| json!(b)).collect()),
            Kind::Tools => some(self.bodies.iter().skip(1).map(|b| json!(b)).collect()),
            Kind::Body => self.bodies.first().map(|b| json!(b)),
            Kind::Ents => some(self.ents.iter().map(|e| json!(e)).collect()),
            Kind::Selection => some(self.all.clone()),
            Kind::Ent(n) => self.ents.get(*n).map(|e| json!(e)),
            _ => None,
        }
    }
}

fn brief(reply: &Value) -> String {
    match reply {
        Value::Null => String::new(),
        Value::Object(o) if o.is_empty() => String::new(),
        // What a modelling command made: its feature's name, and a warning if it has one.
        Value::Object(o) if o.get("name").is_some_and(Value::is_string) => {
            let name = o["name"].as_str().unwrap_or_default();
            match o.get("warning").and_then(Value::as_str) {
                Some(warning) => clip(&format!("{name} (warning: {warning})"), 90),
                None => name.to_string(),
            }
        }
        // What a sketch command drew.
        Value::Object(o) if o.get("created").is_some_and(|c| c["curves"].is_array()) => {
            let ids: Vec<&str> = ["curves", "points"]
                .iter()
                .filter_map(|k| o["created"][k].as_array())
                .find(|a| !a.is_empty())
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            clip(&ids.join(" "), 90)
        }
        other => clip(&other.to_string(), 110),
    }
}

/// One entered value: the parameter and what was typed for it.
pub type Entered = (String, Vec<String>);

/// What is kept between two keystrokes: every run of the plugin starts afresh.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    /// The command being filled in, if any, by its name.
    pub command: Option<String>,
    /// In the order they were entered.
    pub args: Vec<Entered>,
    /// The option that was clicked, to be typed next.
    pub focus: Option<String>,
    /// The list shows every option the command has.
    pub all: bool,
    /// The input field's text that is not yet entered.
    pub line: String,
    /// The start of the field's text that was already entered.
    pub consumed: String,
    /// The last command that ran, as a line.
    pub last: Option<String>,
    /// The inputs each command was last given: what an empty line takes.
    pub used: Map<String, Value>,
    /// Oldest first: the text, and for a command that ran, the line that runs it again.
    pub log: Vec<(String, Option<String>)>,
    /// What each row of the list stands for: the app names a clicked row by its place.
    pub shown: Vec<String>,
}

/// What the panel shows after an action.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct View {
    pub prompt: String,
    /// The input field's text.
    pub field: String,
    /// The list: what each row stands for, and its text.
    pub rows: Vec<(String, String)>,
}

/// A command being filled in, with what the app says about it and what is selected.
struct Active {
    verb: &'static Verb,
    info: Info,
    picked: Picked,
}

impl Active {
    fn new(host: &mut dyn Host, verb: &'static Verb) -> Result<Self, String> {
        let info = info(&host.describe(&verb.id)?);
        let selected = |i: &Slot| i.kind.selects().is_some() || matches!(i.kind, Kind::Plane(_));
        let picked =
            if verb.inputs.iter().any(selected) { Picked::of(&host.run("selection.get", &json!({"detail": false}))?) } else { Picked::default() };
        Ok(Self { verb, info, picked })
    }

    /// Every input and option: the table's, then the rest of the command's own parameters.
    fn options(&self, all: bool) -> Vec<Slot> {
        let mut out = self.verb.options.clone();
        if all {
            let known = |name: &str| {
                self.verb.inputs.iter().chain(&self.verb.options).any(|s| s.name == name) || self.verb.fixed.iter().any(|(f, _)| f == name)
            };
            out.extend(self.info.params.iter().filter(|p| !known(&p.name)).map(|p| Slot { name: p.name.clone(), kind: Kind::Schema, default: None }));
        }
        out
    }

    fn slot(&self, name: &str) -> Option<Slot> {
        self.verb.inputs.iter().find(|s| s.name == name).cloned().or_else(|| self.options(true).into_iter().find(|s| s.name == name))
    }

    fn param(&self, name: &str) -> Option<&Param> {
        self.info.params.iter().find(|p| p.name == name)
    }

    fn choices(&self, slot: &Slot) -> Vec<String> {
        match &slot.kind {
            Kind::Choice(choices) => choices.clone(),
            Kind::Schema => self.param(&slot.name).map(|p| p.choices.clone()).unwrap_or_default(),
            _ => Vec::new(),
        }
    }

    fn yes_or_no(&self, slot: &Slot) -> bool {
        slot.kind == Kind::Schema && self.param(&slot.name).is_some_and(|p| p.types == ["boolean"])
    }

    /// `Option=value`: the option, by the start of its name, and the value's text.
    fn assignment<'a>(&self, token: &'a str) -> Option<Result<(String, &'a str), String>> {
        let (key, value) = token.split_once('=')?;
        let ident = key.starts_with(|c: char| c.is_ascii_alphabetic()) && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if !ident {
            return None;
        }
        let typed = plain(key);
        let shown: Vec<Slot> = self.verb.inputs.iter().cloned().chain(self.options(false)).collect();
        let every = self.options(true);
        let all = || shown.iter().chain(&every);
        let hit = all()
            .find(|s| plain(&s.name) == typed)
            .or_else(|| shown.iter().find(|s| plain(&s.name).starts_with(&typed)))
            .or_else(|| every.iter().find(|s| plain(&s.name).starts_with(&typed)));
        Some(match hit {
            Some(s) => Ok((s.name.clone(), value)),
            // A command without a schema takes any name.
            None if self.info.params.is_empty() => Ok((key.to_string(), value)),
            None => Err(format!("{} has no option {key}", self.verb.name)),
        })
    }
}

impl State {
    pub fn from_json(value: &Value) -> Self {
        let text = |key: &str| value[key].as_str().unwrap_or_default().to_string();
        let maybe = |v: &Value| v.as_str().map(String::from);
        let args = value["args"].as_array().into_iter().flatten().filter_map(|a| {
            let texts = a["texts"].as_array()?.iter().filter_map(&maybe).collect();
            Some((maybe(&a["name"])?, texts))
        });
        let command = maybe(&value["command"]).filter(|c| verbs().iter().any(|v| v.name == *c));
        Self {
            args: if command.is_some() { args.collect() } else { Vec::new() },
            focus: maybe(&value["focus"]).filter(|_| command.is_some()),
            command,
            all: value["all"] == json!(true),
            line: text("line"),
            consumed: text("consumed"),
            last: maybe(&value["last"]),
            used: value["used"].as_object().cloned().unwrap_or_default(),
            shown: value["shown"].as_array().into_iter().flatten().filter_map(maybe).collect(),
            log: value["log"].as_array().into_iter().flatten().filter_map(|e| Some((maybe(&e["text"])?, maybe(&e["line"])))).collect(),
        }
    }

    pub fn to_json(&self) -> Value {
        json!({
            "command": self.command,
            "args": self.args.iter().map(|(name, texts)| json!({"name": name, "texts": texts})).collect::<Vec<_>>(),
            "focus": self.focus,
            "all": self.all,
            "line": self.line,
            "consumed": self.consumed,
            "last": self.last,
            "used": self.used,
            "shown": self.shown,
            "log": self.log.iter().map(|(text, line)| json!({"text": text, "line": line})).collect::<Vec<_>>(),
        })
    }

    fn say(&mut self, text: impl Into<String>) {
        self.note(text.into(), None);
    }

    fn note(&mut self, text: String, line: Option<String>) {
        self.log.push((text, line));
        let extra = self.log.len().saturating_sub(LOG_LINES);
        self.log.drain(..extra);
    }

    fn active(&self, host: &mut dyn Host) -> Option<Result<Active, String>> {
        let name = self.command.as_ref()?;
        let verb = verbs().iter().find(|v| v.name == *name)?;
        Some(Active::new(host, verb))
    }

    fn clear(&mut self) {
        self.command = None;
        self.args.clear();
        self.focus = None;
        self.all = false;
    }

    fn typed_for(&self, name: &str) -> Option<&Vec<String>> {
        self.args.iter().find(|(n, _)| n == name).map(|(_, texts)| texts)
    }

    fn set(&mut self, slot: &Slot, text: &str, add: bool) {
        let text = text.to_string();
        match self.args.iter_mut().find(|(n, _)| *n == slot.name) {
            Some((_, texts)) if add => texts.push(text),
            Some((_, texts)) => *texts = vec![text],
            None => self.args.push((slot.name.clone(), vec![text])),
        }
    }

    /// Has the input what it needs, typed or selected?
    fn filled(&self, active: &Active, slot: &Slot) -> bool {
        match self.typed_for(&slot.name) {
            Some(texts) => texts.len() >= if let Kind::Points(n) = slot.kind { n } else { 1 },
            None => active.picked.fill(&slot.kind).is_some(),
        }
    }

    fn missing(&self, active: &Active) -> Option<&'static Slot> {
        active.verb.inputs.iter().find(|s| !self.filled(active, s))
    }

    /// What a bare value goes to: the option clicked, else the next input that has nothing, else
    /// the last one when it takes several.
    fn target(&self, active: &Active) -> Option<Slot> {
        if let Some(slot) = self.focus.as_ref().and_then(|name| active.slot(name)) {
            return Some(slot);
        }
        self.missing(active)
            // Typed geometry is taken although something is selected.
            .or_else(|| active.verb.inputs.iter().find(|s| self.typed_for(&s.name).is_none()))
            .or_else(|| active.verb.inputs.last().filter(|s| s.kind.list()))
            .cloned()
    }

    fn take(&mut self, active: &Active, text: &str) -> Result<(), String> {
        let slot = self.target(active).ok_or_else(|| format!("{} takes no more inputs: `{text}`", active.verb.name))?;
        // Read it now, so a wrong value is refused where it is typed.
        check(&slot, &active.info, text)?;
        self.set(&slot, text, slot.kind.list() && self.focus.is_none());
        self.focus = None;
        Ok(())
    }

    /// Takes a line's values: `Option=value`, and bare ones for the inputs in order. `whole`: a
    /// text input takes all of it, as when it was asked for.
    fn absorb(&mut self, active: &Active, text: &str, whole: bool) -> Result<(), String> {
        let all = tokens(text);
        let assigned = all.iter().all(|t| active.assignment(t).is_some_and(|a| a.is_ok()));
        if whole && !assigned && self.target(active).is_some_and(|s| s.kind == Kind::Text) {
            return self.take(active, text.trim());
        }
        for token in &all {
            match active.assignment(token) {
                Some(assigned) => {
                    let (name, value) = assigned?;
                    let slot = active.slot(&name).unwrap_or(Slot { name, kind: Kind::Schema, default: None });
                    check(&slot, &active.info, value)?;
                    self.set(&slot, value, false);
                }
                None => self.take(active, token)?,
            }
        }
        Ok(())
    }

    /// What an empty line gives this input: what it was given last time, else the table's.
    fn offered(&self, verb: &Verb, slot: &Slot) -> Option<String> {
        self.used.get(&verb.name).and_then(|u| u[&slot.name].as_str()).map(String::from).or_else(|| slot.default.clone())
    }

    /// The command's parameters, from what was typed and what is selected.
    fn build(&self, host: &mut dyn Host, active: &Active) -> Result<Value, String> {
        let mut out = Map::new();
        let in_mm = |(name, _): &Entered| {
            let kind = active.slot(name).map(|s| s.kind);
            active.param(name).is_some_and(|p| p.mm) || matches!(kind, Some(Kind::At | Kind::Face | Kind::Faces | Kind::Edges))
        };
        let unit = if self.args.iter().any(in_mm) {
            let design = host.run("document.inspect", &json!({"bodies": false, "timeline": false}))?;
            millimetres(design["units"].as_str().unwrap_or_default())
        } else {
            1.0
        };
        let mut reading = Reading { unit, before: None };
        for (name, text) in &active.verb.fixed {
            let types = active.param(name).map(|p| p.types.clone()).unwrap_or_default();
            out.insert(name.clone(), value(&types, text));
        }
        for slot in &active.verb.inputs {
            if let Some(texts) = self.typed_for(&slot.name) {
                out.insert(slot.name.clone(), typed_value(slot, &active.info, texts, &mut reading)?);
            } else if let Some(found) = active.picked.fill(&slot.kind) {
                out.insert(slot.name.clone(), found);
                // A point on a face can lie on two bodies: say which was meant.
                let on = &active.picked.face_bodies;
                if matches!(slot.kind, Kind::Face | Kind::Faces) && active.param("body").is_some() && on.iter().all(|b| Some(b) == on.first()) {
                    out.insert("body".into(), json!(on.first()));
                }
            }
        }
        for (name, texts) in &self.args {
            if active.verb.inputs.iter().any(|s| s.name == *name) {
                continue;
            }
            let slot = active.slot(name).unwrap_or(Slot { name: name.clone(), kind: Kind::Schema, default: None });
            out.insert(name.clone(), typed_value(&slot, &active.info, texts, &mut reading)?);
        }
        Ok(Value::Object(out))
    }

    /// The command as one line: its name, its inputs, its options.
    fn echo(&self, verb: &Verb) -> String {
        let mut line = verb.name.clone();
        let mut gap = false;
        for slot in &verb.inputs {
            match self.typed_for(&slot.name) {
                Some(texts) if gap => line.push_str(&format!(" {}={}", title(&slot.name), quoted(&texts.join(",")))),
                Some(texts) => texts.iter().for_each(|t| line.push_str(&format!(" {}", quoted(t)))),
                None => gap = true,
            }
        }
        for (name, texts) in self.args.iter().filter(|(n, _)| !verb.inputs.iter().any(|s| s.name == *n)) {
            line.push_str(&format!(" {}={}", title(name), quoted(&texts.join(","))));
        }
        line
    }

    /// Runs the command; a failure leaves it as it is, so a value can be put right.
    fn execute(&mut self, host: &mut dyn Host, active: &Active) -> Result<Value, String> {
        let args = self.build(host, active)?;
        let line = self.echo(active.verb);
        let reply = host.run(&active.verb.id, &args).map_err(|e| format!("{line}: {e}"))?;
        let used: Map<String, Value> = active
            .verb
            .inputs
            .iter()
            .filter(|s| matches!(s.kind, Kind::Schema | Kind::Choice(_) | Kind::Dir))
            .filter_map(|s| Some((s.name.clone(), json!(self.typed_for(&s.name)?.first()?))))
            .collect();
        if !used.is_empty() {
            self.used.insert(active.verb.name.clone(), Value::Object(used));
        }
        let result = brief(&reply);
        self.note(if result.is_empty() { line.clone() } else { format!("{line}  →  {result}") }, Some(line.clone()));
        self.last = Some(line);
        self.clear();
        Ok(reply)
    }

    fn finish(&mut self, host: &mut dyn Host, active: &Active) {
        if let Err(e) = self.execute(host, active) {
            self.say(format!("✗ {e}"));
        }
    }

    /// One entered line. `force` runs with the defaults, as Run now does. False when it named no
    /// single command, so the text stays in the field to go on from.
    fn submit(&mut self, host: &mut dyn Host, text: &str, force: bool) -> bool {
        let text = text.trim();
        let started = self.command.is_none();
        let mut rest = text.to_string();
        if started {
            if text.is_empty() {
                return true;
            }
            if text == "?" || text.eq_ignore_ascii_case("help") {
                HELP.iter().rev().for_each(|line| self.say(*line));
                return true;
            }
            let name = tokens(text).into_iter().next().unwrap_or_default();
            match find(&name) {
                Found::One(verb) => self.command = Some(verb.name.clone()),
                Found::Many(hits) => {
                    self.say(format!("`{name}` could be {} commands: type more of it, or click one", hits.len()));
                    return false;
                }
                Found::None => {
                    self.say(format!("✗ Unknown command: {name}"));
                    return false;
                }
            }
            rest = text[name.len()..].trim().to_string();
        }
        let active = match self.active(host) {
            Some(Ok(active)) => active,
            Some(Err(e)) => {
                self.say(format!("✗ {e}"));
                self.clear();
                return true;
            }
            None => return true,
        };
        let asked = self.missing(&active);
        if !rest.is_empty() {
            if let Err(e) = self.absorb(&active, &rest, !started) {
                self.say(format!("✗ {e}"));
                return true;
            }
        } else if !started && self.focus.take().is_some() && !force {
            return true;
        } else if !started && !force {
            // An empty line takes the value offered.
            if let Some(slot) = asked {
                match self.offered(active.verb, slot) {
                    Some(value) => self.set(slot, &value, false),
                    None => self.say(format!("✗ {}", want(slot))),
                }
            }
        }
        if force {
            while let Some(slot) = self.missing(&active) {
                let Some(value) = self.offered(active.verb, slot) else {
                    self.say(format!("✗ {}", want(slot)));
                    return true;
                };
                self.set(slot, &value, false);
            }
        }
        if self.missing(&active).is_some() || self.focus.is_some() {
            return true;
        }
        // On one line the command is complete. Asked for one by one, its last input completes it,
        // unless that takes several: then an empty line does. An option alone never does.
        let several = asked.is_some_and(|s| matches!(s.kind, Kind::Points(_)));
        if force || started || rest.is_empty() || (asked.is_some() && !several) {
            self.finish(host, &active);
        }
        true
    }

    /// The input field changed to `raw`. A `;` or two spaces enter what is before them, as the
    /// Enter button does, so a whole exchange can be typed without leaving the field.
    pub fn typed(&mut self, host: &mut dyn Host, raw: &str) -> View {
        if !raw.starts_with(&self.consumed) {
            self.consumed.clear();
        }
        let mut rest = raw[self.consumed.len()..].to_string();
        while let Some((end, next)) = enter_at(&rest) {
            self.submit(host, &rest[..end], false);
            self.consumed.push_str(&rest[..next]);
            rest = rest[next..].to_string();
        }
        // The app keeps showing what was typed for as long as the field has the focus, so the next
        // line can follow at once; when it is left, it shows this: nothing that already ran.
        let field = if rest.trim().is_empty() && !self.consumed.is_empty() { String::new() } else { raw.to_string() };
        self.line = rest;
        self.view(host, field)
    }

    pub fn enter(&mut self, host: &mut dyn Host, force: bool) -> View {
        let mut line = std::mem::take(&mut self.line);
        self.consumed.clear();
        // Enter alone does the last command again.
        if self.command.is_none() && line.trim().is_empty() {
            line = self.last.clone().unwrap_or_default();
        }
        if !self.submit(host, &line, force) {
            self.line = line;
        }
        let field = self.line.clone();
        self.view(host, field)
    }

    pub fn cancel(&mut self, host: &mut dyn Host) -> View {
        if let Some(name) = self.command.clone() {
            self.say(format!("{name} cancelled"));
        }
        self.clear();
        self.line.clear();
        self.consumed.clear();
        self.view(host, String::new())
    }

    /// A click on a row of the list, by its place.
    pub fn pick(&mut self, host: &mut dyn Host, place: &str) -> View {
        let row = place.parse::<usize>().ok().and_then(|i| self.shown.get(i).cloned()).unwrap_or_default();
        self.pick_row(host, &row)
    }

    fn pick_row(&mut self, host: &mut dyn Host, row: &str) -> View {
        self.consumed.clear();
        if let Some(name) = row.strip_prefix("verb:") {
            self.clear();
            self.line.clear();
            self.submit(host, name, false);
        } else if let Some(line) = row.strip_prefix("log:").and_then(|i| self.log.get(i.parse::<usize>().ok()?)?.1.clone()) {
            self.clear();
            self.line = line;
        } else if row == "all" || row.starts_with("option:") {
            self.pick_option(host, row);
        }
        let field = self.line.clone();
        self.view(host, field)
    }

    /// Yes or no flips, a choice moves to the next, anything else is asked for.
    fn pick_option(&mut self, host: &mut dyn Host, row: &str) {
        // What is typed so far belongs to the command the option is of.
        let line = std::mem::take(&mut self.line);
        let mut rest = line.trim().to_string();
        if self.command.is_none() {
            let name = tokens(&line).into_iter().next().unwrap_or_default();
            let Found::One(verb) = find(&name) else { return };
            self.command = Some(verb.name.clone());
            rest = rest[name.len()..].trim().to_string();
        }
        let Some(Ok(active)) = self.active(host) else { return };
        if !rest.is_empty()
            && let Err(e) = self.absorb(&active, &rest, false)
        {
            self.say(format!("✗ {e}"));
        }
        let Some(name) = row.strip_prefix("option:") else {
            self.all = !self.all;
            return;
        };
        let Some(slot) = active.slot(name) else { return };
        let param = active.param(name);
        let now = self.typed_for(name).and_then(|t| t.first().cloned());
        let choices = active.choices(&slot);
        if active.yes_or_no(&slot) {
            let default = param.is_some_and(|p| p.unset() == "true");
            let on = now.map_or(default, |t| value(&["boolean".to_string()], &t) == json!(true));
            self.set(&slot, if on { "No" } else { "Yes" }, false);
        } else if let Kind::Choice(_) = slot.kind {
            let now = now.or_else(|| param.map(Param::unset)).unwrap_or_default();
            let at = choices.iter().position(|c| *c == choice(&choices, &now)).map_or(0, |i| (i + 1) % choices.len());
            self.set(&slot, &choices[at], false);
        } else {
            self.focus = Some(name.to_string());
        }
    }

    pub fn view(&mut self, host: &mut dyn Host, field: String) -> View {
        let mut rows = Vec::new();
        // What is typed so far already shows as entered; the word being typed does not.
        let mut preview = self.clone();
        let settled = if self.line.ends_with(' ') { self.line.as_str() } else { self.line.rfind(' ').map_or("", |i| &self.line[..i]) };
        let mut problem = None;
        let prompt = if self.command.is_some() {
            match preview.active(host) {
                Some(Ok(active)) => {
                    if active.verb.inputs.iter().all(|s| s.kind != Kind::Text) {
                        problem = preview.absorb(&active, settled, false).err();
                    }
                    preview.prompt(&active, &mut rows)
                }
                Some(Err(e)) => e,
                None => String::new(),
            }
        } else {
            let name = tokens(&self.line).into_iter().next().unwrap_or_default();
            match find(&name) {
                Found::One(verb) => match Active::new(host, verb) {
                    Ok(active) => {
                        preview.command = Some(verb.name.clone());
                        let rest = settled.trim_start().get(name.len()..).unwrap_or_default();
                        problem = preview.absorb(&active, rest, false).err();
                        preview.prompt(&active, &mut rows)
                    }
                    Err(e) => e,
                },
                Found::Many(hits) => {
                    rows.extend(hits.iter().map(|v| (format!("verb:{}", v.name), usage(v))));
                    "Command:".into()
                }
                Found::None if name.is_empty() => match &self.last {
                    Some(last) => format!("Command  (Enter repeats: {last}):"),
                    None => "Command  (? for help):".into(),
                },
                Found::None => format!("Unknown command: {name}"),
            }
        };
        for (index, (text, _)) in self.log.iter().enumerate().rev() {
            rows.push((format!("log:{index}"), clip(text, ROW_CHARS)));
        }
        rows.truncate(MAX_ROWS);
        self.shown = rows.iter().map(|(id, _)| id.clone()).collect();
        let prompt = problem.map_or(prompt, |p| format!("✗ {p}"));
        View { prompt, field, rows }
    }

    /// `Box 40 › Width <20>  ( Operation=new  Corner  Center )`, and a row for each option.
    fn prompt(&self, active: &Active, rows: &mut Vec<(String, String)>) -> String {
        let mut options = Vec::new();
        for slot in active.options(self.all) {
            let param = active.param(&slot.name);
            let given = self.typed_for(&slot.name).map(|t| t.join(","));
            let is_given = given.is_some();
            let shown = given.or_else(|| Some(param?.unset()).filter(|d| !d.is_empty() && d != "null" && !d.contains(' ') && d.len() < 16));
            let shown = match shown.as_deref() {
                Some("true") => Some("Yes".to_string()),
                Some("false") => Some("No".to_string()),
                None if active.yes_or_no(&slot) => Some("No".to_string()),
                _ => shown,
            };
            let text = shown.map_or_else(|| title(&slot.name), |v| format!("{}={v}", title(&slot.name)));
            let hint = if let Kind::Choice(c) = &slot.kind { c.join(" ") } else { param.map(|p| p.about.clone()).unwrap_or_default() };
            let mark = if is_given { "✓ " } else { "" };
            rows.push((format!("option:{}", slot.name), clip(&format!("{mark}{text}   {hint}"), ROW_CHARS)));
            if is_given || active.verb.options.iter().any(|s| s.name == slot.name) {
                options.push(text);
            }
        }
        let every = active.options(true).len();
        if every > active.verb.options.len() {
            rows.push(("all".into(), if self.all { "Fewer options".into() } else { format!("All {every} options…") }));
        }
        let options = if options.is_empty() { String::new() } else { format!("  ( {} )", options.join("  ")) };
        let focused = self.focus.as_ref().and_then(|name| active.slot(name));
        let ask = match focused.as_ref().or_else(|| self.missing(active)) {
            Some(slot) => {
                let choices = active.choices(slot);
                let choices = if focused.is_some() && !choices.is_empty() {
                    format!(" [{}]", choices.iter().take(6).cloned().collect::<Vec<_>>().join(" "))
                } else {
                    String::new()
                };
                let offer = if focused.is_some() { None } else { self.offered(active.verb, slot) };
                format!("{}{choices}{}", want(slot), offer.map(|v| format!(" <{v}>")).unwrap_or_default())
            }
            None => match active.verb.inputs.last() {
                Some(Slot { kind: Kind::Points(_), .. }) => "Next point, or Enter when done".into(),
                Some(slot) if self.typed_for(&slot.name).is_none() && slot.kind.selects().is_some() => {
                    let count = active.picked.fill(&slot.kind).and_then(|v| v.as_array().map(Vec::len)).unwrap_or(1);
                    format!("{count} selected, Enter to run")
                }
                _ => "Enter to run".into(),
            },
        };
        format!("{} › {ask}{options}:", self.echo(active.verb))
    }
}

/// What to give an input: `Width`, `Center (x,y)`, `Select edges in the view, then Enter`.
fn want(slot: &Slot) -> String {
    let name = title(&slot.name);
    match &slot.kind {
        Kind::Point => format!("{name} (x,y)"),
        Kind::Points(_) => "Point (x,y, or @dx,dy from the last)".into(),
        Kind::Dir => format!("{name} (X, Y, Z)"),
        Kind::At => format!("{name} (x,y,z)"),
        Kind::Plane(_) => format!("Plane {name} (a name, or select a face)"),
        Kind::Sketches => "Sketches, in order".into(),
        kind => match kind.selects() {
            Some(what) => format!("Select {what} in the view, then Enter"),
            None => name,
        },
    }
}

/// `Box   Length Width Height`
fn usage(verb: &Verb) -> String {
    let inputs: Vec<String> = verb.inputs.iter().map(|s| s.kind.selects().map_or_else(|| title(&s.name), |what| format!("({what})"))).collect();
    format!("{}   {}", verb.name, inputs.join(" "))
}

/// One line, run at once. For programs, and for the entry's own form.
pub fn exec(host: &mut dyn Host, line: &str) -> Result<Value, String> {
    let line = line.trim();
    let name = tokens(line).into_iter().next().ok_or("an empty line")?;
    if name == "?" || name.eq_ignore_ascii_case("help") {
        return Ok(json!({"help": HELP, "commands": verbs().iter().map(usage).collect::<Vec<_>>()}));
    }
    let verb = match find(&name) {
        Found::One(verb) => verb,
        Found::Many(hits) => return Err(format!("`{name}` could be {}", hits.iter().map(|v| v.name.as_str()).collect::<Vec<_>>().join(", "))),
        Found::None => return Err(format!("Unknown command: {name}")),
    };
    let active = Active::new(host, verb)?;
    let mut state = State { command: Some(verb.name.clone()), ..State::default() };
    state.absorb(&active, &line[name.len()..], false)?;
    while let Some(slot) = state.missing(&active) {
        let value = slot.default.clone().ok_or_else(|| format!("{} needs: {}", verb.name, want(slot)))?;
        state.set(slot, &value, false);
    }
    let args = state.build(host, &active)?;
    let line = state.echo(verb);
    let reply = state.execute(host, &active)?;
    Ok(json!({"line": line, "command": verb.id, "args": args, "reply": reply}))
}

const HELP: &[&str] = &[
    "Name, inputs, options, Enter:  Box 40 20 5 Operation=join   Line 0,0 40,0 @0,20   Fillet 2 (on the selected edges)",
    "Leave inputs out and they are asked for in turn; an empty Enter takes the value in < >. Any start of a name will do: op=j",
    "Two spaces or ; are Enter while you type (or Tab, Enter; Shift+Tab goes back). The Enter button alone repeats the last command. Click an option to change it.",
];

#[cfg(test)]
mod tests;
