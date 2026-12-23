use super::*;

/// The app, for tests: a few schemas, a selection, and a record of what was run.
#[derive(Default)]
struct Fake {
    ran: Vec<(String, Value)>,
    selected: Vec<Value>,
    units: &'static str,
    fail: bool,
}

fn length() -> Value {
    json!({"anyOf": [{"type": "number"}, {"type": "string"}]})
}

/// A point whose coordinates may be expressions.
fn place() -> Value {
    json!({"anyOf": [{"type": "array", "items": length()}, {"type": "string"}]})
}

fn schema(properties: Value) -> Result<Value, String> {
    Ok(json!({"label": "", "params": "", "input": {"type": "object", "properties": properties}}))
}

impl Host for Fake {
    fn describe(&mut self, command: &str) -> Result<Value, String> {
        match command {
            "solid.box" => Ok(json!({"label": "Box", "params": "", "input": {"type": "object",
                "required": ["length", "width", "height"],
                "properties": {
                    "centered": {"type": "boolean", "default": false},
                    "corner": {"$ref": "#/$defs/Place", "description": "The minimum corner.\nDefault: the origin. More."},
                    "face": {"description": "Refused: it belongs inside `plane`."},
                    "height": length(),
                    "length": length(),
                    "body_name": {"type": ["string", "null"]},
                    "operation": {"$ref": "#/$defs/Op", "default": "new"},
                    "width": length()
                },
                "$defs": {"Place": place(), "Op": {"oneOf": [{"const": "new"}, {"const": "join"}, {"enum": ["cut"]}]}}}})),
            "solid.sphere" => schema(json!({"radius": length(), "center": place()})),
            "solid.fillet" => schema(json!({"radius": length(), "edges": {"type": "array"}, "tangent_chain": {"type": "boolean", "default": true}})),
            "solid.shell" => schema(json!({"thickness": length(), "faces": {"type": "array"}, "body": {"type": "string"}})),
            "solid.combine" => schema(
                json!({"operation": {"type": "string"}, "target": {"type": "string"}, "tools": {"type": "array", "items": {"type": "string"}}}),
            ),
            "solid.extrude" => schema(json!({"distance": length(), "through_all": {"type": "boolean"}, "operation": {"type": "string"}})),
            "sketch.line" => schema(json!({"points": {"type": "array", "items": place()}, "closed": {"type": "boolean"}})),
            "sketch.move" => schema(
                json!({"translate": {"type": "array", "items": {"type": "number"}}, "entities": {"type": "array", "items": {"type": "string"}}}),
            ),
            "sketch.polygon.inscribed" => schema(json!({
                "center": {"type": "array", "items": {"type": "number"}}, "sides": {"type": "number"},
                "radius": {"type": "number", "description": "To each corner, in mm. Positive."}})),
            "sketch.text" => schema(json!({"text": {"type": "string"}, "at": place(), "height": length()})),
            _ => Ok(json!({"label": command, "params": "anything", "input": null})),
        }
    }

    fn run(&mut self, command: &str, args: &Value) -> Result<Value, String> {
        match command {
            "selection.get" => return Ok(json!({"items": self.selected})),
            "document.inspect" => return Ok(json!({"units": self.units})),
            _ if self.fail => return Err("the kernel refused".into()),
            _ => {}
        }
        self.ran.push((command.to_string(), args.clone()));
        Ok(json!({"name": "Made1"}))
    }
}

impl Fake {
    fn last(&self) -> (&str, Value) {
        self.ran.last().map(|(c, a)| (c.as_str(), a.clone())).expect("a command ran")
    }
}

fn enter(state: &mut State, host: &mut Fake, line: &str) -> View {
    state.line = line.into();
    state.enter(host, false)
}

/// Clicks the row that stands for `id`, as the app reports it: by its place.
fn click(state: &mut State, host: &mut Fake, id: &str) -> View {
    let place = state.shown.iter().position(|row| row == id).unwrap_or_else(|| panic!("no row {id} in {:?}", state.shown));
    state.pick(host, &place.to_string())
}

fn said(state: &State) -> &str {
    state.log.last().map_or("", |(text, _)| text)
}

