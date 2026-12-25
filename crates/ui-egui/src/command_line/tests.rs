use super::language::*;
use super::*;
use crate::scenario::Harness;

/// The app, for the language: a few schemas and a selection.
struct Fake {
    draws: bool,
    selected: Vec<Value>,
    unit: &'static str,
}

fn length() -> Value {
    json!({"anyOf": [{"type": "number"}, {"type": "string"}]})
}

/// A point whose coordinates may be expressions.
fn place() -> Value {
    json!({"anyOf": [{"type": "array", "items": length()}, {"type": "string"}]})
}

impl Host for Fake {
    fn info(&mut self, command: &str) -> Result<Arc<Info>, String> {
        let input = match command {
            "solid.box" => json!({"required": ["length", "width", "height"], "properties": {
                "length": length(), "width": length(), "height": length(), "corner": place(), "body_name": {"type": ["string", "null"]},
                "centered": {"type": "boolean", "default": false},
                "operation": {"$ref": "#/$defs/Op", "default": "new"}},
                "$defs": {"Op": {"oneOf": [{"const": "new"}, {"const": "join"}, {"enum": ["cut"]}]}}}),
            "solid.sphere" => json!({"properties": {"radius": length(), "center": place()}}),
            "solid.fillet" => json!({"properties": {"radius": length(), "edges": {"type": "array"}}}),
            "sketch.line" => json!({"properties": {"points": {"type": "array", "items": place()}, "closed": {"type": "boolean"}}}),
            "sketch.move" => {
                json!({"properties": {"translate": {"type": "array", "items": {"type": "number"}}, "entities": {"type": "array", "items": {"type": "string"}}}})
            }
            "sketch.text" => json!({"properties": {"text": {"type": "string"}, "at": place(), "height": length()}}),
            "surface.thicken" => json!({"required": ["thickness"], "properties": {"thickness": length(), "flip": {"type": "boolean"}}}),
            _ => Value::Null,
        };
        Ok(Arc::new(info(&json!({"label": "", "params": "", "input": input}))))
    }

    fn selected(&mut self) -> Vec<Value> {
        self.selected.clone()
    }

    fn unit(&self) -> String {
        self.unit.into()
    }

    fn draws(&self, command: &str) -> bool {
        self.draws && command.starts_with("sketch.")
    }
}

/// A line of the language alone, with the runs it asked for.
struct Typist {
    host: Fake,
    state: State,
    names: Catalogue,
    ran: Vec<(String, Value)>,
}

impl Typist {
    fn new() -> Self {
        let names = Catalogue::new([("surface.thicken", "Thicken Surface"), ("solid.box", "Box"), ("other.box", "Box")]);
        Self { host: Fake { draws: false, selected: Vec::new(), unit: "mm" }, state: State::default(), names, ran: Vec::new() }
    }

    fn enter(&mut self, line: &str) -> Outcome {
        let outcome = self.state.submit(&mut self.host, &self.names, line);
        if let Outcome::Run(job) = &outcome {
            self.ran.push((job.id.clone(), job.args.clone()));
            self.state.finished(job.clone(), Ok(&json!({"name": "Made1"})));
        }
        outcome
    }

    fn prompt(&mut self, line: &str) -> Prompt {
        self.state.prompt(&mut self.host, &self.names, line)
    }

    fn args(&self) -> Value {
        self.ran.last().map(|(_, args)| args.clone()).unwrap_or_default()
    }
}

fn input(name: &str, form: &'static str, offer: Option<&str>) -> Ask {
    Ask::Input { name: name.into(), form, offer: offer.map(String::from) }
}

/// Every row of the table names a command and parameters the app has, and no name twice.
#[test]
fn the_table_fits_the_commands_there_are() {
    let mut session = solidcraft_engine_app::session();
    let mut names = std::collections::BTreeSet::new();
    let mut rows = 0;
    for line in include_str!("verbs.txt").lines().filter(|l| !l.is_empty() && !l.starts_with('#')) {
        rows += 1;
        let columns: Vec<&str> = line.split(" |").map(str::trim).collect();
        for name in columns[0].split(", ") {
            assert!(names.insert(name.to_lowercase()), "{name} twice");
        }
        let reply = session.execute("engine.describe", &json!({"command": columns[1]})).unwrap_or_else(|e| panic!("{line}: {e}"));
        let Some(properties) = reply["input"]["properties"].as_object() else { continue };
        for word in columns[2..].iter().flat_map(|c| c.split_whitespace()) {
            let name = word.split([':', '=', '!']).next().unwrap();
            assert!(properties.contains_key(name), "{}: no parameter {name}", columns[0]);
        }
    }
    assert!(rows > 100);
}

