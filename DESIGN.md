# telltop design

A tool for daily use. The screen has one job: say what weighs on the machine in words, within five seconds.

## Principles

- **Words first.** Name and explanation lead each row, and a problem is written out on the card it is about. PIDs and
  command lines live in the detail.
- **Two channels.** Weight is a word and a bar length. The picked item has an arrow. Colour only repeats it: the screen
  must read the same in one colour.
- **Calm.** Rows do not jump: CPU is averaged over 5 s and the order holds while the user is moving. A time on a row is in
  whole hours or days, so that it rests too.
- **Only what says something.** Who opened a program shows for what the user typed in a terminal. A menu entry is always
  opened by the desktop and a service by systemd, so there it is left out.
- **No name rather than a wrong one.** Who reads a name may close that program. When nobody can tell who uses the network,
  a disk or the graphics card, the speed shows and the name does not.
- **Short words.** Every text has an English, a Portuguese and a Spanish version, and each has to fit 60 columns.

## Colour

CPU, memory and disk have a colour each, for their graph, meters and border. The graphics card has the colour of the CPU,
because both compute. The network is a guest on the border of the disk.

Within a card there are four flat steps from little to full, with a jump between them that is meant to show, as in btop.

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

- Cards on top: CPU, graphics card, memory, disk and network. All of them read the same way: the title is the name and how
  hot it is, and each percentage ends its own meter. A title has no other number, because one without a meter would be read
  with the meter below it.
- The graph takes whatever height is left, so no card has a hole. It is the first meter over time. The disk is the
  exception: its meters say how full it is, and its graph how fast, with the number in the middle.
- The graphics card needs 110 columns for a card of its own. With less, it is a guest in two places: a meter below the one
  of the CPU and one below the swap. On a machine without one neither shows.
- A problem is a few words on the lower border of its card, as in `Low on memory`, and the whole border lights up. There is
  one at a time, the worst first: memory, disk, CPU, heat. A full swap or a busy CPU is not a problem while no program waits
  for it, and heat is one when it slows the CPU down for a quarter of the time. After the problem comes the program that
  uses the most.
- Without a problem, a card names who keeps it busy. Busy is a quarter of the CPU or of the graphics card, 10 MB/s of a
  disk and 1 MB/s of the network. A program is named when it is at least half of that.
- How hot something is has the colour of its place between 30 and 100 °C.
- How many GB of memory there are is on the right of its lower border, in the room that a problem and a name leave.
- The battery shows while the machine runs on it, on the right of the lower border of the CPU, and stands out from 15%
  down. Nobody can tell the time left to the minute, so it is in steps of 10, or of 5 in the last hour.
- Nothing on a card is cut. What has no room is left out whole: decimals first, then the name, the problem never. The
  battery gives way only to a problem, its time first. With more threads than places, neighbours share a bar, and the
  busiest of them shows.
- Apps below, full width. From 150 columns on, the detail of the selected program sits beside the list.
- With the detail beside it, the list has 34 columns for an explanation. After it, dimmed, comes one remark, the first of
  these that holds: `unused for 5h`, `43% in swap`, or the part or folder with at least 40% of the memory.
- In a narrow list a remark shows only where the explanation stays whole. The exception is `unused for 5h`, which may cut
  it to 12 columns, because it alone decides what to do with the program.
- Unused is said only of a program that waits for keys in a terminal, after an hour in which nothing was typed, shown or
  computed there. A server, a tunnel or a window that was started in a terminal may be in use without any of that.
- A filter that starts with `:` is about ports. The port then leads the row and is never cut.
- Programs under 10 MB and 0.5% of CPU share the last row, so that every other row is worth reading. `Enter` shows and
  hides them, and the filter always finds them. One that keeps something else busy has a row of its own. With the lightest
  first, their row is the first.
- Every column sorts the list, with a click on its name: numbers from the most, texts from A to Z, and a second click turns
  it around. An arrow says by which and which way.
- The weight of a program is memory and CPU. What else it uses is one line in its detail, without what would read as zero.
- Numbers are right-aligned. Units stay with the number, because memory mixes MB and GB.
- News, such as what was just closed, stands on the upper border of the list for 6 seconds. It may take the place of how
  many programs there are, and what still has no room is left out by whole sentences.
- Under 60x16 the screen says which size it needs.

## Dialogs, menu and options

- `Esc` always goes one step back. On the list there is nothing behind, so it opens the menu.
- A dialog fades the screen instead of hiding it: every colour moves most of the way to the background. The 16 colours of
  a terminal cannot be mixed, so there everything takes the one of the border.
- The text of a dialog has three columns and a row around it, or what the screen can spare.
- The picked item of the menu has double lines and an arrow.
- The options sit below the cards, which do not fade, because they already show the theme. A change shows at once.
- `Enter` saves and closes. `Esc` brings back what there was.
- A key that belongs to one option stands on its row, as in `u look now`, and works on every row.
- A new version asks in front of the list, once for each version. It does so only while the user has not touched
  anything, and is a line on the border otherwise. It does not listen for half a second, because a key that is already on
  its way was meant for the list.
