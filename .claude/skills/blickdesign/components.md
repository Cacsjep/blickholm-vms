# The kit's parts in detail

Condensed from each tag's `static describe` in acapkit. Read the part you need. The full text is in acapkit's `docs/components.json`.

## Rules for all tags

- Attributes configure, properties and methods drive, DOM events report. The new value is in `event.detail`; `input` and the `open` and `close` of a list carry none.
- Elements (all but the camera components) have no shadow root and build their inside once, when they first enter the page. Give children (`<option>`, `<section>`, `<li>`) before that; change later through properties (`options`, `rows`, `items`).
- `type` and `rows` of `ak-field` are read once.
- **Events bubble.** `ak-select`, `ak-menu`, `ak-color`, `ak-date` and `ak-event-picker` also send `close`. A listener for `close` on a dialog that holds one must check `event.target === dialog`. The same goes for `change` on a parent.
- `label` is the caption outside a row and the accessible name inside one. `disabled` is a boolean attribute on every control.
- Sizes follow `density`, colours the tokens. `ak-theme` and `ak-menu` take the class `small` or `tiny`.

## Controls

**ak-switch**, **ak-check**: attributes `checked disabled label`; text inside is the caption. Property `checked`. `change` (boolean). Space or Enter.

**ak-seg**, **ak-radio**: `value disabled label`; `<option value icon disabled>`. Properties `value`, `options` (`{ value, label, disabled?, icon? }[]`). `change` (string). Arrows, Home, End.

**ak-tabs**: `value label`; one `<section name label icon disabled>` per view. `change` (name).

**ak-field**: `type` (text, password, search, email, url), `value label placeholder unit hint error disabled readonly maxlength rows`. `error` replaces the hint and marks the field. Properties `value`, `error`. `focus()`, `select()`. `input` while typing, `change` (text) when left or Enter.

**ak-number**: `value min max step unit label disabled`. `value` is a number or null. `change` (number). Arrows step, Page up and down ten steps, Home and End the limits. What is no number is put back.

**ak-slider**: `value min(0) max(100) step(1) unit label disabled no-value`. `input` while moving, `change` (number) when let go.

**ak-select**: `value label placeholder("Choose") disabled`; `<option>` or `options`. `open()`, `close()`, `focus()`. `change` (string), `open`, `close`. Arrows, typing letters, Enter, Escape.

**ak-menu**: `label("More") icon("more") text align(start, end) disabled`; `<option value icon danger disabled>` or `options`. `select` (string), `open`, `close`. A `danger` entry must still ask before it acts.

**ak-color**: `value` ("#rrggbb", with `alpha` "#rrggbbaa"), `label alpha swatches`("#fff000 #..."), `swatch` (only the round sample), `disabled`. `input`, `change` (string).

**ak-date**: `type` (date, time, datetime), `value` ("2026-12-05", "14:30", "2026-12-05T14:30", no time zone), `label placeholder min max first-day(1) required disabled`. Property `date`. `change` (string or null).

**ak-crop**: `size(256) shape(square, round) label disabled demo`. `load(file)`, `picture(size)`, `clear()`. `loaded`, `change`.

## Over the page

**ak-dialog**: `label open fixed wide`. `fixed`: closes only by its own buttons. Children with `slot="foot"` are the buttons; `data-close="result"` closes with that result. `open()`, `close(result)`, `isOpen`. `open`, `close` (result, or empty). A press beside it or Escape closes it unless `fixed`: set `fixed` while a job runs. Focus goes in and comes back.

**confirmDialog(question, { title, ok, cancel, danger })**: resolves to true or false.

**toast(text, { kind, action: { label, run }, stay })**: `kind` ok, warn, bad. 4 s, bad 8 s, `stay: 0` until closed. At most four. Returns a function that takes it away.

**data-confirm="Really delete?"** on a button: the first press shows the question in red for 3 s, the second acts.

**data-tip="text"**, `data-tip-side` (top, bottom, right, left): a tooltip, also with keyboard focus. Not for the obvious.

**openPopup(panel, anchor, { side, align, match, gap, onClose })**: a panel of your own beside an element, in the top layer. Returns a function that hides it.

## Showing

**ak-icon**: `name label`. Names: search close check warn back next info copy refresh home pin down plus minus eye eyeoff more play pause fullscreen fullscreenexit camera sound soundoff chart cog download upload folder trash sun moon spinner. In code `icon(name)` gives the SVG text.

**ak-spinner**: `label`. **ak-progress**: `value max(100) label`; without `value` it moves without an end.

**ak-meter**: `value min max low high good(low, high) unit label no-value`. From `low` orange, from `high` red; with `good="high"` the other way round. Property `level`.

**ak-tiles**: `label min-width(140)`; `<li data-value data-unit data-sub data-kind>` or `items` (`{ label, value, unit?, sub?, kind? }`). `set(label, change)` changes one figure.

**ak-table**: `sort` ("name", "-size"), `empty` ("Nothing here"), `label selectable icon`. Written as a `<table>` with `<th data-key data-sort data-align data-mono>` and `<td data-value>`, or by `columns` (`{ key, label, align?, sort?, mono?, width?, format?(value, row), render?(row) }`) and `rows`. `render` gives a node: a badge, a button. Setting `rows` draws again. `sort`, `rowclick` (the row object, with `selectable`).

