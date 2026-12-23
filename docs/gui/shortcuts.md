# Keyboard shortcuts (FilmCraft Default)

Numera Wiz ships **36** verified FilmCraft Default shortcuts defined in `crates/nw-domain/src/shortcuts/defaults.rs`. The same bindings, scopes, and browser alternatives apply in both the Desktop Studio GUI and the Web WASM browser edition.

On Windows and Linux, `Cmd` maps to `Ctrl`.

## Default bindings

| Action | Scope | Primary shortcut | Browser alternative | Canonical command |
| --- | --- | --- | --- | --- |
| Copy selected clips | Timeline | `Ctrl+C` | None | `clips.copy` |
| Paste copied clips at playhead | Timeline | `Ctrl+V` | None | `clips.duplicate` |
| Undo | Project | `Ctrl+Z` | None | `history.undo` |
| Redo | Project | `Ctrl+Shift+Z` | None | `history.redo` |
| Lift clips | Timeline | `Backspace` | None | `clips.remove` |
| Lift clips (forward delete) | Timeline | `Delete` | None | `clips.remove` |
| Select clip at playhead | Timeline | `D` | None | UI navigation |
| Add Edit at playhead | Timeline | `Ctrl+K` | `Alt+B` | `timeline.add_edit` |
| Previous edit on selected track | Timeline | `Up` | None | UI navigation |
| Next edit on selected track | Timeline | `Down` | None | UI navigation |
| Previous edit on any track | Timeline | `Shift+Up` | None | UI navigation |
| Next edit on any track | Timeline | `Shift+Down` | None | UI navigation |
| Go to previous marker | Timeline | `Ctrl+Shift+M` | `Alt+M` | `markers.navigate` |
| Go to next marker | Timeline | `Shift+M` | None | `markers.navigate` |
| Previous sequence gap | Timeline | `Ctrl+Shift+;` | None | `timeline.navigate_gap` |
| Next sequence gap | Timeline | `Shift+;` | None | `timeline.navigate_gap` |
| Previous frame | Timeline | `Left` | None | UI navigation |
| Next frame | Timeline | `Right` | None | UI navigation |
| Previous five frames | Timeline | `Shift+Left` | None | UI navigation |
| Next five frames | Timeline | `Shift+Right` | None | UI navigation |
| Selected clips' first frame | Timeline | `Shift+Home` | None | UI navigation |
| Selected clips' final frame | Timeline | `Shift+End` | None | UI navigation |
| Move one frame earlier | Timeline | `Ctrl+Left` | `Shift+J` | `clips.move` |
| Move one frame later | Timeline | `Ctrl+Right` | `Shift+L` | `clips.move` |
| Move five frames earlier | Timeline | `Ctrl+Shift+Left` | `Shift+U` | `clips.move` |
| Move five frames later | Timeline | `Ctrl+Shift+Right` | `Shift+P` | `clips.move` |
| Slip to later source by one frame | Timeline | `Ctrl+Alt+Left` | `Alt+J` | `clips.slip` |
| Slip to earlier source by one frame | Timeline | `Ctrl+Alt+Right` | `Alt+L` | `clips.slip` |
| Slip to later source by five frames | Timeline | `Ctrl+Alt+Shift+Left` | `Alt+U` | `clips.slip` |
| Slip to earlier source by five frames | Timeline | `Ctrl+Alt+Shift+Right` | `Alt+P` | `clips.slip` |
| Move to previous compatible track | Timeline | `Alt+Up` | None | `clips.move` |
| Move to next compatible track | Timeline | `Alt+Down` | None | `clips.move` |
| Mark source In | Source | `I` | None | `previews.observe` |
| Mark source Out | Source | `O` | None | `previews.observe` |
| Insert patched source | Source | `,` | None | `clips.place_patched` |
| Overwrite with patched source | Source | `.` | None | `clips.place_patched` |

## Scopes

Shortcuts only fire inside their active scope so keys do not collide across panels:

- **Project**: active anywhere in the Projects & Edit workspace (`Undo`, `Redo`).
- **Timeline**: active when the timeline pane has focus (editing, trimming, frame stepping, markers, gaps).
- **Source**: active when the source monitor has focus (`Mark In`, `Mark Out`, `Insert`, `Overwrite`).

Typing inside a text field disables single-key timeline/source shortcuts until focus leaves the input.

## Browser-reserved alternatives

Browsers intercept several `Ctrl` and `Ctrl+Alt` chords for tabs, history, and address-bar actions. When running the Web WASM UI, use these alternatives:

| Action | Desktop chord | Browser alternative |
| --- | --- | --- |
| Add Edit at playhead | `Ctrl+K` | `Alt+B` |
| Go to previous marker | `Ctrl+Shift+M` | `Alt+M` |
| Move one frame earlier / later | `Ctrl+Left` / `Ctrl+Right` | `Shift+J` / `Shift+L` |
| Move five frames earlier / later | `Ctrl+Shift+Left` / `Ctrl+Shift+Right` | `Shift+U` / `Shift+P` |
| Slip one frame later / earlier source | `Ctrl+Alt+Left` / `Ctrl+Alt+Right` | `Alt+J` / `Alt+L` |
| Slip five frames later / earlier source | `Ctrl+Alt+Shift+Left` / `Ctrl+Alt+Shift+Right` | `Alt+U` / `Alt+P` |

## Customize shortcuts and detect conflicts

All shortcut customizations go through the `CD32` (`presentation.shortcuts`) command domain and stay synced across GUI, Web, CLI, and MCP:

- Inspect current bindings: `Numera-Wiz-cli shortcuts inspect` (or `op shortcuts.list` / `op shortcuts.inspect`).
- Update a binding: `Numera-Wiz-cli shortcuts update` (or `op shortcuts.update`).
- Remove an override: `op shortcuts.remove`.
- Detect conflicting chords in the same scope: `op shortcuts.conflicts`.
- Undo / redo shortcut changes: `op shortcuts.history.undo` and `op shortcuts.history.redo`.

When two actions share the same chord in the same scope, conflict detection flags both entries before saving so edits stay predictable.

## Related docs

- [Desktop Studio GUI guide](guide.md)
- [Browser edition](../browser.md)
- [CLI reference](../cli/reference.md)
