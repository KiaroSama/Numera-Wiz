# Sequence marker navigation

Expand **Timeline markers** and choose **Go to previous marker** or **Go to
next marker**. The editor uses the current sequence playhead and the exact
project revision displayed in the timeline. It seeks to the nearest earlier
or later marker start, including markers beyond the loaded page. Markers at the
current time are skipped. If there is no marker in that direction, the playhead
stays where it is.

Click the timeline to give its shortcuts focus. Press **Shift+M** for the next
marker. Press **Ctrl+Shift+M** in the native Windows or Linux app, or **Alt+M**
in the browser, for the previous marker. Chrome uses Ctrl+Shift+M for profile
switching. Text entry and project dialogs keep their own keyboard focus.
Existing custom assignments take precedence over new defaults.

```text
numera-wiz markers navigate --project PROJECT --sequence SEQUENCE \
  --revision REVISION --at 23/24 --direction next
```

Commands and both MCP transports expose `markers.navigate`. Set the project
context and pass `sequence_id`, `revision`, exact seconds as
`at: {"num":"23","den":"24"}`, and `direction` as `previous` or `next`.
The query returns the captured selection, sequence frame rate, and either the
target marker's ID and exact time or a null marker. For tied starts, next takes
the lowest marker ID and previous takes the highest. The query requires project
read access and command permission. Add the command to any existing access
profile that should use it. The CLI and MCP query only resolve the destination.
The editor buttons and keyboard shortcuts also move the local playhead.
