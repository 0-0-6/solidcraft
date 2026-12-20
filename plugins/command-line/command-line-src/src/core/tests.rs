use super::*;

/// The app, for tests: a few schemas, and a record of what was run.
#[derive(Default)]
struct Fake {
    ran: Vec<(String, Value)>,
    fail: bool,
}

impl Host for Fake {
    fn describe(&mut self, command: &str) -> Result<Value, String> {
        Ok(match command {
            "solid.box" => json!({"label": "Box", "params": "", "input": {"type": "object",
                "required": ["length", "width", "height"],
                "properties": {
                    "centered": {"type": "boolean", "default": false},
                    "corner": {"type": "array", "description": "The minimum corner.\nDefault: the origin. More."},
                    "face": {"description": "Refused: it belongs inside `plane`."},
                    "height": {"type": "number"},
                    "length": {"type": "number", "description": "Size along\nX. More text."},
                    "name": {"type": ["string", "null"]},
                    "operation": {"$ref": "#/$defs/Op", "default": "new"},
                    "width": {"type": "number"}
                },
                "$defs": {"Op": {"oneOf": [{"const": "new"}, {"const": "join"}, {"enum": ["cut"]}]}}}}),
            "select.clear" => json!({"label": "Clear Selection", "params": "", "input": {"type": "object", "properties": {}}}),
            "solid.sphere" => json!({"label": "Sphere", "params": "", "input": {"type": "object",
                "properties": {"radius": {"type": "number", "default": 10}, "center": {"type": "array"}}}}),
            _ => json!({"label": command, "params": "anything", "input": null}),
        })
    }

    fn run(&mut self, command: &str, args: &Value) -> Result<Value, String> {
        if self.fail {
            return Err("the kernel refused".into());
        }
        self.ran.push((command.to_string(), args.clone()));
        Ok(json!({"feature": 1}))
    }
}

#[test]
fn a_schema_gives_its_parameters_in_order_with_types_defaults_and_choices() {
    let info = info(&Fake::default().describe("solid.box").unwrap());
    let names: Vec<&str> = info.params.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["length", "width", "height", "centered", "corner", "name", "operation"]);
    assert!(info.params[0].required && !info.params[3].required);
    assert_eq!(info.params[0].about, "Size along X.");
    assert_eq!(info.params[4].usual, "the origin");
    assert_eq!(info.params[5].types, ["string"]);
    assert_eq!(info.params[6].choices, ["new", "join", "cut"]);
    assert_eq!(info.params[6].default, Some(json!("new")));
    assert!(!info.params[6].required);
}

#[test]
fn a_name_finds_its_command() {
    assert_eq!(find("solid.box"), Found::One("solid.box"));
    assert_eq!(find("box"), Found::One("solid.box"));
    assert_eq!(find("Sphere"), Found::One("solid.sphere"));
    assert!(matches!(find("solid."), Found::Many(hits) if hits.len() > 10));
    assert_eq!(find("nonsense"), Found::None);
}

