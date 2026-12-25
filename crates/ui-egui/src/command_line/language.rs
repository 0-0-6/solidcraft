//! What a line of the command line means: `Name input input Option=value`. The names, inputs and
//! options are the table in `verbs.txt`; every other command goes by its label or its id. It knows
//! nothing of the window: `Host` is the app, and a run is handed back as a [`Job`].

use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::{Map, Value, json};

/// Lines of the log that are kept.
const LOG_LINES: usize = 200;
/// The longest line that is read.
pub const MAX_LINE: usize = 4096;
/// Suggestions listed at most.
const MAX_ROWS: usize = 40;

/// The app, as far as the language needs it.
pub trait Host {
    /// What a command takes.
    fn info(&mut self, command: &str) -> Result<Arc<Info>, String>;
    /// The selected items, as `selection.get` lists them.
    fn selected(&mut self) -> Vec<Value>;
    /// The design's length unit.
    fn unit(&self) -> String;
    /// The app has a tool that takes this command's points or picks in the view.
    fn draws(&self, command: &str) -> bool;
}

/// What there is to tell. The window puts it in words.
#[derive(Clone, Debug, PartialEq)]
pub enum Say {
    Unknown(String),
    Several(String),
    TooMany {
        command: String,
        text: String,
    },
    NoOption {
        command: String,
        option: String,
    },
    NotAPoint(String),
    NotADirection(String),
    PlainNumbers(String),
    NoPointBefore(String),
    Needs(Ask),
    TooLong,
    /// The app's own words.
    App(String),
}

