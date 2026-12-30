# Handoff: two panes on iPhone and iPad

The behavior is SPEC §16.1, "Two panes" and "Two panes on iPhone and iPad: where they differ". This is how it is built.
Begun and built 2026-12-29 on the branch `ios-panes`. What was run, and what was not, is at the end.

## The structure

| File in `apple/Ferry/Features` | What it is |
|---|---|
| `Root/WindowPlan.swift`, `Root/PanePlan.swift` | Where everything stands: arithmetic only, with tests |
| `Root/PaneDeck.swift` | One for each window: the panes there are, their order, the one in use, enlarged or not, the choices that are kept |
| `Root/WindowView.swift` | The window: one `Layout` that puts the sidebar or the tab bar, the panes, what covers them, the divider and the row of the pane that waits where the plan says; the keys |
| `Root/PaneView.swift` | A pane: its three places, each with a stack. `PaneCover`: the file or larger screen over it |
| `Root/PaneSheet.swift`, `Root/PanePresenter.swift` | `.paneSheet`: a sheet with one pane, and with two a screen over its pane alone |
| `Root/PaneDivider.swift` | The divider, its menu, the row of the pane that waits, and `PaneMoves`: what every button, menu and key calls |
| `Root/PaneWatch.swift` | Which pane is in use (touch, focus, VoiceOver, typing), and how much the keyboard covers |
| `Browse/PaneCarry.swift` | Copy to, Move to and Open in Other Pane |
| `App/Restoration.swift` | `WindowMemory`: a window's panes, kept by the system for each window |

A pane is a `BrowsePane`: its place, folders, syncs, open file and larger screen.

## Rules to keep

- **Each part of the window stands at one place in `WindowView`.** An `if` with an `else` around a pane makes it anew:
  the film stops, the list jumps to its top.
- **Inside a screen use the pane from the environment**, never the deck's pane in use: the other may be in use by the
  time it matters. Only what is there once (the sidebar, the tab bar, links, the strip) asks for the pane in use.
- **Going elsewhere from a pane goes through `pane.leave`**, which asks about unsaved text and a form.
- **A new larger screen is a `.paneSheet`**, a short question a `.sheet`. UIKit presents the first and hands on none of
  SwiftUI's environment: what a screen reads from it is listed in `PaneCover.sheet`.
- **A viewer with a menu and bars of its own** (the PDF reader that comes next) lives in `ViewerScreen` and has the
  pane's room, whatever that is. `pane.hidesBar` takes the tab bar away for it.
- A view that only has to be in the window takes no room (`takesNoRoom`; SPEC §27).
- **What is covered is hidden twice**: by `accessibilityHidden`, and by `keepsClear(foot:unseen:)` on the UIKit
  controller's view, which the first does not reach. A new stack or tab view that a file can cover needs both.
- **A viewer's own control at the foot goes through `ViewerChrome`** and stands in `ViewerScreen.atTheFoot`, with the
  number of the file. A player has its bar there, so its number stands under the name.

## Trying it

`-FerryPreviewCore YES -FerryBrowse 1:Photos -FerryPanes YES` starts with two panes. The interface tests are
`PaneFlowTests`, for an iPhone and an iPad.
`-FerryWindows 2` opens a second window on an iPad. The iPad's tests need the software keyboard and are also right for a
simulator that was left on its side: each test sets which way up it is.

## What surprised

- A row that can be dragged refuses what is dropped on it, and the list around it is not asked. Each file's row takes
  the drop for its folder.
- Whether a pane is short must not follow from its height with the keyboard up: the bar was laid out anew under the
  search's cursor, and the search ended as it began. `WindowView.still` leaves out what comes and goes.
- A SwiftUI `Divider` outside a stack lies across the middle instead of standing at the edge.
- An iPad window that is hidden can no longer be closed by the app: the test of two windows closes it with Command W.
- Control Command Return never reached the app on the simulator. Enlarging is Control Command E.

## What was run

The whole set on 861c6f3, 2026-12-30, on simulators, iOS 27.3: 579 unit tests passed on an iPhone and on an iPad.

| Interface tests, 136 | Passed | Failed | Skipped |
|---|---|---|---|
| iPhone | 123 | 4 | 9 |
| iPad | 130 | 0 | 6 |

None of the four was the app's, and each passed alone afterwards. One asked whether a list can be tapped, where the
system answers for the row at its middle (mended, 05630c9). Three met two panes that a cut-off run of the relaunch test
had left: that test now begins from one remembered pane (e5605e6), the other two passed as they are. A test that
relaunches without an argument, or with `-FerryRestore YES`, goes back to whatever the simulator remembers, and
`-FerryFreshStart` does not clear that yet.

One skip on the iPhone was not for the other device: `testAFolderNothingNamesIsAskedAboutOnce` could not reach the top of
On My iPhone in the system's picker. It passed on the iPad.

## Not tried

- A film (the tests play two sounds), and a call while two play.
- Dragging a file out to another app from a pane, and dragging several at once.
- Any of it on a device, with VoiceOver switched on, or with a right-to-left language.
- Stage Manager's own sizes. `WindowPlanTests` covers the arithmetic of narrow and low windows, not the system's part.
- Control Command O, C and M.
