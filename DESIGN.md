# telltop design

A tool for daily use. The screen has one job: say what weighs on the machine in words, within five seconds.

## Principles

- **Words first.** Name and explanation lead each row. PIDs and command lines live in the detail.
- **Two channels.** Weight is a word and a bar length. Colour only repeats it. The screen must read the same in one colour.
- **Calm.** Rows do not jump: CPU is averaged over 5 s and the order holds while the user is moving.
- **The terminal's own colours.** Text uses the default foreground and dim, with no painted background, so light and dark
  themes both work.

## Colour

CPU, memory and disk have a colour each, for their graph, meters and border. Within a card there are four flat steps from
little to full, with a jump between them that is meant to show, as in btop.

- **Lighter is more.** Each step is at least 9 points of lightness (CIE L*) away from the one before, also as seen with
  the common forms of colour blindness. A test checks it. Hue never carries a meaning on its own.
- The first step is too faint to read, so numbers start at the second.
- Titles and text use the terminal's own colours. Keys are blue. Dialogs have the colour of the keys as their border.
- With 16 colours the steps are the terminal's own. `NO_COLOR` turns colour off: heights, lengths and words remain, and
  the empty part of a meter becomes `·`.

## Graphs

- Braille dots, newest on the right. A row has one colour, by its height.
- A graph one row high (a thread, a program) has one colour per column instead, by its value.
- Disk reads grow up and writes grow down from the line that says how fast they are.
- The graph of a program is full at 15% of the machine, where its weight becomes high.

## Layout

- Cards on top: CPU, memory, disk. A history graph takes whatever height is left, so no card has a hole.
- Apps below, full width. From 150 columns on, the detail of the selected program sits beside the list.
- Numbers are right-aligned. Units stay with the number, because memory mixes MB and GB.
- Under 60x16 the screen says which size it needs.
