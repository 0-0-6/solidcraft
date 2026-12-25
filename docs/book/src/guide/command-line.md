# Command Line

The Command Line runs commands you type. A command is its name, then its inputs, then any options:

```
Box 40 20 5 Operation=join
```

Press **Ctrl+Shift+P** to show it and type in it. It sits in the bottom row beside the History, and
can be dragged to a side, where it is taller and shows what ran before. Its **×** hides it again;
so does **Preferences › Layout › Panels › Command Line**.

The prompt follows the line as you type: what is entered so far, then the next input.

- **All on one line**, or only the name: what you leave out is asked for in turn. The value in `< >`
  is the one you gave last time, and Enter on an empty line takes it.
- **Options** are `Name=value`, anywhere after the command's name. Any case and any start of the name
  or the choice will do: `op=j`.
- **Points** are `x,y` or `x,y,z`, or a distance and an angle in degrees, `10<45`. After `@` they go
  from the point before: `@5,0`, `@10<45`. Lengths are in the design's
  unit and can be expressions (`w/2`, or `"w / 2"` in quotes when they hold a space).
- **What is selected in the view is taken.** `Fillet 2` rounds the selected edges, `Shell 1` opens the
  selected faces, `Move 10,0,0` moves the selected bodies, and `CombineCut` cuts the other selected
  bodies out of the first. With nothing selected the prompt asks for it.

```
Sketch XY
Rectangle 0,0 40,20
Circle 10,10 3
Finish
Extrude 5
```

In an open sketch, a shape's name alone starts its drawing tool: `Line`, then click in the view or
type points, in any order. A value finishes what clicks began: `Circle`, a click for the centre, then
`5`. While drawing a line, a length alone draws the next segment that long, toward the pointer. Enter on an empty line ends the tool. Typed points also go to a tool started from the toolbar.

| Key | |
|---|---|
| Enter | run the line; on an empty line, take the offered value or run the last command again |
| Tab | complete the name, option or choice |
| ↑ ↓ | choose a suggestion; on an empty line, ↑ lists the earlier lines, also those of earlier sessions |
| Esc | clear the line, then cancel the command, then leave the field |

Every command can be typed. The usual ones have short names, such as `Box`, `Line`, `Fillet` and
`Extrude`. Any other goes by its label run together (`OffsetSurface`) or by its id
(`surface.offset`). Its name alone opens its dialog.