#[test]
fn a_name_means_its_command_or_the_only_one_that_starts_so() {
    let names = Typist::new().names;
    let first = |text: &str| {
        let (hits, sure) = names.find(text);
        (hits.first().map(|v| v.id.clone()).unwrap_or_default(), sure)
    };
    for (text, id) in [
        ("box", "solid.box"),
        ("solid.box", "solid.box"),
        ("CombineJoin", "solid.combine"),
        ("CenterDiameterCircle", "sketch.circle.center"),
        ("sph", "solid.sphere"),
        ("thicken", "surface.thicken"),
        ("other.box", "other.box"),
    ] {
        assert_eq!(first(text), (id.to_string(), true), "{text}");
    }
    assert!(!first("three").1, "an arc, a circle and a rectangle");
    assert_eq!(first("nonsense"), (String::new(), false));
}

#[test]
fn name_inputs_and_options_on_one_line_run_the_command() {
    let mut t = Typist::new();
    t.enter("Box 40 20 5 Operation=Join");
    assert_eq!(t.ran[0], ("solid.box".into(), json!({"length": "40", "width": "20", "height": "5", "operation": "join"})));
    assert_eq!(t.state.log, [Entry::Ran { line: "Box 40 20 5 Operation=Join".into(), result: "Made1".into() }]);
    t.enter("box op=c corner=1,2,3 w/2 \"a + 1\" 5");
    assert_eq!(t.args(), json!({"length": "w/2", "width": "a + 1", "height": "5", "operation": "cut", "corner": ["1", "2", "3"]}));
    // Enter on its own does it again.
    t.enter("");
    assert_eq!((t.ran.len(), &t.ran[1]), (3, &t.ran[2]));
}

#[test]
fn left_out_inputs_are_asked_for_in_turn_and_the_last_values_are_offered() {
    let mut t = Typist::new();
    t.enter("box 40");
    let prompt = t.prompt("");
    assert_eq!((prompt.entered.as_str(), &prompt.ask), ("Box 40", &input("Width", "", None)));
    let shown = |name: &str, value: Option<&str>, given| Shown { name: name.into(), value: value.map(String::from), given };
    assert_eq!(prompt.options[..2], [shown("Operation", Some("new"), false), shown("Corner", None, false)]);
    t.enter("op=join");
    assert_eq!(t.prompt("").options[0], shown("Operation", Some("join"), true));
    t.enter("20");
    assert!(t.ran.is_empty());
    t.enter("5");
    assert_eq!(t.args(), json!({"length": "40", "width": "20", "height": "5", "operation": "join"}));
    assert_eq!(t.prompt("box ").ask, input("Length", "", Some("40")));
    for line in ["box", "", "30", ""] {
        t.enter(line);
    }
    assert_eq!(t.args(), json!({"length": "40", "width": "30", "height": "5"}));
}

#[test]
fn the_prompt_follows_the_line_as_it_is_typed() {
    let mut t = Typist::new();
    assert_eq!(t.prompt("box 4").ask, input("Length", "", None));
    assert_eq!(t.prompt("box 40 ").ask, input("Width", "", None));
    assert_eq!(t.prompt("box 40 20 5 ").ask, Ask::Ready);
    assert_eq!(t.prompt("box 1 2 3 4 ").problem, Some(Say::TooMany { command: "Box".into(), text: "4".into() }));
    assert_eq!(t.prompt("box nope=1 ").problem, Some(Say::NoOption { command: "Box".into(), option: "nope".into() }));
    assert_eq!(t.prompt("line 5 ").problem, Some(Say::NotAPoint("5".into())));
    assert!(t.ran.is_empty() && !t.state.busy());
}