/// What the prompt asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    Command,
    /// An input, how it is written, and what an empty line gives it.
    Input {
        name: String,
        form: &'static str,
        offer: Option<String>,
    },
    /// An input that comes from the selection.
    Select(String),
    NextPoint,
    Selected(usize),
    Ready,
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

    /// Comes from what is selected in the view when it is not typed.
    fn selects(&self) -> bool {
        matches!(self, Kind::Edges | Kind::Faces | Kind::Face | Kind::Bodies | Kind::Body | Kind::Tools | Kind::Ents | Kind::Ent(_) | Kind::Selection)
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
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Verb {
    pub name: String,
    pub others: Vec<String>,
    pub id: String,
    pub inputs: Vec<Slot>,
    pub options: Vec<Slot>,
    /// Always sent.
    pub fixed: Vec<(String, String)>,
    /// Not in the table: its inputs are what its schema requires.
    pub plain: bool,
}

/// Every command there is to type: the table's, then the app's others.
pub struct Catalogue {
    verbs: Vec<Arc<Verb>>,
}

impl Catalogue {
    /// `others` are the app's commands: id and label.
    pub fn new<'a>(others: impl IntoIterator<Item = (&'a str, &'a str)>) -> Self {
        let mut verbs: Vec<Arc<Verb>> = include_str!("verbs.txt").lines().filter_map(verb).map(Arc::new).collect();
        let mut names: std::collections::BTreeSet<String> = verbs.iter().flat_map(|v| v.others.iter().chain([&v.name]).map(|n| plain(n))).collect();
        let known: std::collections::BTreeSet<String> = verbs.iter().map(|v| v.id.clone()).collect();
        for (id, label) in others {
            if known.contains(id) {
                continue;
            }
            // The label run together (`Offset Surface`: `OffsetSurface`), or the id when that
            // name is taken.
            let short: String = label
                .split(|c: char| !c.is_alphanumeric())
                .filter(|w| !w.is_empty())
                .map(|w| {
                    let mut chars = w.chars();
                    chars.next().map(|c| c.to_uppercase().collect::<String>() + chars.as_str()).unwrap_or_default()
                })
                .collect();
            let name = if short.is_empty() || !names.insert(plain(&short)) { id.to_string() } else { short };
            verbs.push(Arc::new(Verb { name, id: id.to_string(), plain: true, ..Verb::default() }));
        }
        Self { verbs }
    }

    /// The table's row for a command.
    pub fn row(&self, id: &str) -> Option<&Arc<Verb>> {
        self.verbs.iter().find(|v| v.id == id && !v.plain)
    }

    /// The commands a name can mean, best first, and whether the first is the one it means: its
    /// own name, another name of it or its id, or else the only one that starts with the text.
    pub fn find(&self, text: &str) -> (Vec<Arc<Verb>>, bool) {
        let text = plain(text);
        if text.is_empty() {
            return (Vec::new(), false);
        }
        let rank = |v: &Verb| {
            let names = || v.others.iter().chain([&v.name]).map(|n| plain(n));
            if names().any(|n| n == text) || plain(&v.id) == text {
                Some(0)
            } else if names().any(|n| n.starts_with(&text)) {
                Some(1 + usize::from(v.plain))
            } else if text.len() > 1 && (names().any(|n| n.contains(&text)) || plain(&v.id).contains(&text)) {
                Some(3 + usize::from(v.plain))
            } else {
                None
            }
        };
        let mut hits: Vec<(usize, &Arc<Verb>)> = self.verbs.iter().filter_map(|v| Some((rank(v)?, v))).collect();
        // Of names that start alike, the shortest is the plainest: `Rectangle`, then the others.
        hits.sort_by_key(|(rank, v)| (*rank, v.name.len()));
        let first = hits.first().map_or(9, |(rank, _)| *rank);
        // The table's commands come before the others that start alike.
        let sure = first == 0 || (first < 3 && hits.iter().filter(|(rank, _)| *rank == first).count() == 1) || hits.len() == 1;
        (hits.into_iter().take(MAX_ROWS).map(|(_, v)| v.clone()).collect(), sure)
    }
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
    Some(Verb { name, others: names.collect(), id, inputs, options, fixed, plain: false })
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
pub fn title(name: &str) -> String {
    name.split('_')
        .map(|word| {
            let mut chars = word.chars();
            chars.next().map(|c| c.to_uppercase().collect::<String>() + chars.as_str()).unwrap_or_default()
        })
        .collect()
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
    /// `x,y`, `x,y,z`, or a distance and an angle in degrees, `10<45`; after `@` from the point
    /// before; a point's name as text. Coordinates go
    /// as text, which SolidCraft reads in the design's unit; `mm` ones must be numbers in mm.
    fn point(&mut self, text: &str, mm: bool) -> Result<Value, Say> {
        let (relative, body) = text.strip_prefix('@').map_or((false, text), |rest| (true, rest));
        if body.starts_with(['[', '{']) {
            return serde_json::from_str(body).map_err(|_| Say::NotAPoint(text.into()));
        }
        let parts: Vec<String> = match body.split_once('<') {
            Some((distance, angle)) => {
                let number = |t: &str| t.trim().parse::<f64>().ok().filter(|v| v.is_finite());
                let (Some(distance), Some(angle)) = (number(distance), number(angle)) else { return Err(Say::NotAPoint(text.into())) };
                let at = cad_geom::label_place::polar(angle.to_radians(), distance);
                vec![at.x.to_string(), at.y.to_string()]
            }
            None => split(body, |c| c == ',').iter().map(|p| unquoted(p).to_string()).collect(),
        };
        if parts.len() < 2 && !relative && body.parse::<f64>().is_err() {
            return Ok(json!(unquoted(body)));
        }
        if !(2..=3).contains(&parts.len()) || parts.iter().any(String::is_empty) {
            return Err(Say::NotAPoint(text.into()));
        }
        let mut at: Option<Vec<f64>> = parts.iter().map(|p| p.parse().ok().filter(|v: &f64| v.is_finite())).collect();
        if relative {
            let (Some(at), Some(from)) = (&mut at, &self.before) else {
                return Err(Say::NoPointBefore(text.into()));
            };
            at.iter_mut().zip(from).for_each(|(d, f)| *d += f);
        }
        self.before = at.clone();
        match at {
            Some(at) if mm => Ok(json!(at.iter().map(|v| v * self.unit).collect::<Vec<_>>())),
            Some(at) => Ok(Value::Array(at.iter().map(|v| json!(v.to_string())).collect())),
            None if mm => Err(Say::PlainNumbers(text.into())),
            None => Ok(json!(parts)),
        }
    }
}

fn direction(text: &str) -> Result<Value, Say> {
    let (sign, axis) = text.strip_prefix('-').map_or((1, text), |rest| (-1, rest));
    if let Some(at) = ["x", "y", "z"].iter().position(|a| axis.eq_ignore_ascii_case(a)) {
        return Ok(json!((0..3).map(|i| if i == at { sign } else { 0 }).collect::<Vec<i32>>()));
    }
    let parts: Option<Vec<f64>> = text.split(',').map(|p| p.trim().parse().ok()).collect();
    parts.filter(|p| p.len() == 3).map(|p| json!(p)).ok_or_else(|| Say::NotADirection(text.into()))
}

fn names(texts: &[String]) -> Vec<Value> {
    texts.iter().flat_map(|t| split(t, |c| c == ',')).map(|n| unquoted(&n).to_string()).filter(|n| !n.is_empty()).map(|n| json!(n)).collect()
}

fn typed_value(slot: &Slot, info: &Info, texts: &[String], reading: &mut Reading) -> Result<Value, Say> {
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
            _ => return Err(Say::NotAPoint(first.into())),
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
fn check(slot: &Slot, info: &Info, text: &str) -> Result<(), Say> {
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
    fn of(items: &[Value]) -> Self {
        let mut picked = Picked::default();
        let mut on = Vec::new();
        for item in items {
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
type Entered = (String, Vec<String>);

/// A command being filled in, with what the app says about it and what is selected.
#[derive(Clone, Debug)]
struct Active {
    verb: Arc<Verb>,
    info: Arc<Info>,
    picked: Picked,
}

impl Active {
    fn new(host: &mut dyn Host, verb: &Arc<Verb>) -> Result<Self, Say> {
        let info = host.info(&verb.id).map_err(Say::App)?;
        let mut verb = verb.clone();
        if verb.plain {
            let required = info.params.iter().filter(|p| p.required);
            let inputs = required.map(|p| Slot { name: p.name.clone(), kind: Kind::Schema, default: None }).collect();
            verb = Arc::new(Verb { inputs, ..Verb::clone(&verb) });
        }
        let mut active = Self { verb, info, picked: Picked::default() };
        active.look(host);
        Ok(active)
    }

    /// Reads the selection as it is now.
    fn look(&mut self, host: &mut dyn Host) {
        if self.verb.inputs.iter().any(|i| i.kind.selects() || matches!(i.kind, Kind::Plane(_))) {
            self.picked = Picked::of(&host.selected());
        }
    }

    /// The options of the table, then the rest of the command's own parameters.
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

    fn slot(&self, name: &str) -> Slot {
        let options = self.options(true);
        let found = self.verb.inputs.iter().chain(&options).find(|s| s.name == name).cloned();
        found.unwrap_or_else(|| Slot { name: name.to_string(), kind: Kind::Schema, default: None })
    }

    fn param(&self, name: &str) -> Option<&Param> {
        self.info.params.iter().find(|p| p.name == name)
    }

    fn choices(&self, slot: &Slot) -> Vec<String> {
        match &slot.kind {
            Kind::Choice(choices) => choices.clone(),
            Kind::Schema if self.yes_or_no(slot) => vec!["Yes".into(), "No".into()],
            Kind::Schema => self.param(&slot.name).map(|p| p.choices.clone()).unwrap_or_default(),
            _ => Vec::new(),
        }
    }

    fn yes_or_no(&self, slot: &Slot) -> bool {
        slot.kind == Kind::Schema && self.param(&slot.name).is_some_and(|p| p.types == ["boolean"])
    }

    /// The option a typed name means, by the start of its name: the table's before the rest.
    fn option(&self, key: &str) -> Option<Slot> {
        let typed = plain(key);
        let shown: Vec<Slot> = self.verb.inputs.iter().cloned().chain(self.options(false)).collect();
        let every = self.options(true);
        let starts = |s: &&Slot| plain(&s.name).starts_with(&typed);
        let exact = shown.iter().chain(&every).find(|s| plain(&s.name) == typed);
        exact.or_else(|| shown.iter().find(starts)).or_else(|| every.iter().find(starts)).cloned()
    }

    /// `Option=value`: the option and the value's text.
    fn assignment<'a>(&self, token: &'a str) -> Option<Result<(Slot, &'a str), Say>> {
        let (key, value) = token.split_once('=')?;
        let ident = key.starts_with(|c: char| c.is_ascii_alphabetic()) && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if !ident {
            return None;
        }
        Some(match self.option(key) {
            Some(slot) => Ok((slot, value)),
            // A command without a schema takes any name.
            None if self.info.params.is_empty() => Ok((Slot { name: key.to_string(), kind: Kind::Schema, default: None }, value)),
            None => Err(Say::NoOption { command: self.verb.name.clone(), option: key.to_string() }),
        })
    }

    /// The value an option has when it is left out, when it is short enough to show.
    fn unset(&self, slot: &Slot) -> Option<String> {
        let text = self.param(&slot.name).map(Param::unset).unwrap_or_default();
        match text.as_str() {
            "true" => Some("Yes".into()),
            "false" => Some("No".into()),
            "" | "null" if self.yes_or_no(slot) => Some("No".into()),
            "" | "null" => None,
            text => (!text.contains(' ') && text.len() < 16).then(|| text.to_string()),
        }
    }
}

/// A command to run, and the line that says so.
#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub id: String,
    pub args: Value,
    pub line: String,
    used: Map<String, Value>,
    name: String,
}

/// What an entered line led to.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// It was taken: the field is empty again.
    Taken,
    /// It is not understood: the text stays, to go on from.
    Kept,
    Run(Job),
    /// The command has inputs of its own to ask for: its dialog or tool opens.
    Open(String),
}

/// One line of the transcript.
#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    /// A command that ran, and what came of it.
    Ran {
        line: String,
        result: String,
    },
    Problem(Say),
}

/// An option as the prompt shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub name: String,
    pub value: Option<String>,
    pub given: bool,
}

