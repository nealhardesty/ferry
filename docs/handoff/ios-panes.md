# Handoff: two panes on iPhone and iPad

The behavior is SPEC §16.1, "Two panes". This is how it is being built on iOS. Begun 2026-12-29 on the branch
`ios-panes`. **Nothing here is built unless the list of steps says so.**

## The structure

- **`PaneDeck`**, one for each window: the panes there are, their order, the one in use, whether it is enlarged, how the
  two stand for each shape of window, and where the divider is for each arrangement.
- **A pane** is today's `BrowsePane`, grown to a whole Ferry: its place (Browse, Syncs or Recents), its folders, the
  path of its syncs, the file it shows, the form it has open. What is now one for the whole app
  (`AppModel.place`) or one for a window (`SyncsSession.path`, `BrowseServices.viewer`, `GitSession.sheet`) moves there.
- **From inside a screen use the pane from the environment, never the deck's pane in use**: the other may be in use by
  the time it matters. Only what is there once (the sidebar, the tab bar, links, the strip) asks for the pane in use.
- **One layout for the window** places everything: the sidebar, both panes, the divider, the tab bar. Each stands at one
  place in the code, whatever the arrangement and the size of the window, so that nothing is made anew. `PanePlan` is
  its arithmetic, with tests.
- **Every pane has ordinary navigation stacks**, on an iPad too, so an iPad gets the swipe back and the search with its
  scopes. The iPad's bar of its own (`PaneChrome`) goes.

## The least sizes, in points

| | iPhone and iPad | Android | Why |
|---|---|---|---|
| Side by side | 320 wide | 360 dp | The narrowest window an iPad gives an app; every screen is already made for it |
| One above the other | 280 high | 220 dp | The bar, the path and three rows. An iPhone upright gives each about 358 |

With the keyboard up an iPhone has about 476 left, so the pane that is typed into has it all. An iPad keeps both.

## The risks

1. The bars of two stacks poured into one, which is why the iPad's panes are not stacks today.
2. State lost when the panes are arranged anew.
3. One tab bar, with the status strip docked to it, over two panes that each have a place of their own.
4. Forms and files that are the system's sheets and covers, which take the window and not a pane.
5. Keys, VoiceOver and the pointer act without a touch, so a touch alone cannot say which pane is in use.

## The steps, each leaving the app working

1. The trial of risks 1 to 3, apart from the app.
2. `PanePlan` and its tests.
3. The deck, and one layout for the window, with one pane: every test there is still passes.
4. The second pane, the divider and its menu, the pane in use, one pane with all the room, the keyboard.
5. Files and forms inside a pane; two players, each with a way to silence it.
6. Between the panes: Copy to, Move to, Open in Other Pane, dragging, the same for VoiceOver.
7. Both back after a relaunch, for each window; the keys.
8. Interface tests on an iPhone and an iPad, pictures, the audit, the documents.
