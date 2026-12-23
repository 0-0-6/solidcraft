# Command Line for SolidCraft

A plugin that adds a docked **Command Line** panel. A command is its name, then its inputs, then
any options:

```
Box 40 20 5 Operation=join
```

It is a separate work that talks to SolidCraft only through its plugin interface. It is not part
of SolidCraft and is not endorsed by its maintainers.

## Using it

Open the panel with **Plugins › Command Line › open** (or its button in the Model tab's Plugins
group). It docks at the bottom. The Prompt line follows what you type: what is entered so far, the
next input, and the options with their present values:

```
Box 40 20 › Height <5>  ( Operation=new  Corner  Center  BodyName ):
```

- **All on one line**, or only the name: what you leave out is asked for in turn. The value in
  `< >` is what you gave last time; an empty Enter takes it.
- **Options** are `Name=value`, anywhere after the command's name. Any case and any start of the
  name or choice will do: `op=j`. Or click an option in the list: a choice moves to its next
  value, anything else is asked for. `All … options` lists the ones that are seldom needed.
- **Enter** while typing is **two spaces** or `;`, so commands can follow each other without
  leaving the field: `Box 40 20 5  Sphere 8 center=20,10,5  `. Or press the Enter button: Tab,
  then Enter, then Shift+Tab to go back to the field.
- **Enter with nothing typed** does the last command again. **Run now** takes every value that is
  offered. **Cancel** drops the command.
- **Points** are `x,y` or `x,y,z`; `@dx,dy` goes from the point before. Lengths can be expressions
  (`"w / 2"`, in quotes when they hold a space) and are in the design's unit.
- **Picking**: `Fillet 2` rounds the edges selected in the view, `Shell 1` opens the selected
  faces, `Move 10,0,0` moves the selected bodies, `CombineCut` cuts the other selected bodies out
  of the first. With nothing selected the prompt asks you to select. Names and points work too:
  `CombineJoin Body1 Body2`.
- Click a line of the log to bring that command back. `?` shows this in short.

```
Sketch XY
Rectangle 0,0 40,20
Circle 10,10 3
Finish
Extrude 5
```

[`verbs.txt`](verbs.txt) is the list of commands, with their other names, inputs and options. A
SolidCraft id such as `solid.box` works as a name too.

Programs and agents can run one line with the `command-line.exec` command: `{"line": "Box 40 20 5"}`.

## Changing the commands

Edit `verbs.txt`: its first lines explain the columns. Then run `./build.sh`. SolidCraft lets a
plugin use at most 128 of its commands (it has about 900).

## What it cannot do

These are limits of what SolidCraft lets a plugin do, not choices:

- **No Enter key in the field.** A plugin only learns that a text field changed. The Enter key just
  leaves the field, and what you type next goes to the app's own shortcuts: use two spaces.
- **No typing without clicking the field first**, and no picking of points in the view.
- **No live preview.** A command runs once its values are in.
- **A command that fails ends the run.** SolidCraft shows the reason in a message, and the line
  stays in the field: put it right and enter it again, or Cancel.
- **One undo step per run.**

## Building

Needs Rust with the `wasm32-unknown-unknown` target and `wasm-tools` (or the `wrap` helper here).

```sh
./build.sh
solidcraft-cli plugin check command-line
solidcraft-cli plugin test command-line --require-cases
```

`command-line-src/wit/plugin.wit` is a copy of SolidCraft's `crates/craft-plugin/wit/plugin.wit`
(MIT OR Apache-2.0); copy it again when you target a newer SolidCraft.

Install `command-line.zip` in SolidCraft under **Preferences › Plugins › Install plugin…**.