#[test]
fn suggestions_are_names_then_options_then_choices() {
    let mut t = Typist::new();
    let texts = |p: &Prompt| p.rows.iter().map(|r| r.text.clone()).collect::<Vec<_>>();
    // The names that start with it come first, then those that hold it.
    let prompt = t.prompt("three");
    assert!(prompt.armed);
    assert_eq!(texts(&prompt), ["ThreePointArc", "ThreePointCircle", "ThreePointRectangle", "PlaneThroughThreePoints"]);
    let prompt = t.prompt("rect");
    assert_eq!((prompt.rows[0].text.as_str(), prompt.rows[0].kind.as_str()), ("Rectangle", "Point1 Point2"), "the plain one first");
    assert_eq!(texts(&t.prompt("box 40 o")), ["Operation="]);
    // The seldom used ones only once they are asked for.
    assert_eq!(texts(&t.prompt("box 40 cent")), ["Center=", "Centered="]);
    assert!(texts(&t.prompt("box 40 2")).is_empty());
    let prompt = t.prompt("box 40 op=j");
    assert_eq!(texts(&prompt), ["Operation=join"]);
    assert_eq!(accept("box 40 op=j", &prompt.rows[0]), "box 40 Operation=join ");
    assert_eq!(accept("three", &t.prompt("three").rows[1]), "ThreePointCircle ");
}

#[test]
fn points_are_read_in_order_and_from_the_last_one() {
    let mut t = Typist::new();
    t.enter("line 0,0 40,0 @0,20 closed=yes");
    assert_eq!(t.args(), json!({"points": [["0", "0"], ["40", "0"], ["40", "20"]], "closed": true}));
    for line in ["line", "p1", "5,5", "6,6"] {
        t.enter(line);
    }
    assert_eq!((t.ran.len(), t.prompt("").ask), (1, Ask::NextPoint));
    t.enter("");
    assert_eq!(t.args(), json!({"points": ["p1", ["5", "5"], ["6", "6"]]}));
}

/// `10<90` is a distance and an angle, from the origin or, after `@`, from the last point.
#[test]
fn a_point_can_be_a_distance_and_an_angle() {
    let mut t = Typist::new();
    t.enter("sketchmove 10<90 l1");
    let at = |args: &Value, i: usize| args["translate"][i].as_f64().unwrap();
    let args = t.args();
    assert!(at(&args, 0).abs() < 1e-9 && (at(&args, 1) - 10.0).abs() < 1e-9, "{args}");
    t.enter("line 5,5 @10<0");
    assert_eq!(t.args()["points"][1], json!(["15", "5"]));
    for wrong in ["line 0,0 10<", "line 0,0 <45", "line 0,0 1<2<3", "line 0,0 @a<5"] {
        assert_eq!(t.enter(wrong), Outcome::Kept, "{wrong}");
    }
}

/// SolidCraft reads plain numbers in mm, and text in the design's unit.
#[test]
fn plain_numbers_are_converted_from_the_designs_unit() {
    let mut t = Typist::new();
    t.host.unit = "in";
    t.enter("sketchmove 1,2 l1,l2");
    assert_eq!(t.args(), json!({"translate": [25.4, 50.8], "entities": ["l1", "l2"]}));
    t.enter("sphere 1 center=1,0,0");
    assert_eq!(t.args(), json!({"radius": "1", "center": ["1", "0", "0"]}));
}

#[test]
fn what_is_selected_in_the_view_is_taken() {
    let mut t = Typist::new();
    t.enter("fillet 2");
    assert_eq!(t.prompt("").ask, Ask::Select("Edges".into()));
    t.host.selected = vec![json!({"type": "edge", "body": "Body1", "index": 3, "point": [1, 2, 3]})];
    assert_eq!(t.prompt("").ask, Ask::Selected(1));
    t.enter("");
    assert_eq!(t.args(), json!({"radius": "2", "edges": [{"body": "Body1", "index": 3}]}));
    t.host.selected = ["A", "B", "C"].map(|n| json!({"type": "body", "name": n})).to_vec();
    t.enter("combinecut");
    assert_eq!(t.args(), json!({"operation": "cut", "target": "A", "tools": ["B", "C"]}));
    // Typed names win over the selection.
    t.enter("combinejoin X Y Z");
    assert_eq!(t.args(), json!({"operation": "join", "target": "X", "tools": ["Y", "Z"]}));
}