**ak-split**: exactly two children. `value(50) min(10) max(90) orientation label store disabled`. `input`, `change` (number).

**ak-chart**: `type(bar, line) stacked time time-zone unit decimals total(sum, mean, none) average peak zoom no-legend loading empty-text label`. `data` = `{ x: [], series: [{ id, label, values, color? }] }`; also `compare range hidden format`. More than eight series: fold the rest into "Other". `png()`, `reset()`. `rangechange serieschange pick`.

**ak-empty**: `kind` ("", loading, error), `heading text icon`; buttons as children.

```html
<ak-empty kind="error" heading="The servers could not be read" text="The service does not answer. Is it running?"><button class="pill" type="button">Try again</button></ak-empty>
```

**ak-banner**: `kind` (info, ok, warn, bad) `closable`; message and at most a button as children. `close`.

**ak-theme**: `store("acapkit.theme")`: the storage key. `theme.js` must read the same key. `change` ("light" or "dark").

## Parts that speak to a backend

Made for an app on a camera. Usable here only if the service answers the same shape.

| Tag | Asks | Notes |
|---|---|---|
| `ak-status` | `src`: `{ name, version, missing: [{ what, why }] }` | `device=""` leaves the camera rows out, otherwise it asks the camera's own address |
| `ak-params` | `src`: GET `{ fields: [{ key, label, kind, hint?, group?, when?, default, ... }], values }`, PUT `{ key: value }`, 422 `{ error }` when refused | kinds text, number, flag, choice, secret; saves every change at once; `readonly` |
| `ak-files` | `src`: list, PUT in pieces, POST `?to=` renames, DELETE | limits come from the answer; `readonly` |
| `ak-log` | `app` (the camera's system log) or `src` (another text address) | `every(10)` seconds, never under 6; `max(500) paused fill` |
| `ak-license` | `src`: GET, PUT `{ key }`, DELETE | the service decides, the page only shows |
| `ak-event-log`, `ak-event-picker` | `src` + `/watch` as server-sent events; the list from `src` | events of one camera |
| `ak-live` | the camera's RTSP over WebSocket; `socket` names another address for a backend that relays | `demo="playing, connecting, closed, denied or unsupported"` shows a state without a camera; slots `overlay surface controls` |
| `ak-ptz` | `src`, by default the camera's PTZ address | shows nothing when there is no PTZ; `over` lays it on a picture |
| `ak-draw` | nothing; `value` holds shapes as fractions of the picture | `tool` (point, line, rect, polygon) `readonly max aspect direction filled`; `undo() redo() remove(id) clear()`; `change select` |

`watch()` expects the service to send an event named `ready` once, then messages of JSON; an event named `failed` ends it with that sentence. It reconnects by itself after 1, 2, 5, 10, then every 30 s.

`setFake(fn)`: `fn(method, path, data)` answers with the document, an `Error` to fail with (set `status` 403 for "not allowed"), or `undefined` to let the request through. For `watch()` the method is `WATCH` and the answer `{ every, make(i) }`. Models: acapkit `ui/fake/`.

## Tray window, measures of XP Remote

A native window (Avalonia) with the kit's dark values copied by token name, default density. It has no light theme.

- Window 980 x 900, not resizable, own title band that drags; background `--panel`.
- Notches `xs`: inset 5, inner corner 19, rounding pieces 14 px. Left: mark 16 px and product name, 14 px semibold, in a 36 px pill. Right: 36 px round close button, tip "Close (the agent keeps running)": it hides to the tray.
- Navigation 208 px wide, no line beside it: entries 38 px high, radius 10, 2 px apart, grey text; chosen one on `--surface` with `--text`.
- Page: `h1` 26 px, one grey line, the overall state as a badge at the far right; one primary and at most one or two plain pills, 36 px; yellow captions; strips 48 px with radius 14, 4 px apart.
- A strip: `.title`, `.sub` (path, account, last time), then the value at 13 px, then the badge in its pocket. A thing not found has "Choose…" beside its red badge in the same pocket. Its pocket grows with the strip; the kit's stays one line high.
- Not enough rights: everything is readable, and a warning banner carries the button "Restart as administrator".
- First run: the page Status is called Setup. A line of steps (24 px discs: done a green tick, current yellow, later grey), one task per step, at the foot Back left, "Step 2 of 4" in the middle, the primary button right.
- Tray icon: one per state (off, ok, warn, error) and per taskbar theme, made from the owner's artwork. Tooltip "<Product>: <state>". Menu: "Open <Product>", line, one or two actions, line, "Exit tray app".

Whether this repository's tray app is native or shows the service's local page is an open point in `AGENTS.md`; the look is the same either way.

## Installer, as XP Remote has it

Standard WiX dialogs in the system's look, with two bitmaps: `banner.bmp` 493 x 58 (white at the left for the title, the panel colour with the mark at the right) and `dialog.bmp` 493 x 312 (dark panel of 164 px at the left with mark and name, white for the text). An own dialog uses the same banner and plain sentences. Pictures are made from the owner's logo file only.
