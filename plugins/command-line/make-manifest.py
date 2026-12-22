"""Writes command-line/plugin.json; the commands it may run are those of verbs.txt."""
import json, pathlib, sys

root = pathlib.Path(sys.argv[1])
rows = [line.split(" |") for line in (root / "verbs.txt").read_text().splitlines() if line.strip() and not line.startswith("#")]
commands = ["engine.describe", "selection.get"] + list(dict.fromkeys(row[1].strip() for row in rows))
assert len(commands) <= 128, "a plugin may list at most 128 commands"
event = {"type": "object", "additionalProperties": True, "properties": {}}
manifest = {
    "id": "command-line",
    "name": "Command Line",
    "version": "0.2.0",
    "description": "Type commands by name with their inputs and options: Box 40 20 5 Operation=join.",
    "capabilities": ["commands@0.2", "ui@0.1", "user-storage@0.1"],
    "runtime": {
        "module": "command-line.wasm",
        "commands": commands,
        "entries": [
            {"name": "open", "effect": "edit", "input_schema": {"type": "object", "properties": {}},
             "slots": [{"kind": "ribbon", "name": "Model"}]},
            {"name": "exec", "effect": "edit", "input_schema": {"type": "object", "required": ["line"], "properties": {
                "line": {"type": "string", "title": "Command line", "default": "?"}}}},
            {"name": "type", "effect": "edit", "input_schema": event},
            {"name": "enter", "effect": "edit", "input_schema": event},
            {"name": "run", "effect": "edit", "input_schema": event},
            {"name": "cancel", "effect": "edit", "input_schema": event},
            {"name": "pick", "effect": "edit", "input_schema": event},
        ],
        "ui": {
            "ui_version": 1,
            "panels": [{
                "id": "cli", "title": "Command Line", "zones": ["bottom", "right"], "default_height": 340,
                "layout": {"root": 0, "nodes": [
                    {"widget": {"group": [1, 2, 3]}},
                    {"widget": {"form": {"bind": "/cli", "fields": [
                        {"key": "prompt", "label": "Prompt", "kind": "text", "choices": [], "on_change": None},
                        {"key": "line", "label": "Command", "kind": "text", "choices": [], "on_change": "type"},
                    ]}}},
                    {"widget": {"toolbar": [
                        {"label": "Enter", "icon": None, "entry": "enter"},
                        {"label": "Run now", "icon": None, "entry": "run"},
                        {"label": "Cancel", "icon": None, "entry": "cancel"},
                    ]}},
                    {"widget": {"item-list": {"bind": "/out", "on_select": "pick"}}},
                ]},
            }],
            "workspaces": [],
        },
        "limits": {"fuel": 2000000000, "memory_mib": 32, "deadline_ms": 5000},
    },
}
(root / "command-line" / "plugin.json").write_text(json.dumps(manifest, indent=2) + "\n")