#[test]
fn a_command_outside_the_table_opens_its_dialog_or_takes_what_it_requires() {
    let mut t = Typist::new();
    assert_eq!(t.enter("thickensurface"), Outcome::Open("surface.thicken".into()));
    assert!(!t.state.busy());
    t.enter("thicken 2 flip=yes");
    assert_eq!(t.ran, [("surface.thicken".into(), json!({"thickness": "2", "flip": true}))]);
}

/// In a sketch, a name alone starts the app's tool; with inputs the line runs.
#[test]
fn a_shapes_name_alone_starts_its_tool() {
    let mut t = Typist::new();
    t.host.draws = true;
    assert_eq!(t.enter("line"), Outcome::Open("sketch.line".into()));
    assert!(!t.state.busy());
    t.enter("line 0,0 1,1");
    assert_eq!(t.ran.len(), 1);
}

#[test]
fn a_line_for_a_drawing_tool_is_points_or_what_finishes_it() {
    let t = Typist::new();
    let circle = t.names.row("sketch.circle.center").unwrap();
    let placed = [(None, [25.4, 50.8])];
    let read = |placed: &[(Option<String>, [f64; 2])], line: &str| for_tool(circle, placed, "in", line);
    assert_eq!(read(&[], "1,2 @1,0"), Ok(ToolLine::Points(vec![[25.4, 50.8], [50.8, 50.8]])));
    assert_eq!(read(&placed, "@1,0"), Ok(ToolLine::Points(vec![[50.8, 50.8]])));
    assert_eq!(read(&placed, "5"), Ok(ToolLine::Finish("Circle 1,2 5".into())));
    assert_eq!(read(&[(Some("p3".into()), [0.0, 0.0])], "5"), Ok(ToolLine::Finish("Circle p3 5".into())));
    // A centre clicked on a line is held there.
    let on = "on:l1:18.5,0";
    let Ok(ToolLine::Finish(line)) = read(&[(Some(on.into()), [18.5, 0.0])], "5") else { panic!("a line") };
    let mut whole = Typist::new();
    whole.enter(&line);
    assert_eq!(whole.args()["center"], json!(on));
    assert_eq!(read(&placed, "Box 1 2 3"), Ok(ToolLine::Other));
    assert_eq!(read(&placed, "1,2,3"), Err(Say::NotAPoint("1,2,3".into())));
    // A line's segment by its length alone, once it has a start.
    let line = t.names.row("sketch.line").unwrap();
    assert_eq!(for_tool(line, &placed, "mm", "40"), Ok(ToolLine::Length("40".into())));
    assert_eq!(for_tool(line, &[], "mm", "40"), Err(Say::NotAPoint("40".into())));
    assert_eq!((coordinates([25.4, -0.0], "in"), coordinates([1.0 / 3.0, 20.0], "mm")), ("1,0".into(), "0.333333,20".into()));
    assert_eq!((tool_ask(circle, 0), tool_ask(circle, 1)), (input("Center", "x,y", None), input("Radius", "", None)));
}

#[test]
fn a_wrong_line_stays_whole_and_a_failed_command_gives_its_line_back() {
    let mut t = Typist::new();
    assert_eq!(t.enter("box 1 2 nope=3"), Outcome::Kept);
    assert!(!t.state.busy());
    assert_eq!((t.enter("three 1"), t.enter("nonsense")), (Outcome::Kept, Outcome::Kept));
    let Outcome::Run(job) = t.state.submit(&mut t.host, &t.names, "box 1 2 0") else { panic!("it runs") };
    let again = t.state.finished(job, Err("the kernel refused".into()));
    assert_eq!((again.as_deref(), t.state.busy()), (Some("Box 1 2 0"), false));
}

#[test]
fn a_text_takes_the_whole_line_when_it_is_asked_for() {
    let mut t = Typist::new();
    for line in ["text 0,0", "two words", ""] {
        t.enter(line);
    }
    assert_eq!(t.args(), json!({"at": ["0", "0"], "text": "two words", "height": "5"}));
    assert_eq!(t.state.last.as_deref(), Some("Text 0,0 \"two words\" 5"));
}