#[test]
fn a_line_splits_at_spaces_outside_quotes_and_brackets() {
    assert_eq!(tokens(r#"solid.box 40 name="my box" at=[1, 2, 3]"#), ["solid.box", "40", r#"name="my box""#, "at=[1, 2, 3]"]);
}

#[test]
fn a_typed_value_follows_the_parameters_type() {
    let t = |types: &[&str]| types.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(value(&t(&["number"]), "40"), json!(40));
    assert_eq!(value(&t(&["number"]), "40 mm"), json!("40 mm"));
    assert_eq!(value(&t(&["string"]), "40"), json!("40"));
    assert_eq!(value(&t(&["boolean"]), "yes"), json!(true));
    assert_eq!(value(&t(&["array"]), "1,2,3"), json!([1, 2, 3]));
    assert_eq!(value(&t(&["array"]), "[1, 2]"), json!([1, 2]));
    assert_eq!(value(&[], "\"a b\""), json!("a b"));
    assert_eq!(value(&[], "true"), json!(true));
}

#[test]
fn values_are_asked_for_in_turn_and_the_last_one_runs_the_command() {
    let (mut host, mut state) = (Fake::default(), State::default());
    state.line = "box".into();
    let view = state.enter(&mut host, false);
    assert_eq!(view.prompt, "solid.box › length (number):");
    assert_eq!(view.field, "");
    assert!(view.rows[0].1.starts_with("▸ length (needed)"), "{:?}", view.rows[0]);
    for (typed, next) in [("40", "width"), ("centered=yes", "width"), ("20", "height")] {
        state.line = typed.into();
        let view = state.enter(&mut host, false);
        assert!(view.prompt.starts_with(&format!("solid.box › {next}")), "{typed}: {}", view.prompt);
        assert!(host.ran.is_empty());
    }
    state.line = "5".into();
    let view = state.enter(&mut host, false);
    assert_eq!(host.ran, [("solid.box".to_string(), json!({"length": 40, "centered": true, "width": 20, "height": 5}))]);
    assert_eq!(view.prompt, "Command (help for help):");
    assert!(view.rows[0].1.starts_with("✓ solid.box length=40 centered=true width=20 height=5"), "{:?}", view.rows[0]);
    assert_eq!(state.command, None);
}

#[test]
fn a_command_with_only_options_waits_for_an_empty_line() {
    let (mut host, mut state) = (Fake::default(), State::default());
    state.line = "sphere".into();
    let view = state.enter(&mut host, false);
    assert_eq!(view.prompt, "solid.sphere › empty line to run, or option=value:");
    assert!(view.rows[0].1.contains("radius = 10 (default)"), "{:?}", view.rows[0]);
    state.line = "rad=25".into();
    state.enter(&mut host, false);
    assert!(host.ran.is_empty());
    // A click on a parameter asks for that one; a bare value then goes to it.
    let view = state.pick(&mut host, "param:center");
    assert_eq!(view.prompt, "solid.sphere › center (array):");
    state.line = "1 2 3".into();
    state.enter(&mut host, false);
    state.enter(&mut host, false);
    assert_eq!(host.ran, [("solid.sphere".to_string(), json!({"radius": 25, "center": [1, 2, 3]}))]);
}

#[test]
fn one_line_runs_at_once_and_a_command_without_parameters_too() {
    let (mut host, mut state) = (Fake::default(), State::default());
    state.line = "solid.box 40 20 height=5 op=join".into();
    state.enter(&mut host, false);
    state.line = "select.clear".into();
    state.enter(&mut host, false);
    assert_eq!(host.ran[0], ("solid.box".to_string(), json!({"length": 40, "width": 20, "height": 5, "operation": "join"})));
    assert_eq!(host.ran[1], ("select.clear".to_string(), json!({})));
}

#[test]
fn a_semicolon_enters_without_leaving_the_field() {
    let (mut host, mut state) = (Fake::default(), State::default());
    let mut typed = String::new();
    for c in "box;40;20;".chars() {
        typed.push(c);
        state.typed(&mut host, &typed);
    }
    assert_eq!(state.command.as_deref(), Some("solid.box"));
    assert!(host.ran.is_empty());
    typed.push('5');
    let view = state.typed(&mut host, &typed);
    assert_eq!((view.field.as_str(), state.line.as_str()), ("box;40;20;5", "5"));
    typed.push(';');
    state.typed(&mut host, &typed);
    assert_eq!(host.ran.len(), 1);
    // The field was left and is empty again: what is typed now is a new line.
    state.typed(&mut host, "s");
    assert_eq!((state.consumed.as_str(), state.line.as_str()), ("", "s"));
}

#[test]
fn typing_lists_the_matches_then_the_commands_parameters() {
    let (mut host, mut state) = (Fake::default(), State::default());
    let view = state.typed(&mut host, "solid.s");
    assert!(view.rows.iter().any(|(id, _)| id == "solid.sphere") && view.rows.iter().all(|(id, _)| id.starts_with("solid.")), "{:?}", view.rows);
    let view = state.typed(&mut host, "solid.sphere radius=3");
    assert_eq!(view.rows[0], ("solid.sphere".to_string(), "solid.sphere — Sphere".to_string()));
    assert!(view.rows[1].1.starts_with("✓ radius = 3"), "{:?}", view.rows[1]);
    // A click on a match starts it.
    let view = state.pick(&mut host, "solid.sphere");
    assert_eq!((state.command.as_deref(), view.field.as_str()), (Some("solid.sphere"), ""));
}

#[test]
fn run_now_needs_what_has_no_default_and_cancel_drops_the_command() {
    let (mut host, mut state) = (Fake::default(), State::default());
    state.line = "box".into();
    state.enter(&mut host, true);
    assert!(host.ran.is_empty());
    assert_eq!(state.log.last().unwrap().0, "✗ length is needed first");
    state.cancel(&mut host);
    assert_eq!((state.command.clone(), state.log.last().unwrap().0.as_str()), (None, "solid.box cancelled"));
    state.line = "sphere".into();
    state.enter(&mut host, true);
    assert_eq!(host.ran, [("solid.sphere".to_string(), json!({}))]);
}

#[test]
fn a_failed_command_stays_to_be_put_right_and_a_log_line_brings_a_command_back() {
    let (mut host, mut state) = (Fake { fail: true, ..Fake::default() }, State::default());
    state.line = "solid.box 1 2 3".into();
    state.enter(&mut host, false);
    assert_eq!(state.command.as_deref(), Some("solid.box"));
    assert!(state.log.last().unwrap().0.contains("the kernel refused"));
    host.fail = false;
    state.enter(&mut host, false);
    assert_eq!((host.ran.len(), state.command.clone()), (1, None));
    let last = state.log.len() - 1;
    let view = state.pick(&mut host, &format!("log:{last}"));
    assert_eq!(view.field, "solid.box length=1 width=2 height=3");
}

#[test]
fn an_unclear_name_stays_in_the_field() {
    let (mut host, mut state) = (Fake::default(), State::default());
    state.line = "solid.".into();
    let view = state.enter(&mut host, false);
    assert_eq!((view.field.as_str(), state.command.clone()), ("solid.", None));
}

#[test]
fn the_state_survives_being_stored() {
    let (mut host, mut state) = (Fake::default(), State::default());
    state.line = "box".into();
    state.enter(&mut host, false);
    state.typed(&mut host, "4");
    assert_eq!(State::from_json(&serde_json::from_str(&state.to_json().to_string()).unwrap()), state);
}

#[test]
fn exec_runs_one_line_or_says_what_is_missing() {
    let mut host = Fake::default();
    let reply = exec(&mut host, "box 40 20 5").unwrap();
    assert_eq!(reply["args"], json!({"length": 40, "width": 20, "height": 5}));
    assert_eq!(exec(&mut host, "box 40").unwrap_err(), "solid.box needs width");
    assert!(exec(&mut host, "solid.").unwrap_err().contains("matches"));
    // A command without a schema takes any name=value.
    exec(&mut host, "timeline.edit index=2 depth=5").unwrap();
    assert_eq!(host.ran.last().unwrap(), &("timeline.edit".to_string(), json!({"index": 2, "depth": 5})));
}