#[test]
fn every_row_of_the_table_reads_and_every_name_is_its_own() {
    let mut names: Vec<String> = verbs().iter().flat_map(|v| v.others.iter().chain([&v.name]).map(|n| plain(n))).collect();
    let count = names.len();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), count);
    assert!(verbs().len() > 100);
    for v in verbs() {
        assert!(v.id.contains('.'), "{v:?}");
        for slot in v.inputs.iter().chain(&v.options) {
            assert!(slot.name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'), "{v:?}");
            // A misspelt kind would read as a single choice.
            assert!(!matches!(&slot.kind, Kind::Choice(c) if c.len() < 2), "{v:?}");
        }
    }
}

#[test]
fn a_schema_gives_types_defaults_choices_and_what_is_in_mm() {
    let mut host = Fake::default();
    let read = info(&host.describe("solid.box").unwrap());
    let names: Vec<&str> = read.params.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["length", "width", "height", "centered", "corner", "body_name", "operation"]);
    assert_eq!((read.params[4].usual.as_str(), read.params[4].mm), ("the origin", false));
    assert_eq!((&read.params[6].choices[..], &read.params[6].default), (&["new", "join", "cut"].map(String::from)[..], &Some(json!("new"))));
    let read = info(&host.describe("sketch.polygon.inscribed").unwrap());
    assert_eq!(read.params.iter().map(|p| (p.name.as_str(), p.mm)).collect::<Vec<_>>(), [("center", true), ("sides", false), ("radius", true)]);
}

#[test]
fn a_name_finds_its_command() {
    let one = |text: &str| match find(text) {
        Found::One(v) => v.name.clone(),
        other => panic!("{text}: {other:?}"),
    };
    assert_eq!(one("box"), "Box");
    assert_eq!(one("solid.box"), "Box");
    assert_eq!(one("CenterDiameterCircle"), "Circle");
    assert_eq!(one("sph"), "Sphere");
    // An exact name wins over the names that start with it.
    assert_eq!(one("circle"), "Circle");
    assert!(matches!(find("rectangle"), Found::One(v) if v.name == "Rectangle"));
    assert!(matches!(find("three"), Found::Many(hits) if hits.len() == 3));
    assert_eq!(find("nonsense"), Found::None);
}

#[test]
fn name_inputs_and_options_on_one_line_run_the_command() {
    let (mut host, mut state) = (Fake::default(), State::default());
    let view = enter(&mut state, &mut host, "Box 40 20 5 Operation=Join");
    assert_eq!(host.last(), ("solid.box", json!({"length": "40", "width": "20", "height": "5", "operation": "join"})));
    assert_eq!(said(&state), "Box 40 20 5 Operation=Join  →  Made1");
    assert_eq!(view.prompt, "Command  (Enter repeats: Box 40 20 5 Operation=Join):");
    // Short, in any case, an option before the inputs, a point, an expression.
    enter(&mut state, &mut host, "box op=c corner=1,2,3 w/2 \"a + 1\" 5");
    assert_eq!(host.last().1, json!({"length": "w/2", "width": "a + 1", "height": "5", "operation": "cut", "corner": ["1", "2", "3"]}));
    // Enter on its own does it again.
    enter(&mut state, &mut host, "");
    assert_eq!(host.ran.len(), 3);
    assert_eq!(host.ran[1], host.ran[2]);
}

#[test]
fn left_out_inputs_are_asked_for_in_turn_with_the_options_shown() {
    let (mut host, mut state) = (Fake::default(), State::default());
    let view = enter(&mut state, &mut host, "box 40");
    assert_eq!(view.prompt, "Box 40 › Width  ( Operation=new  Corner  Center  BodyName ):");
    assert_eq!(view.field, "");
    let view = enter(&mut state, &mut host, "op=join");
    assert_eq!(view.prompt, "Box 40 Operation=join › Width  ( Operation=join  Corner  Center  BodyName ):");
    enter(&mut state, &mut host, "20");
    assert!(host.ran.is_empty());
    enter(&mut state, &mut host, "5");
    assert_eq!(host.last().1, json!({"length": "40", "width": "20", "height": "5", "operation": "join"}));
    // The next time the last values are offered, and an empty line takes them.
    let view = enter(&mut state, &mut host, "box");
    assert!(view.prompt.starts_with("Box › Length <40>  ("), "{}", view.prompt);
    enter(&mut state, &mut host, "");
    enter(&mut state, &mut host, "30");
    enter(&mut state, &mut host, "");
    assert_eq!(host.last().1, json!({"length": "40", "width": "30", "height": "5"}));
}