/// What the window shows for the line as it is typed.
#[derive(Clone, Debug, PartialEq)]
pub struct Prompt {
    /// What was entered before this line, as a line; empty while no command is being filled in.
    pub entered: String,
    pub ask: Ask,
    pub options: Vec<Shown>,
    pub problem: Option<Say>,
    pub rows: Vec<Row>,
    /// The first row is what Enter takes, without an arrow key.
    pub armed: bool,
}

/// A suggestion: taking it puts `text` in place of the word that is typed.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub text: String,
    pub kind: String,
    pub detail: String,
    pub is_command: bool,
}

#[derive(Default)]
pub struct State {
    active: Option<Active>,
    /// In the order they were entered.
    args: Vec<Entered>,
    /// The last command that ran, as a line.
    pub last: Option<String>,
    /// The inputs each command was last given: what an empty line takes.
    used: BTreeMap<String, Map<String, Value>>,
    /// Oldest first.
    pub log: Vec<Entry>,
    /// The last line entered went wrong, and that was not taken back since.
    pub wrong: bool,
}

impl State {
    pub fn say(&mut self, say: Say) {
        self.wrong = true;
        self.note(Entry::Problem(say));
    }

    fn note(&mut self, entry: Entry) {
        self.log.push(entry);
        let extra = self.log.len().saturating_sub(LOG_LINES);
        self.log.drain(..extra);
    }

