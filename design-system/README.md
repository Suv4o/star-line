# Design system

The colours, gradients and type for Star Line's interface. [tokens.css](tokens.css) holds them for code, under the names in the tables below.

## Colours

| Name | Token | Hex |
|---|---|---|
| Primary | `primary` | `#ee5f53` |
| Primary Light | `primary-light` | `#f1918b` |
| Inline Blue | `inline-blue` | `#295a92` |
| Secondary | `secondary` | `#173353` |
| Secondary Light | `secondary-light` | `#37506e` |
| Green Light | `green-light` | `#00dd82` |
| Green Blue | `green-blue` | `#bfd9db` |
| Green | `green` | `#40979d` |
| Beige | `beige` | `#d8d7c1` |
| Beige Light | `beige-light` | `#efe8df` |
| Beige Gray | `beige-gray` | `#9b9b9b` |
| Gray | `gray` | `#6d6e71` |
| Gray Secondary | `gray-secondary` | `#74869b` |

## Colour roles

| Role | Token | Hex | Why |
|---|---|---|---|
| Main button, with a white label | `primary-strong` | `#d2453c` | White on `primary` has a contrast of only 3.28:1. On this deeper coral it is 4.51:1, above the 4.5:1 that WCAG asks for |
| Around the picture | `surround` | `#1f1f1f` | A neutral dark grey, so it doesn't tint how the picture looks |
| Around the picture, for judging brightness | `surround-assess` | `#777777` | Mid grey with a thin white frame, switched with one key |

These are provisional until 0.1 is released:

| Role | Token | Hex |
|---|---|---|
| Main button under the mouse | `primary-stronger` | `#c1342d` |
| Darkest part of the welcome screen | `secondary-dark` | `#0f2540` |
| Bars and messages next to the picture | `bar` | `#242424` |
| Pressed buttons and the empty part of a progress bar | `raised` | `#393939` |
| Edges of buttons | `edge` | `#777777` |
| Text | `text` | `#e8e8e8` |
| Less important text | `text-soft` | `#ababab` |

`primary` stays the brand colour. Next to the picture, use neutral greys; navy and beige are for screens without one, such as the welcome screen.

## Gradients

| Token | CSS |
|---|---|
| `gradient-primary` | `linear-gradient(90deg, #f1918b, #ee5f53)` |
| `gradient-secondary` | `linear-gradient(90deg, #37506e, #173353)` |
| `gradient-primary-reverse` | `linear-gradient(90deg, #ee5f53, #f1918b)` |

## Type

Ubuntu Sans, bundled with the app and never loaded from the web. It keeps the Ubuntu look, comes as one variable font, and tells capital I, small l and 1 apart. If its licence (Ubuntu Font Licence 1.0) ever stands in the way of a Linux distribution's own packages, Inter is the fallback.
