# Command Line for SolidCraft

A plugin that adds a docked **Command Line** panel: type a command's name, see its parameters
and their defaults, enter the values one at a time or on one line, and run it.

It is a separate work that talks to SolidCraft only through its plugin interface. It is not part
of SolidCraft and is not endorsed by its maintainers.

## Using it

Open the panel with **Plugins › Command Line › open** (or its button in the Model tab's Plugins
group). It docks at the bottom.

- **Type a name, or part of one.** `box` finds `solid.box`. While you type, the list shows the
  matching commands, then the command's parameters with their types and defaults. Click a match
  to start it.
- **Enter** starts the command. Each value it needs is asked for in turn, in the Prompt line.
- **`name=value`** sets any option at any time (`centered=yes`). A parameter can be named by the
  start of its name. Click a parameter in the list to set that one next.
- **An empty line** runs the command with the defaults that are left. **Run now** does the same
  at any point. **Cancel** drops the command.
- **One line** also works: `solid.box length=40 width=20 height=5`, or bare values in order:
  `solid.box 40 20 5`.
- **`;` enters a line without leaving the field**, since the panel cannot see the Enter key:
  `box;40;20;5;`.
- Click a ✓ line in the log to bring that command back into the field. `help` lists this.

Programs and agents can run one line with the `command-line.exec` command: `{"line": "box 40 20 5"}`.

## What it cannot do

These are limits of what SolidCraft lets a plugin do, not choices:

- **No Enter key, no typing without clicking the field.** A plugin only learns that a text field
  changed. Use the Enter button, or `;`.
- **At most 128 commands.** A plugin must list each command it runs. `commands.txt` holds the
  list; edit it, run `make-manifest.py`, and build again. SolidCraft has about 900 commands.
- **No live preview and no picking in the viewport.** A command runs once its values are in.
  Geometry is named by text, as in a script.
- **A command that fails ends the run.** SolidCraft shows the reason in its status bar and
  discards everything that run did, the panel's own note about it included. The command stays as
  it was before the last line: put the value right and enter it again, or Cancel.
- **One undo step per run.**

## Building

Needs Rust with the `wasm32-unknown-unknown` target and `wasm-tools` (or the `wrap` helper here).

```sh
python3 make-manifest.py .
cd command-line-src && cargo test && cargo build --release --target wasm32-unknown-unknown && cd ..
wasm-tools component new command-line-src/target/wasm32-unknown-unknown/release/command_line_src.wasm -o command-line/command-line.wasm
solidcraft-cli plugin check command-line
solidcraft-cli plugin test command-line --require-cases
cd command-line && zip -r ../command-line.zip plugin.json command-line.wasm && cd ..
```

`command-line-src/wit/plugin.wit` is a copy of SolidCraft's `crates/craft-plugin/wit/plugin.wit`
(MIT OR Apache-2.0); copy it again when you target a newer SolidCraft.

Install `command-line.zip` in SolidCraft under **Preferences › Plugins › Install plugin…**.
