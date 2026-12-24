# Design

## The app icon

![The Ferry icon: a brass porthole looking out at a ferry riding in the waves](icon.svg)

[`icon.svg`](icon.svg) is the master artwork, 1024 by 1024. Everything else is made from it; no rendered copy is committed.

- **It is a full square with no rounded corners.** iOS and Android each apply their own mask. The porthole stops short of the edges so no mask cuts into the brass.
- **`make icon`** renders PNGs into `dist/icon/` at the sizes the platforms ask for. It needs `rsvg-convert` (`brew install librsvg`).
- **`make ios-assets`** renders the app icon and the launch mark from the same file into the iOS project's asset catalogue. The rendered PNGs are ignored by git.
- The adaptive icon in the Android project (phase 4) will be built from it too. It does not exist yet.

| Colour | Value | Used for |
|---|---|---|
| Deep navy | `#0B3954` | Ground, hull, windows |
| Brass | `#E0A458` | Porthole ring |
| Dark brass | `#9C6A22`, `#8A5A1F` | Inner ring, bolts |
| Sky | `#CFEAF2` | Glass |
| Sea | `#3FA3C2`, `#1C7C9C`, `#145C75` | Waves, back to front |
| Funnel red | `#E4572E` | Funnel, hull stripe |
| Sun | `#FFB347` | Sun |
| Cream | `#F6F1E7` | Superstructure |

Still to draw, when the app projects need them: the dark and tinted variants iOS asks for, the separate foreground and background layers of an Android adaptive icon, and a simplified version for sizes under about 40 pixels, where the windows and bolts will blur.