#[test]
fn odd_text_is_refused_not_a_crash() {
    let long = "9".repeat(MAX_LINE + 1);
    for line in [
        "é 1",
        "box é=1",
        "box = =",
        "box \"",
        "line @",
        "line [",
        "line ,, @1,1",
        "box  é",
        "combinejoin , ,",
        "move -",
        "fillet \"\" \"\"",
        "box ={[(",
        "line 1e999,0 0,0",
        &long,
    ] {
        let mut t = Typist::new();
        for end in line.char_indices().map(|(i, c)| i + c.len_utf8()).take(64) {
            for row in t.prompt(&line[..end]).rows {
                accept(&line[..end], &row);
            }
        }
        t.enter(line);
        t.enter(line);
        t.enter("");
    }
}

fn shown() -> Harness {
    let mut h = Harness::new();
    h.app.home.open = false;
    h.app.start("view.command_line");
    h.frames(6);
    h
}

fn keys(h: &mut Harness, keys: &[&str]) {
    for key in keys {
        h.step(&json!({"key": key})).unwrap();
        h.frames(2);
    }
}

fn type_in(h: &mut Harness, text: &str) {
    h.step(&json!({"text": text})).unwrap();
    h.frames(2);
}

fn bodies(h: &Harness) -> usize {
    h.app.session.doc.features.len()
}

/// The shortcut shows the panel as one row beside the History, each half as wide, and the field
/// has the keyboard: a line and Enter make the box, and typing goes on with the next one.
#[test]
fn a_typed_line_and_enter_run_and_the_field_keeps_the_keyboard() {
    let mut h = Harness::new();
    h.app.home.open = false;
    h.frames(3);
    assert!(crate::scenario::rect_of("command_line:field").is_none(), "hidden until asked for");
    h.step(&json!({"key": "P", "cmd": true, "shift": true})).unwrap();
    h.frames(6);
    let field = crate::scenario::rect_of("command_line:field").expect("the field");
    let viewport = h.app.viewport.rect.unwrap();
    assert!(field.width() > viewport.width() / 8.0 && field.left() > viewport.center().x - 40.0, "{field:?} in {viewport:?}");
    type_in(&mut h, "Box 40 20 5");
    keys(&mut h, &["Enter"]);
    h.frames(4);
    assert_eq!((bodies(&h), h.app.command_line.line.as_str()), (1, ""));
    type_in(&mut h, "sphere 6 center=0,0,20");
    keys(&mut h, &["Enter"]);
    h.frames(4);
    assert_eq!(bodies(&h), 2);
    h.app.run("view.command_line", json!({"visible": false})).unwrap();
    h.frames(4);
    assert!(!h.app.preferences.command_line);
}

/// Tab completes, the arrows choose and bring lines back, and Escape takes back one thing at a
/// time before it leaves the field.
#[test]
fn the_keys_complete_choose_recall_and_cancel() {
    let mut h = shown();
    type_in(&mut h, "sph");
    keys(&mut h, &["Tab"]);
    assert_eq!(h.app.command_line.line, "Sphere ");
    type_in(&mut h, "6 op");
    keys(&mut h, &["Tab"]);
    assert_eq!(h.app.command_line.line, "Sphere 6 Operation=");
    keys(&mut h, &["Down", "Down", "Enter"]);
    assert_eq!(h.app.command_line.line, "Sphere 6 Operation=join ", "Enter takes the chosen one");
    keys(&mut h, &["Escape", "Up"]);
    assert_eq!(h.app.command_line.line, "", "nothing ran yet");
    type_in(&mut h, "box 1 2 3");
    keys(&mut h, &["Enter"]);
    h.frames(4);
    // Up lists the earlier lines, the newest chosen; Enter brings it back, and Enter runs it.
    keys(&mut h, &["Up", "Enter"]);
    assert_eq!((h.app.command_line.line.as_str(), bodies(&h)), ("Box 1 2 3 ", 1));
    keys(&mut h, &["Escape", "Up", "Escape"]);
    assert!(!h.app.command_line.history && h.app.command_line.line.is_empty());
    assert_eq!(h.app.preferences.command_line_history, ["Box 1 2 3"], "kept for the next session");
    type_in(&mut h, "box");
    keys(&mut h, &["Enter"]);
    assert!(h.app.command_line.state.busy());
    let typing = |h: &Harness| h.ctx.memory(|m| m.has_focus(h.app.command_line.field.unwrap()));
    keys(&mut h, &["Escape"]);
    assert!(!h.app.command_line.state.busy() && typing(&h));
    keys(&mut h, &["Escape"]);
    assert!(!typing(&h), "the last Escape gives the keyboard back");
    assert_eq!(bodies(&h), 1);
}