#[test]
fn an_input_without_a_value_to_offer_is_asked_for_again() {
    let (mut host, mut state) = (Fake::default(), State::default());
    enter(&mut state, &mut host, "sphere");
    enter(&mut state, &mut host, "");
    assert_eq!((said(&state), host.ran.len()), ("✗ Radius", 0));
    state.enter(&mut host, true);
    assert_eq!((state.command.as_deref(), host.ran.len()), (Some("Sphere"), 0));
    state.cancel(&mut host);
    assert_eq!((state.command.as_deref(), said(&state)), (None, "Sphere cancelled"));
}

#[test]
fn the_prompt_follows_the_line_as_it_is_typed() {
    let (mut host, mut state) = (Fake::default(), State::default());
    let mut prompt = |text: &str| state.typed(&mut host, text).prompt;
    assert!(prompt("box").starts_with("Box › Length  ("));
    assert!(prompt("box 4").starts_with("Box › Length  ("));
    assert!(prompt("box 40 ").starts_with("Box 40 › Width  ("));
    assert!(prompt("box 40 20 5 ").starts_with("Box 40 20 5 › Enter to run  ("));
    assert_eq!(prompt("box 1 2 3 4 "), "✗ Box takes no more inputs: `4`");
    assert_eq!(prompt("box nope=1 "), "✗ Box has no option nope");
    let view = state.typed(&mut host, "three");
    assert_eq!(view.rows[0], ("verb:ThreePointArc".into(), "ThreePointArc   Start End Through".into()));
    assert!(host.ran.is_empty());
}

#[test]
fn two_spaces_or_a_semicolon_are_enter_while_typing() {
    for (line, runs) in [("box 40 20 5  ", 1), ("box;40;20;5;", 1), ("box  40  20  5  ", 1), ("box 40 20 5 ", 0), ("box \"a  b\" 2 3 ", 0)] {
        let (mut host, mut state) = (Fake::default(), State::default());
        let mut typed = String::new();
        for c in line.chars() {
            typed.push(c);
            let field = state.typed(&mut host, &typed).field;
            // What was entered is not put back when the field is left.
            assert_eq!(field, if state.line.is_empty() && !state.consumed.is_empty() { "" } else { typed.as_str() });
        }
        assert_eq!(host.ran.len(), runs, "{line}");
        // The field was left and is empty again: what is typed now is a new line.
        state.typed(&mut host, "s");
        assert_eq!(state.consumed, "");
    }
}

#[test]
fn the_next_line_can_follow_in_the_same_field() {
    let (mut host, mut state) = (Fake::default(), State::default());
    let mut typed = String::new();
    for c in "box 1 2 3  sphere 4  ".chars() {
        typed.push(c);
        state.typed(&mut host, &typed);
    }
    assert_eq!(host.ran.iter().map(|(c, _)| c.as_str()).collect::<Vec<_>>(), ["solid.box", "solid.sphere"]);
}

#[test]
fn points_are_read_in_order_and_from_the_last_one() {
    let (mut host, mut state) = (Fake::default(), State::default());
    enter(&mut state, &mut host, "line 0,0 40,0 @0,20 closed=yes");
    assert_eq!(host.last(), ("sketch.line", json!({"points": [["0", "0"], ["40", "0"], ["40", "20"]], "closed": true})));
    // One at a time, an empty line ends them.
    enter(&mut state, &mut host, "line");
    enter(&mut state, &mut host, "p1");
    let view = enter(&mut state, &mut host, "5,5");
    assert!(view.prompt.starts_with("Line p1 5,5 › Next point, or Enter when done"), "{}", view.prompt);
    enter(&mut state, &mut host, "6,6");
    assert_eq!(host.ran.len(), 1);
    enter(&mut state, &mut host, "");
    assert_eq!(host.last().1, json!({"points": ["p1", ["5", "5"], ["6", "6"]]}));
    enter(&mut state, &mut host, "line 5 6");
    assert_eq!(said(&state), "✗ `5` is not a point: type it as x,y or x,y,z");
}

