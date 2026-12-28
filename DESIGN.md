# telltop design

A tool for daily use. The screen has one job: say what weighs on the machine in words, within five seconds.

## Principles

- **Words first.** Name and explanation lead each row. PIDs and command lines live in the detail.
- **Two channels.** Weight is a word and a bar length. The picked item has an arrow. Colour only repeats it: the screen
  must read the same in one colour.
- **Calm.** Rows do not jump: CPU is averaged over 5 s and the order holds while the user is moving.
- **Short words.** Every text has an English, a Portuguese and a Spanish version, and each has to fit 60 columns.

## Colour

CPU, memory and disk have a colour each, for their graph, meters and border. Within a card there are four flat steps from
little to full, with a jump between them that is meant to show, as in btop.

- **More stands out more.** Each step is at least 9 points of lightness (CIE L*) further from the background than the one
  before, also as seen with the common forms of colour blindness. A test checks it for every theme. Hue never carries a
  meaning on its own.
- The first step is too faint to read, so numbers start at the second.
- Text has a contrast of 7 to 1 with the background, muted text and keys 4.5, numbers 3. A test checks it too.
- Keys and dialogs share one colour.

## Themes

- Seven themes paint the background. `paper` is the light one, where more is darker.
- `terminal` uses the 16 colours and the background of the terminal. It is also what every theme becomes when the terminal
  does not announce exact colours in `COLORTERM`.
- `NO_COLOR` turns colour off: heights, lengths and words remain, and the empty part of a meter becomes `·`.

A new theme is one more entry in `src/ui/theme.rs`. The tests say if a step is too close to the next.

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

## Menu and options

- `Esc` always goes one step back. On the list there is nothing behind, so it opens the menu.
- The menu fades the screen instead of hiding it. The picked item has double lines and an arrow.
- The options sit below the cards, because the cards already show the theme. A change shows at once.
- `Enter` saves and closes. `Esc` brings back what there was.