/// A failed command says why in the panel and changes nothing.
#[test]
fn a_refused_command_says_so_in_the_panel() {
    let mut h = shown();
    type_in(&mut h, "Box 0 0 0");
    keys(&mut h, &["Enter"]);
    h.frames(4);
    assert_eq!(bodies(&h), 0);
    let Some(Entry::Problem(Say::App(reason))) = h.app.command_line.state.log.last() else { panic!("a reason") };
    assert!(reason.contains("positive size"), "{reason}");
    assert_eq!(h.app.command_line.line, "Box 0 0 0", "to be put right");
    // The button does what Escape does, for a keyboard on the screen.
    h.step(&json!({"click": {"handle": "command_line:clear"}})).unwrap();
    h.frames(2);
    assert_eq!(h.app.command_line.line, "");
    assert!(!h.app.command_line.state.wrong, "what went wrong goes with it");
}

/// In a sketch the panel and the app's own drawing tool work as one: typed points go to the tool,
/// a number finishes a shape its clicks began, and an empty Enter or Escape ends it.
#[test]
fn typed_points_go_to_the_drawing_tool() {
    let mut h = shown();
    let enter = |h: &mut Harness, line: &str| {
        type_in(h, line);
        keys(h, &["Enter"]);
        h.frames(4);
    };
    let curves = |h: &mut Harness| {
        let sketch = h.app.session.execute("sketch.inspect", &json!({})).unwrap();
        sketch["curves"].as_array().map_or(0, Vec::len)
    };
    enter(&mut h, "Sketch XY");
    enter(&mut h, "Line");
    assert_eq!(h.app.tool.as_ref().map(|t| t.cmd), Some("sketch.line"));
    enter(&mut h, "0,0 40,0");
    enter(&mut h, "@0,20");
    assert_eq!(curves(&mut h), 2);
    enter(&mut h, "Circle");
    enter(&mut h, "10,10");
    assert_eq!(h.app.tool.as_ref().map(|t| (t.cmd, t.pts.len())), Some(("sketch.circle.center", 1)));
    enter(&mut h, "3");
    assert_eq!(curves(&mut h), 3);
    assert!(h.app.tool.as_ref().is_some_and(|t| t.pts.is_empty()), "ready for the next one");
    keys(&mut h, &["Escape"]);
    assert!(h.app.tool.is_none());
    // What was drawn is one line, which draws it again.
    let history = |h: &Harness| h.app.preferences.command_line_history.clone();
    assert!(history(&h).contains(&"Line 0,0 40,0 @0,20".to_string()), "{:?}", history(&h));
    // A length goes toward the pointer; it never was in the view, so along X.
    enter(&mut h, "Line");
    enter(&mut h, "0,50");
    enter(&mut h, "30");
    enter(&mut h, "@5<90");
    enter(&mut h, "");
    assert_eq!(history(&h).last().map(String::as_str), Some("Line 0,50 30,50 @5<90"));
    assert_eq!(curves(&mut h), 5);
    // A shape with a fixed number of points is done with its last one.
    enter(&mut h, "Rectangle");
    enter(&mut h, "60,0 @10,5");
    assert_eq!(history(&h).last().map(String::as_str), Some("Rectangle 60,0 @10,5"));
    keys(&mut h, &["Escape"]);
    // Finish leaves the sketch's workspace, and typing goes on.
    enter(&mut h, "Finish");
    h.frames(6);
    enter(&mut h, "Box 1 2 3");
    assert_eq!(bodies(&h), 2);
}

#[test]
fn earlier_lines_are_kept_once_and_a_strange_setting_is_harmless() {
    let mut history: Vec<String> = (0..HISTORY_LINES + 5).map(|i| format!("Sphere {i}")).collect();
    remember(&mut history, "Sphere 20".into());
    assert_eq!((history.len(), history.last().map(String::as_str)), (HISTORY_LINES, Some("Sphere 20")));
    assert_eq!(history.iter().filter(|line| *line == "Sphere 20").count(), 1);
    let odd = ["", "a\nb", &"9".repeat(MAX_LINE + 1), "Box 1 2 3"].map(String::from);
    assert_eq!(earlier(&odd).len(), 1);
}
