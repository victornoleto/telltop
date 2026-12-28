# telltop design

A tool for daily use. The screen has one job: say what weighs on the machine in words, within five seconds.

## Principles

- **Words first.** Name and explanation lead each row. PIDs and command lines live in the detail.
- **Two channels.** Weight is a word and a bar length. Colour only repeats it. The screen must read the same in one colour.
- **Calm.** Rows do not jump: CPU is averaged over 5 s and the order holds while the user is moving.
- **The terminal's own colours.** Text uses the default foreground and dim, with no painted background, so light and dark
  themes both work.

## Colour

Blue to amber, which stays apart in the common forms of colour blindness. Never red against green.

| Role | Truecolor | 16 colours |
| --- | --- | --- |
| Accent, low | `#6C9BD2` | cyan |
| Medium | `#D9A441` | yellow |
| High | `#F2C94C`, bold | yellow, bold |
| Secondary text | default, dim | default, dim |

`NO_COLOR` turns colour off.

## Layout

- Cards on top: CPU, memory, disk. A history graph takes whatever height is left, so no card has a hole.
- Apps below, full width. From 150 columns on, the detail of the selected program sits beside the list.
- Numbers are right-aligned. Units stay with the number, because memory mixes MB and GB.
- Under 60x16 the screen says which size it needs.