#[test]
fn plain_numbers_the_app_reads_in_mm_are_converted_from_the_designs_unit() {
    let (mut host, mut state) = (Fake { units: "in", ..Fake::default() }, State::default());
    enter(&mut state, &mut host, "sketchmove 1,2 l1,l2");
    assert_eq!(host.last().1, json!({"translate": [25.4, 50.8], "entities": ["l1", "l2"]}));
    enter(&mut state, &mut host, "polygon 0,0 2 6");
    assert_eq!(host.last().1, json!({"center": [0.0, 0.0], "radius": 50.8, "sides": 6}));
    // Text goes as typed: the app reads it in the design's unit.
    enter(&mut state, &mut host, "sphere 1 center=1,0,0");
    assert_eq!(host.last().1, json!({"radius": "1", "center": ["1", "0", "0"]}));
}

#[test]
fn what_is_selected_in_the_view_is_taken() {
    let edge = json!({"type": "edge", "body": "Body1", "index": 3, "point": [1, 2, 3]});
    let (mut host, mut state) = (Fake::default(), State::default());
    let view = enter(&mut state, &mut host, "fillet 2");
    assert!(view.prompt.starts_with("Fillet 2 › Select edges in the view, then Enter  ( TangentChain=Yes"), "{}", view.prompt);
    host.selected = vec![edge.clone(), edge];
    enter(&mut state, &mut host, "");
    assert_eq!(host.last(), ("solid.fillet", json!({"radius": "2", "edges": [{"body": "Body1", "index": 3}, {"body": "Body1", "index": 3}]})));
    host.selected = vec![json!({"type": "face", "body": "Body1", "index": 1, "point": [1.0, 2.0, 5.0]})];
    enter(&mut state, &mut host, "shell 1");
    assert_eq!(host.last().1, json!({"thickness": "1", "faces": [[1.0, 2.0, 5.0]], "body": "Body1"}));
    host.selected = ["A", "B", "C"].map(|n| json!({"type": "body", "name": n})).to_vec();
    enter(&mut state, &mut host, "combinecut");
    assert_eq!(host.last(), ("solid.combine", json!({"operation": "cut", "target": "A", "tools": ["B", "C"]})));
    enter(&mut state, &mut host, "delete");
    assert_eq!(host.last(), ("selection.delete", json!({"items": host.selected})));
    // Typed names win over the selection.
    enter(&mut state, &mut host, "combinejoin X Y Z");
    assert_eq!(host.last().1, json!({"operation": "join", "target": "X", "tools": ["Y", "Z"]}));
}

#[test]
fn a_command_that_needs_nothing_runs_at_once() {
    let (mut host, mut state) = (Fake::default(), State::default());
    enter(&mut state, &mut host, "extrudecut");
    assert_eq!(host.last(), ("solid.extrude", json!({"through_all": true, "operation": "cut"})));
    enter(&mut state, &mut host, "clearselection");
    assert_eq!(host.last(), ("select.clear", json!({})));
}

#[test]
fn a_text_takes_the_whole_line_when_it_is_asked_for() {
    let (mut host, mut state) = (Fake::default(), State::default());
    enter(&mut state, &mut host, "text 0,0");
    enter(&mut state, &mut host, "two words");
    enter(&mut state, &mut host, "");
    assert_eq!(host.last().1, json!({"at": ["0", "0"], "text": "two words", "height": "5"}));
    assert_eq!(state.last.as_deref(), Some("Text 0,0 \"two words\" 5"));
}

