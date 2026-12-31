# Luxe Glass

The official look of Luxe OS. Everything new follows this document. The owner's two
reference pictures (desktop and Start menu) decide in case of doubt.

Dark, polished glass in front of a black and purple wallpaper. Familiar like a
Windows desktop, calm, precise and light.

## Where it lives

| What | Where |
|---|---|
| Corners, distances, text sizes, times, kinds of glass | `ui/src/design.rs` |
| Colours of controls | `ui/src/theme.rs` |
| Palette | `graphics/src/color.rs` |
| Glass and blur | `graphics/src/glass.rs` |
| Buttons, fields, switches, sliders, choices, lists, graphs | `ui/src/interface.rs` |
| Menus, dialogs and buttons for programs that draw themselves | `userspace/programs/src/toolkit.rs` |
| Taskbar, Start menu, menus, window frames | `userspace/programs/src/bin/desktop/` |
| Icons | `assets/icons/source/*.svg`, drawn to `assets/icons/*.png` |
| Wallpaper | `assets/wallpapers/ribbons.png` |

Never put a colour, corner or time of your own into a program. Add it to
`design.rs` if it is missing.

## Colours

| Name | Value | Use |
|---|---|---|
| Midnight Black | `#09090B` | Contents of windows |
| Background Black | `#050507` | Behind everything, text shadows |
| Graphite | `#18181B` | Cards and side bars |
| Dark Surface | `#202027` | Raised areas |
| Primary Purple | `#8B5CF6` | Active controls |
| Soft Lavender | `#A78BFA` | Focus, cursor |
| Light Lavender | `#C4B5FD` | Edge of the active window |
| Accent Pink | `#EC4899` | Only tiny details, such as the mark for news |
| Platinum White | `#FAFAFA` | Text |
| Secondary Text | `#A1A1AA` | Explanations |
| Disabled Text | `#71717A` | What cannot be used |

Purple marks what is active, chosen or focused. It never decorates.

## Glass

A blurred copy of what is behind, slightly more colourful, under a dark tint, with
light from above and a thin bright edge.

| Kind | Tint `#151126` | Edge at the top | Inner light |
|---|---|---|---|
| Panel (taskbar, Start menu, status) | 54% | 67% | 12% |
| Menu, tooltip | 70% | 51% | 7% |
| Title bar, active | 59% | from the window | 7% |
| Title bar, inactive | 80% | from the window | 2% |

- The blur has a radius of 28 pixels. The edge is one pixel wide, a little
  lavender, and loses a third of its light towards the bottom.
- Title bars always show the wallpaper, never the windows behind them. That keeps
  moving windows quick.
- Contents of windows are solid, so that text stays easy to read.

Three levels of quality: **Performance** has solid surfaces, small shadows and no
movement. **Balanced** shows only the wallpaper through glass. **Quality** also
shows windows.

## Corners and distances

| Thing | Corner |
|---|---|
| Controls | 8 |
| Cards | 12 |
| Menus | 16 |
| Windows | 18 |
| Start menu | 40 |
| Taskbar | half of its height |

Distances are 8, 12, 20 and 32 pixels. The desktop is designed for 1920 × 1080 and
shrinks or grows with the height of the screen, between 74% and 120%, times the
scale of the screen. Text never gets smaller than 13 pixels there.

| At 1920 × 1080 | |
|---|---|
| Taskbar | 76 high, 16 from every side, icons of 48 |
| Start menu | 600 × 690, four columns, icons of 58 |
| Desktop icons | 74 on a grid of 126 × 138 |

## Text

Inter for everything, Geist Mono for the terminal. Both are under the SIL Open Font
License. Kerning is on, and letters can start on a quarter of a pixel.

| Use | Weight |
|---|---|
| Large clock | Inter Display, between Extra Light and Light |
| Headings | SemiBold |
| Buttons, window titles, names on the desktop | Medium |
| Everything else | Regular |

Write short and plain sentences. No exclamation marks, no emoji.

## Movement

| What | Time |
|---|---|
| Start menu and status open / close | 200 / 150 ms |
| Window opens / closes | 180 / 140 ms |
| Window hides | 200 ms |
| Menu opens | 120 ms |

Things appear from 97% of their size, 10 pixels lower and transparent, fast at
first and slow at the end. Nothing bounces. Every movement can be turned off, and
nothing is drawn while nothing moves.

## Icons

Glass-like shapes on a square of 256, light from above, a bright edge at the top and
a soft shadow below. Program icons are rounded squares, except for things with a
known shape: folder, gear, bin, computer. Icons for actions are white lines with
round ends.

To change one, edit the SVG file and run
`rsvg-convert -w 192 -h 192 source/NAME.svg -o NAME.png` in `assets/icons`. The
logo comes from the owner's artwork. Do not redraw it.

## Honesty

Only show what works. No icons for programs that do not exist. The taskbar shows
the real state of the network, the sound and the battery. Without a battery, there is no
icon for one.

Packages bring their own `icon.png`, made the same way from `icon.svg`. Programs without
an icon show the box, `package`.

## Parts of a window

| Part | Rule |
|---|---|
| Bar with actions | 50 high, Graphite, a line below. Text buttons left, icons right |
| Button | 34 high. One purple button at most, for what finishes the work |
| List | Rows of 38, or 44 with an icon. The chosen one is purple |
| Pages | A list on the left, 160 to 178 wide, or a choice at the top if there are three |
| Line at the bottom | 30 to 34 high, small and quiet: what is there, or what has just happened |
| Menu | Opens at the mouse, rows of 34, thin lines between groups |
| Dialog | 400 wide, in the middle, the rest darker. The question is the title, the first button at the right is what Enter does, Escape cancels |
| Graph | Newest value at the right, a line of 2 pixels, quarters as thin lines |

Prefer a line at the bottom to a dialog. Ask only before something is lost.

## Still missing

Dropdown lists, and fading of controls under the mouse. Add them here and in
`design.rs` when the first program needs them.
