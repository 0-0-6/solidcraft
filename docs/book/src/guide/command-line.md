# Command Line

The Command Line runs commands you type. A command is its name, then its inputs, then any options:

```
Box 40 20 5 Operation=join
```

Press **Ctrl+Shift+L** to show it and type in it. It sits in the bottom row beside the History, and
can be dragged to a side, where it is taller and shows what ran before. Its **×** hides it again;
so does **Preferences › Layout › Panels › Command Line**.

The prompt follows the line as you type: what is entered so far, then the next input.

- **All on one line**, or only the name: what you leave out is asked for in turn. The value in `< >`
  is the one you gave last time, and Enter on an empty line takes it.
- **Options** are `Name=value`, anywhere after the command's name. Any case and any start of the name
  or the choice will do: `op=j`.
- **Points** are `x,y` or `x,y,z`; `@dx,dy` goes from the point before. Lengths are in the design's
  unit and can be expressions (`w/2`, or `"w / 2"` in quotes when they hold a space).
- **What is selected in the view is taken.** `Fillet 2` rounds the selected edges, `Shell 1` opens the
  selected faces, `Move 10,0,0` moves the selected bodies, and `Subtract` cuts the other selected
  bodies out of the first. With nothing selected the prompt asks for it.

```
Sketch XY
Rectangle 0,0 40,20
Circle 10,10 3
Finish
Extrude 5
```

| Key | |
|---|---|
| Enter | run the line; on an empty line, take the offered value or run the last command again |
| Tab | complete the name, option or choice |
| ↑ ↓ | choose a suggestion; on an empty line, bring back an earlier line |
| Esc | clear the line, then cancel the command, then leave the field |

Every command can be typed. The usual ones have short names, such as `Box`, `Line`, `Fillet` and
`Union`. Any other goes by its label run together (`ThickenSurface`) or by its id
(`surface.thicken`). Its name alone opens its dialog.