#[test]
fn a_click_starts_a_command_and_changes_its_options() {
    let (mut host, mut state) = (Fake::default(), State::default());
    state.typed(&mut host, "box 40 2");
    // What was typed is kept.
    let view = click(&mut state, &mut host, "option:operation");
    assert!(view.prompt.starts_with("Box 40 2 Operation=join › Height"), "{}", view.prompt);
    let view = click(&mut state, &mut host, "option:corner");
    assert!(view.prompt.contains("› Corner (x,y)"), "{}", view.prompt);
    let view = enter(&mut state, &mut host, "1,1,1");
    assert!(view.prompt.contains("› Height"), "{}", view.prompt);
    assert!(!view.rows.iter().any(|(id, _)| id == "option:centered"));
    let view = click(&mut state, &mut host, "all");
    assert!(view.rows.iter().any(|(id, _)| id == "option:centered"));
    click(&mut state, &mut host, "option:centered");
    enter(&mut state, &mut host, "3");
    assert_eq!(host.last().1, json!({"length": "40", "width": "2", "height": "3", "operation": "join", "corner": ["1", "1", "1"], "centered": true}));
    state.typed(&mut host, "three");
    let view = click(&mut state, &mut host, "verb:ThreePointCircle");
    assert!(view.prompt.starts_with("ThreePointCircle › P0"), "{}", view.prompt);
    state.cancel(&mut host);
    state.typed(&mut host, "s");
    let view = click(&mut state, &mut host, "verb:Sphere");
    assert!(view.prompt.starts_with("Sphere › Radius"), "{}", view.prompt);
}

#[test]
fn a_failed_command_stays_and_a_line_of_the_log_comes_back() {
    let (mut host, mut state) = (Fake { fail: true, ..Fake::default() }, State::default());
    enter(&mut state, &mut host, "box 1 2 3");
    assert_eq!((state.command.as_deref(), said(&state)), (Some("Box"), "✗ Box 1 2 3: the kernel refused"));
    host.fail = false;
    enter(&mut state, &mut host, "h=4");
    enter(&mut state, &mut host, "");
    assert_eq!(host.last().1["height"], json!("4"));
    let last = state.log.len() - 1;
    assert_eq!(click(&mut state, &mut host, &format!("log:{last}")).field, "Box 1 2 4");
}

#[test]
fn an_unclear_or_unknown_name_stays_in_the_field() {
    let (mut host, mut state) = (Fake::default(), State::default());
    assert_eq!(enter(&mut state, &mut host, "three 1").field, "three 1");
    assert_eq!(enter(&mut state, &mut host, "nonsense").field, "nonsense");
    assert_eq!(said(&state), "✗ Unknown command: nonsense");
    enter(&mut state, &mut host, "?");
    assert_eq!(said(&state), HELP[0]);
}

#[test]
fn the_state_survives_being_stored() {
    let (mut host, mut state) = (Fake::default(), State::default());
    enter(&mut state, &mut host, "sphere 5");
    enter(&mut state, &mut host, "box 40 op=join");
    state.typed(&mut host, "4");
    assert_eq!(State::from_json(&serde_json::from_str(&state.to_json().to_string()).unwrap()), state);
}

#[test]
fn exec_runs_one_line_or_says_what_is_missing() {
    let mut host = Fake::default();
    let reply = exec(&mut host, "box 40 20 5").unwrap();
    assert_eq!((&reply["line"], &reply["command"]), (&json!("Box 40 20 5"), &json!("solid.box")));
    assert_eq!(exec(&mut host, "box 40").unwrap_err(), "Box needs: Width");
    assert!(exec(&mut host, "three").unwrap_err().contains("could be ThreePointArc"));
    // A command without a schema takes any option; a loft's sections are sketches.
    exec(&mut host, "loft Sketch1 Sketch2 ruled=yes").unwrap();
    assert_eq!(host.last().1, json!({"sections": [{"sketch": "Sketch1"}, {"sketch": "Sketch2"}], "ruled": "yes"}));
    exec(&mut host, "planethroughthreepoints 0,0,0 1,0,0 0,1,0").unwrap();
    assert_eq!(host.last().1["b"], json!({"point": [1.0, 0.0, 0.0]}));
}

#[test]
fn odd_text_is_refused_not_a_crash() {
    for line in [
        "é 1",
        "box é=1",
        "box = =",
        "box \"",
        "line @",
        "line [",
        "line ,, @1,1",
        "box  é",
        ";;;",
        "combinejoin , ,",
        "move -",
        "option:é",
        "fillet \"\" \"\"",
        "box ={[(",
    ] {
        let (mut host, mut state) = (Fake::default(), State::default());
        for end in line.char_indices().map(|(i, c)| i + c.len_utf8()) {
            state.typed(&mut host, &line[..end]);
        }
        state.enter(&mut host, false);
        state.enter(&mut host, true);
        state.pick(&mut host, line);
        state.pick_row(&mut host, line);
        state.pick(&mut host, "0");
        let _ = exec(&mut host, line);
    }
}