    /// A command is being filled in.
    pub fn busy(&self) -> bool {
        self.active.is_some()
    }

    /// What a drawing tool made from points typed here, as the line that makes it again.
    pub fn drew(&mut self, line: String) {
        self.note(Entry::Ran { line: line.clone(), result: String::new() });
        self.last = Some(line);
    }

    /// Drops the command that is being filled in.
    pub fn cancel(&mut self) {
        self.active = None;
        self.args.clear();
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

    fn missing(&self, active: &Active) -> Option<Slot> {
        active.verb.inputs.iter().find(|s| !self.filled(active, s)).cloned()
    }

    /// What a bare value goes to: the next input that has nothing, else the last one when it
    /// takes several.
    fn target(&self, active: &Active) -> Option<Slot> {
        self.missing(active)
            // Typed geometry is taken although something is selected.
            .or_else(|| active.verb.inputs.iter().find(|s| self.typed_for(&s.name).is_none()).cloned())
            .or_else(|| active.verb.inputs.last().filter(|s| s.kind.list()).cloned())
    }

    fn take(&mut self, active: &Active, text: &str) -> Result<(), Say> {
        let slot = self.target(active).ok_or_else(|| Say::TooMany { command: active.verb.name.clone(), text: text.to_string() })?;
        check(&slot, &active.info, text)?;
        self.set(&slot, text, slot.kind.list());
        Ok(())
    }

    /// Takes a line's values: `Option=value`, and bare ones for the inputs in order. `whole`: a
    /// text input takes all of it, as when it was asked for.
    fn absorb(&mut self, active: &Active, text: &str, whole: bool) -> Result<(), Say> {
        let all = tokens(text);
        let assigned = all.iter().all(|t| active.assignment(t).is_some_and(|a| a.is_ok()));
        if whole && !assigned && self.target(active).is_some_and(|s| s.kind == Kind::Text) {
            return self.take(active, text.trim());
        }
        for token in &all {
            match active.assignment(token) {
                Some(assigned) => {
                    let (slot, value) = assigned?;
                    check(&slot, &active.info, value)?;
                    self.set(&slot, value, false);
                }
                None => self.take(active, token)?,
            }
        }
        Ok(())
    }

    /// What an empty line gives this input: what it was given last time, else the table's.
    fn offered(&self, active: &Active, slot: &Slot) -> Option<String> {
        self.used.get(&active.verb.id).and_then(|u| u.get(&slot.name)?.as_str()).map(String::from).or_else(|| slot.default.clone())
    }

    /// The command's parameters, from what was typed and what is selected.
    fn build(&self, host: &dyn Host, active: &Active) -> Result<Value, Say> {
        let mut out = Map::new();
        for (name, text) in &active.verb.fixed {
            let types = active.param(name).map(|p| p.types.clone()).unwrap_or_default();
            out.insert(name.clone(), value(&types, text));
        }
        let mut reading = Reading { unit: millimetres(&host.unit()), before: None };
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
            if !active.verb.inputs.iter().any(|s| s.name == *name) {
                out.insert(name.clone(), typed_value(&active.slot(name), &active.info, texts, &mut reading)?);
            }
        }
        Ok(Value::Object(out))
    }

    /// The command as one line: its name, its inputs, its options.
    fn echo(&self, active: &Active) -> String {
        let verb = &active.verb;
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

    fn job(&self, host: &dyn Host, active: &Active) -> Result<Job, Say> {
        let used = active.verb.inputs.iter().filter(|s| matches!(s.kind, Kind::Schema | Kind::Choice(_) | Kind::Dir));
        Ok(Job {
            id: active.verb.id.clone(),
            args: self.build(host, active)?,
            line: self.echo(active),
            used: used.filter_map(|s| Some((s.name.clone(), json!(self.typed_for(&s.name)?.first()?)))).collect(),
            name: active.verb.name.clone(),
        })
    }

    /// What came of a run. After a failure, the line to put right.
    pub fn finished(&mut self, job: Job, reply: Result<&Value, String>) -> Option<String> {
        self.cancel();
        match reply {
            Ok(reply) => {
                if !job.used.is_empty() {
                    self.used.insert(job.id, job.used);
                }
                self.note(Entry::Ran { line: job.line.clone(), result: brief(reply) });
                self.last = Some(job.line);
                None
            }
            Err(reason) => {
                self.say(Say::App(format!("{}: {reason}", job.name)));
                Some(job.line)
            }
        }
    }

    /// One entered line. An empty one takes the value offered, or runs the last command again.
    pub fn submit(&mut self, host: &mut dyn Host, catalogue: &Catalogue, text: &str) -> Outcome {
        if text.len() > MAX_LINE {
            self.say(Say::TooLong);
            return Outcome::Kept;
        }
        let mut text = text.trim().to_string();
        let started = self.active.is_none();
        if started {
            if text.is_empty() {
                let Some(last) = self.last.clone() else { return Outcome::Taken };
                text = last;
            }
            let name = tokens(&text).into_iter().next().unwrap_or_default();
            let (hits, sure) = catalogue.find(&name);
            let verb = match hits.first() {
                Some(verb) if sure => verb.clone(),
                hit => {
                    self.say(if hit.is_some() { Say::Several(name) } else { Say::Unknown(name) });
                    return Outcome::Kept;
                }
            };
            text = text.get(name.len()..).unwrap_or_default().trim().to_string();
            match Active::new(host, &verb) {
                Ok(active) if verb.plain && text.is_empty() && !active.info.params.is_empty() => return Outcome::Open(verb.id.clone()),
                Ok(active) => self.active = Some(active),
                Err(say) => {
                    self.say(say);
                    return Outcome::Kept;
                }
            }
        }
        let Some(mut active) = self.active.clone() else { return Outcome::Kept };
        active.look(host);
        let asked = self.missing(&active);
        // Its name alone: what is missing is picked in the view, with the app's own tool.
        if started && text.is_empty() && asked.is_some() && host.draws(&active.verb.id) {
            self.cancel();
            return Outcome::Open(active.verb.id.clone());
        }
        if !text.is_empty() {
            let before = self.args.clone();
            if let Err(say) = self.absorb(&active, &text, !started) {
                self.say(say);
                // The whole line is put right in the field, so nothing of it stays behind.
                self.args = before;
                if started {
                    self.cancel();
                }
                return Outcome::Kept;
            }
        } else if let Some(slot) = asked.as_ref().filter(|_| !started) {
            match self.offered(&active, slot) {
                Some(value) => self.set(slot, &value, false),
                None => {
                    self.say(Say::Needs(self.want(&active, slot)));
                    return Outcome::Taken;
                }
            }
        }
        // On one line the command is complete. Asked for one by one, its last input completes it,
        // unless that takes several: then an empty line does. An option alone never does.
        let several = asked.as_ref().is_some_and(|s| matches!(s.kind, Kind::Points(_)));
        let complete = started || text.is_empty() || (asked.is_some() && !several);
        if self.missing(&active).is_some() || !complete {
            return Outcome::Taken;
        }
        match self.job(host, &active) {
            Ok(job) => Outcome::Run(job),
            Err(say) => {
                self.say(say);
                Outcome::Taken
            }
        }
    }

    fn want(&self, active: &Active, slot: &Slot) -> Ask {
        let name = title(&slot.name);
        let form = match &slot.kind {
            kind if kind.selects() => return Ask::Select(name),
            Kind::Point | Kind::Points(_) => "x,y",
            Kind::Dir => "X Y Z",
            Kind::At => "x,y,z",
            _ => "",
        };
        Ask::Input { name, form, offer: self.offered(active, slot) }
    }

    /// The prompt, the options and the suggestions for the line as it is typed. Nothing is
    /// entered by it.
    pub fn prompt(&self, host: &mut dyn Host, catalogue: &Catalogue, line: &str) -> Prompt {
        let mut none = Prompt { entered: String::new(), ask: Ask::Command, options: Vec::new(), problem: None, rows: Vec::new(), armed: false };
        if line.len() > MAX_LINE {
            none.problem = Some(Say::TooLong);
            return none;
        }
        let mut now = State { active: self.active.clone(), args: self.args.clone(), used: self.used.clone(), ..State::default() };
        let mut rest = line;
        if now.active.is_none() {
            let start = line.trim_start();
            let name = tokens(start).into_iter().next().unwrap_or_default();
            let (hits, sure) = catalogue.find(&name);
            rest = start.get(name.len()..).unwrap_or_default();
            if name.is_empty() {
                return none;
            }
            // The name is still being typed.
            if rest.is_empty() {
                none.armed = !hits.is_empty();
                none.problem = hits.is_empty().then_some(Say::Unknown(name));
                none.rows = hits.iter().map(|v| command_row(v)).collect();
                return none;
            }
            let Some(verb) = hits.first().filter(|_| sure) else {
                none.problem = Some(if hits.is_empty() { Say::Unknown(name) } else { Say::Several(name) });
                return none;
            };
            match Active::new(host, verb) {
                Ok(active) => now.active = Some(active),
                Err(say) => return Prompt { problem: Some(say), ..none },
            }
        }
        let Some(mut active) = now.active.clone() else { return none };
        active.look(host);
        // What is typed so far already shows as entered; the word being typed does not.
        let word_at = last_word(rest);
        let (settled, word) = rest.split_at(word_at);
        let whole_text = self.active.is_some() && self.target(&active).is_some_and(|s| s.kind == Kind::Text);
        let problem = if whole_text { None } else { now.absorb(&active, settled, false).err() };
        let options = active.options(false);
        let given = |name: &str| now.typed_for(name).map(|t| t.join(","));
        let extra = now.args.iter().filter(|(n, _)| !active.verb.inputs.iter().chain(&options).any(|s| s.name == *n)).map(|(n, _)| active.slot(n));
        let shown = options.iter().cloned().chain(extra).map(|slot| {
            let typed = given(&slot.name);
            Shown { name: title(&slot.name), given: typed.is_some(), value: typed.or_else(|| active.unset(&slot)) }
        });
        let ask = match now.missing(&active) {
            Some(slot) => now.want(&active, &slot),
            None => match active.verb.inputs.last() {
                Some(Slot { kind: Kind::Points(_), .. }) => Ask::NextPoint,
                Some(slot) if now.typed_for(&slot.name).is_none() && slot.kind.selects() => {
                    Ask::Selected(active.picked.fill(&slot.kind).and_then(|v| v.as_array().map(Vec::len)).unwrap_or(1))
                }
                _ => Ask::Ready,
            },
        };
        let rows = if whole_text { Vec::new() } else { now.rows(&active, word) };
        // A choice that is being typed is what Enter takes, like a name.
        Prompt {
            entered: self.active.as_ref().map(|active| self.echo(active)).unwrap_or_default(),
            ask,
            options: shown.collect(),
            problem,
            armed: false,
            rows,
        }
    }

    /// The options that fit the word, or the choices of the option before its `=`.
    fn rows(&self, active: &Active, word: &str) -> Vec<Row> {
        let row = |text: String, kind: String, detail: String| Row { text, kind, detail, is_command: false };
        if let Some((key, typed)) = word.split_once('=') {
            let Some(slot) = active.option(key).filter(|_| !key.is_empty()) else { return Vec::new() };
            let about = active.param(&slot.name).map(|p| p.about.clone()).unwrap_or_default();
            let now = active.unset(&slot);
            let fits = active.choices(&slot).into_iter().filter(|c| plain(c).starts_with(&plain(typed)));
            let kind = |c: &str| if now.as_deref() == Some(c) { "Default".to_string() } else { String::new() };
            return fits.take(MAX_ROWS).map(|c| row(format!("{}={c}", title(&slot.name)), kind(&c), about.clone())).collect();
        }
        let typed = plain(word);
        if !typed.is_empty() && !typed.starts_with(|c: char| c.is_alphabetic()) {
            return Vec::new();
        }
        let fits = active.options(!typed.is_empty() || active.verb.plain).into_iter().filter(|s| plain(&s.name).starts_with(&typed));
        fits.filter(|s| self.typed_for(&s.name).is_none())
            .take(MAX_ROWS)
            .map(|s| {
                let about = active.param(&s.name).map(|p| p.about.clone()).unwrap_or_default();
                row(format!("{}=", title(&s.name)), active.unset(&s).unwrap_or_default(), about)
            })
            .collect()
    }
}

/// A line typed while a drawing tool waits for a point.
#[derive(Clone, Debug, PartialEq)]
pub enum ToolLine {
    /// Points for the tool, in mm.
    Points(Vec<[f64; 2]>),
    /// The length of the next segment, toward the pointer.
    Length(String),
    /// It goes on with something else, such as a radius: the whole command as a line.
    Finish(String),
    /// Another command.
    Other,
}

/// Reads a line for a drawing tool. `placed` are the points it has: a point's name or its place in
/// mm.
pub fn for_tool(verb: &Verb, placed: &[(Option<String>, [f64; 2])], unit: &str, line: &str) -> Result<ToolLine, Say> {
    let words = tokens(line);
    if words.is_empty() || words.iter().any(|w| w.starts_with(char::is_alphabetic)) {
        return Ok(ToolLine::Other);
    }
    let unit = millimetres(unit);
    let shown = |at: &[f64; 2]| at.iter().map(|v| (v / unit).to_string()).collect::<Vec<_>>();
    if let Some(word) = words.iter().find(|w| !w.contains([',', '<'])) {
        if matches!(verb.inputs.first(), Some(Slot { kind: Kind::Points(_), .. })) {
            let alone = words.len() == 1 && !placed.is_empty() && !word.starts_with('@');
            return if alone { Ok(ToolLine::Length(word.clone())) } else { Err(Say::NotAPoint(word.clone())) };
        }
        let given = placed.iter().map(|(name, at)| match name {
            // A place on a curve or a crossing holds commas of its own.
            Some(name) if name.contains(',') => format!("\"{name}\""),
            Some(name) => name.clone(),
            None => shown(at).join(","),
        });
        let all: Vec<String> = [verb.name.clone()].into_iter().chain(given).chain(words).collect();
        return Ok(ToolLine::Finish(all.join(" ")));
    }
    let before = placed.last().and_then(|(_, at)| shown(at).iter().map(|v| v.parse().ok()).collect());
    let mut reading = Reading { unit, before };
    let read = |word: &String| match reading.point(word, true)? {
        Value::Array(at) => match at.iter().filter_map(Value::as_f64).collect::<Vec<_>>()[..] {
            [x, y] if at.len() == 2 => Ok([x, y]),
            _ => Err(Say::NotAPoint(word.clone())),
        },
        _ => Err(Say::NotAPoint(word.clone())),
    };
    words.iter().map(read).collect::<Result<_, _>>().map(ToolLine::Points)
}

/// A place in mm as it is typed: in the design's unit, without the last digits of a click.
pub fn coordinates(at: [f64; 2], unit: &str) -> String {
    let unit = millimetres(unit);
    let number = |v: f64| {
        let text = format!("{:.6}", v / unit);
        let text = text.trim_end_matches('0').trim_end_matches('.');
        if text == "-0" { "0".to_string() } else { text.to_string() }
    };
    at.map(number).join(",")
}

/// What a drawing tool waits for after `placed` points.
pub fn tool_ask(verb: &Verb, placed: usize) -> Ask {
    match verb.inputs.get(placed) {
        Some(slot) if !matches!(slot.kind, Kind::Points(_)) => {
            let form = if slot.kind == Kind::Point { "x,y" } else { "" };
            Ask::Input { name: title(&slot.name), form, offer: None }
        }
        _ => Ask::NextPoint,
    }
}

/// Where the word that is being typed starts.
fn last_word(text: &str) -> usize {
    let words = split(text, char::is_whitespace);
    text.len() - words.last().map_or(0, String::len)
}

/// The line with a suggestion in place of the word that is typed.
pub fn accept(line: &str, row: &Row) -> String {
    let at = last_word(line);
    let end = if row.text.ends_with('=') { "" } else { " " };
    format!("{}{}{end}", line.get(..at).unwrap_or_default(), row.text)
}

fn command_row(verb: &Verb) -> Row {
    let input = |s: &Slot| match s.name.strip_prefix('p').and_then(|n| n.parse::<u8>().ok()) {
        Some(at) => format!("Point{}", at.saturating_add(1)),
        None => title(&s.name),
    };
    let inputs: Vec<String> = verb.inputs.iter().map(input).collect();
    let kind = if verb.plain { verb.id.clone() } else { inputs.join(" ") };
    let detail = if verb.others.is_empty() { verb.id.clone() } else { format!("{} ({})", verb.id, verb.others.join(", ")) };
    Row { text: verb.name.clone(), kind, detail, is_command: true }
}
