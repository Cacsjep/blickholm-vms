---
name: blickdesign
description: The Blickholm look and how UI is built in it - the cut out border shapes (strips, pockets, notches, badges with an arc), the acapkit tokens and ak- components, page structure, states, texts, motion, brand, and a review checklist. Load it for any task that creates or changes a page, a component, CSS, a tray window, an installer dialog, an icon or a screenshot review in Blickholm VMS, and before judging whether UI matches the Blickholm design.
---

# Blickholm design

Sources: `acapkit` (the kit: rules, CSS, components), `OpenXClient` (a product built from it), and XP Remote (a tray app in the same look, a separate product). Where they differ, acapkit counts.

Read `components.md` beside this file when you use an `ak-` tag beyond the examples here (attributes, events, traps, icon names), or build a tray window or installer dialog (measures of XP Remote).

## 1. Principles

- **Steps of colour, not lines.** Page (`--bg`), pane (`--panel`), strip (`--label`, `--strip`), control (`--field`) are told apart by a small step. No border or shadow on them; only what floats (dialog, open list, toast) has `--shadow`.
- **Things are cut in, not put on.** A control lies in a pocket cut into a strip's end, a title or main button in a notch cut into a pane's corner. A control never floats on a surface.
- **Everything is round** (pills, discs). **Labels are quiet** (`--sec`), **values strong** (`--text`).
- **One fill colour** (`--fill`, yellow) for what is on or primary. Green, orange, red only for states.
- **One strip, one thing.** Strips of a kind stand in a group, 4 px apart, caption above.
- **Say it once.** No sentence that introduces a control, no second status text.
- **No dot chips eg indicators** No dot inidcators we acapkit has nice solution for that so never do it
- **No emdash in ui or docs** Never use emdashes
- 
## 2. The signature shape: the cut out border

A **strip** (`.row`) is a rounded bar with `overflow: hidden`. At its end the colour of the pane below (`--panel`) is painted into it, so the strip seems cut away: the **pocket**. No line is drawn; the edge you see is the step between `--label` and `--panel`.

| Part | Built as |
|---|---|
| Strip `.row` | `min-height: var(--row)`, radius `--r`, padding `0 16px`, gap 12px, background `--label` (`--strip` when pressable: `button.row`, `a.row`, hover `--strip-hover`) |
| Pocket | background `--panel`, height `var(--row)` at the strip's **top edge**, flush with its right end, start corners `calc(var(--row) / 2)`, end corners square (the strip clips them), padding `0 5px` |
| Control in the pocket | `calc(var(--row) - 10px)` high, so 5 px of pocket all round; pill radius; background `--field`, no ring; focus is `inset 0 0 0 2px var(--accent)` |
| Label | left in `.grow`, grey; with a second line `.title` and `.sub` in `.grow` |

**You write no pocket for one control**: a `.pill`, `.badge` or `ak-select/field/number/color/date/switch/check/slider/menu/seg/event-picker` as the **last direct child** of a `.row` gets it from the kit. Wrapped in a span it gets none. `ak-meter` and `.val` lie on the strip without one. For several things write `.pocket` yourself. Never a pocket in the middle.

**Labelled field, group, value, badge, own pocket, pressable strip**

```html
<div class="cap">Recording</div>
<div class="group">
  <div class="row"><span class="grow">Name</span><ak-field label="Name" value="Entrance"></ak-field></div>
  <div class="row"><span class="grow"><span class="title">Record sound</span><span class="sub">Only while something moves</span></span><ak-switch label="Record sound" checked></ak-switch></div>
  <div class="row"><span class="grow">Address</span><span class="val">This server</span></div>
  <div class="row"><span class="grow">Recorder</span><span class="badge on">Running</span></div>
  <div class="row"><span class="grow">Clip</span><span class="pocket"><button class="pill" type="button">Rename</button><button class="pill icon" type="button" aria-label="Copy"><ak-icon name="copy"></ak-icon></button></span></div>
  <button class="row" type="button"><span class="cut start"><span class="go"><ak-icon name="folder"></ak-icon></span></span><span class="grow"><span class="title">Entrance</span></span><span class="cut end"><span class="go"><ak-icon name="next"></ak-icon></span></span></button>
</div>
```

`label` on the control is still needed: hidden in a row, it names it for screen readers. Outside a row `<ak-field label="Name">` shows it as a caption above a box `--ctl` high with a 1 px `--sep` ring (the kit draws it). A caption with a button: `.caprow` holding `.cap` and a `button.round`.

**Pane with notches**

```html
<div class="screen"><div class="pane">
  <div class="surface"><div class="scroll pad"><main>...</main></div></div>
  <div class="notch tl"><span class="pill lead">Servers</span></div>
  <div class="notch tr"><button class="pill primary" type="button">Save</button></div>
</div></div>
```

`.surface` has `--panel` and radius `--pr`. A `.notch` is `--bg` painted over a corner, padding `--inset`, inner corner `calc(var(--pr) + var(--inset))`; `::before` and `::after` (14 px) round the surface into the cut. Places: `tl tr bl br tc bc`; small: add `xs`. It is a **sibling** of `.surface` inside `.pane`. `.pad` leaves room for it. Side pane: `.pane.side`.

**Badge with its arc.** A state is a neutral pill, `--ctl-xs` high, face `--surface`, with a 2 px border that is transparent except at the start, where it has the tone; the round end thins it to an arc. Words stay `--text`. Its pocket is `(--row - --ctl-xs) / 2` wide all round.

Tones: none (neutral), `on` green, `warn` orange, `bad` red. Arc elsewhere, for a badge that belongs to what lies there: `arc-end`, `arc-top`, `arc-bottom`. Never a dot, an icon beside the word, or a coloured fill.

**Buttons** (`.pill`): plain, `primary` (one per view), `danger`, `aria-pressed="true"` (chosen), `lead` (name in a notch), `icon` (round, needs `aria-label`); sizes default `--ctl`, `small` `--ctl-s`, `tiny` `--ctl-xs`. `.round` is a disc button. Always `type="button"`.

**Toolbar.** The kit has no toolbar class. Actions of a view go into a notch (OpenXClient: title `tl`, actions `bc`), an action on a list into `.caprow`, search and filters into a wrapping flex line above the list (`.bar` in OpenXClient, 8 px gap).

**Dialog**

```html
<ak-dialog label="Rename"><ak-field label="Name"></ak-field>
<button slot="foot" class="pill" type="button" data-close>Cancel</button>
<button slot="foot" class="pill primary" type="button" data-close="save">Save</button></ak-dialog>
```

480 px, `wide` up to 1400. Cancel left of the primary. A `data-close` button closes at once: for a save that can fail leave it off, do the work, show the error in the dialog (`error` on the field, or `<ak-banner kind="bad">`), then `dialog.close('save')`.

**Messages.** Passing: `toast('Deleted role “Guard”', { kind: 'ok' })`. True for a while: `<ak-banner kind="warn">`. In place of content: `<ak-empty>`. The kit puts toasts at the bottom centre; OpenXClient moved them to the top right.

**Table**: `<ak-table selectable icon="camera" label="Cameras">` draws each row as a strip, 4 px apart, with the discs in cuts at both ends.

## 3. Tokens (`web\kit\design\tokens.css`)

**Never type a number or colour where a token exists.**

| Token | Dark | Light | For |
|---|---|---|---|
| `--bg` | #000 | #e9e9ee | page, notches |
| `--panel` | #09090a | #f4f4f7 | pane, **pocket**, dialog |
| `--label`, `--strip` | #0c0c0c | #fff | strip read, strip pressable (`--strip-hover` #141416, #f0f0f4) |
| `--field`, `--group` | #141416 | #fff | face of a control; box of its own (`--group-hover` #1c1c1f, #f0f0f4) |
| `--surface` | #1c1c1e | #fff | pill, badge, banner, toast, open list (`--surface-hover` #2c2c2e, #f4f4f7) |
| `--sep` | #26262a | #dedee3 | ring of a free field |
| `--text`, `--sec` | #fff, #a1a1a8 | #000, #636368 | value, label |
| `--on-bg`, `--on-fg` | #fff, #000 | #1c1c1e, #fff | chosen thing and its text |
| `--fill`, `--fill-hover`, `--on-fill` | #ffcc33, #ffd75c, #000 | same | primary, switch on |
| `--accent` | #ffcc33 | #8a6500 | focus ring, yellow **as text or line** |
| `--danger`, `--on-danger` | #c4001a, #fff | same | destructive button |
| `--green` | #5ed88a | #1a7f4b | on, ok |
| `--orange` | #ff9f0a | #a84e00 | warning |
| `--red` | #ff6961 | #c4001a | bad |
| `--blue` | #64d2ff | #0058b8 | information |

`--chart-1` to `--chart-8`: series, in this order. Other: `--gap` 12px (between panes), `--inset` 5px, `--r` 14px (strip, card), `--pr` 22px (pane, dialog), `--shadow`, `--font` (system fonts), `--mono`.

Density, by attribute on any element, for everything inside:

| `density=` | `--ctl` | `--ctl-s` | `--ctl-xs` | `--row` | `--ctl-pad` |
|---|---|---|---|---|---|
| `default` | 44px | 36px | 28px | 48px | 20px |
| `comfortable` | 40px | 32px | 26px | 42px | 18px |
| `compact` | 32px | 28px | 24px | 34px | 14px |

OpenXClient sets `compact` on `<body>`; XP Remote uses default. `contrast="default|strong|high"` lifts strips and control faces from the pocket, in the dark theme only. Dark is the default, light is `data-theme="light"` on the root. Other distances have no token: the kit's classes carry them.

Text sizes (kit): body 15, `h1` 26, `h2` 17, `.cap` 13, `.sub` and `.hint` 12, badge 12. **Decided by the owner for this product: the look is OpenXClient's.** So: `compact` on `<body>`; no text above 13 px but headings and big figures; `.cap` in `--accent` (as in XP Remote); toasts top right. These few rules live in the product's own CSS on top of the unchanged kit.

## 4. The kit's parts

`import './kit/kit.js'` registers every tag.

| Tag | For; attributes; events |
|---|---|
| `ak-switch` | on or off, at once; `checked label`; `change` |
| `ak-check` | tick saved with a form; `checked label`; `change` |
| `ak-seg` | one of 2 to 5 visible choices; `value label`, `<option>`; `change` |
| `ak-radio` | one of a few with long names; as `ak-seg` |
| `ak-tabs` | views in one place; `<section name label>`; `change` |
| `ak-field` | text, password, search, lines; `type value label placeholder hint error rows unit`; `input change` |
| `ak-number` | typed or stepped; `value min max step unit`; `change` |
| `ak-slider` | by feel; `value min max step unit`; `input change` |
| `ak-select` | one of many; `value label placeholder`, `<option>`; `change open close` |
| `ak-menu` | things to do; `label icon text align`, `<option value icon danger>`; `select` |
| `ak-color`, `ak-date` | colour; day, time or both (`type min max`); `change` |
| `ak-crop` | picture into a square; `size shape`; `loaded change` |
| `ak-dialog` | must be answered first; `label open fixed wide`; `open close` |
| `ak-icon` | one icon; `name label` |
| `ak-spinner`, `ak-progress` | unknown time; how far (`value max`), both `label` |
| `ak-meter` | figure in a range; `value low high unit good` |
| `ak-tiles` | a few figures; `<li data-value data-unit data-kind>`, `set()` |
| `ak-table` | sortable rows; `sort empty selectable icon`, props `columns rows`; `sort rowclick` |
| `ak-split` | two panes, movable bar; `value min max orientation store`; `change` |
| `ak-chart` | bars, lines; `type time stacked unit zoom loading`, prop `data` |
| `ak-empty` | nothing, reading, failed, not allowed; `kind heading text icon` |
| `ak-banner` | message while it is true; `kind closable`; `close` |
| `ak-theme` | dark or light button; `store`; `change` |
| `ak-status` | app version and what is missing; `src device` |
| `ak-params` | settings form from the service's list; `src readonly`; `change error` |
| `ak-files` | files of the user; `src readonly`; `change error` |
| `ak-log`, `ak-event-log` | log lines; one event as it happens; `src` |
| `ak-license` | licence key state; `src readonly` |
| `ak-live`, `ak-ptz`, `ak-draw` | live picture, PTZ, shapes over it |
| `ak-event-picker` | choose a camera event; `src keys` |

From `ak-status` down the tags speak acapkit's routes or a camera's own addresses: check the contract in `components.md` first.

**Helpers.** From `kit.js`: `get(path)`, `send(method, path, data)`, `getAllowed(path)` (falls to a lower user level), `watch(path, onEvent, onState)` (server-sent events, returns a stop function), `setFake(fn)` (answers from fake data), `toast`, `confirmDialog(question, { title, ok, cancel, danger })`, `openPopup(panel, anchor, options)`, `icon(name)` (SVG text). From `kit/core/dom.js`: `sheet(css)` (stylesheet for a shadow root), `define`, `fire`, `esc`. By attribute: `data-tip="..."`, `data-confirm="Really delete?"` (second press acts).

`h(tag, props, ...kids)` and `fill(el, ...kids)`, which turn text into text nodes, are **not in the kit** but in OpenXClient's `web/js/util.js`: look for this repository's version before writing one. `get()` says "The camera did not answer", which is wrong here. OpenXClient has its own request module (`api.js`), but `setFake()` reaches only requests made through the kit.

Icon names are in `components.md`. A new one is a 24 x 24 filled path in `currentColor` (the kit's are Material Design Icons) and goes into acapkit.

## 5. How a page is built

- `index.html` loads `theme.js` (plain script in the head: the kept theme before the first paint), `kit/design/kit.css`, `app.css` and one `<script type="module">`. No build step, framework, helper library or CDN; system fonts; inline SVG.
- No inline script, `style=""` or `on...=""` in markup. A measured value is set from code (`el.style.setProperty`).
- The kit sits in cascade layer `acapkit`; `app.css` wins without `!important` and holds only layout the kit lacks.
- A page is `mount(box, { chrome, param })`. It calls `chrome({ title, icon, actions })`, fills `box`, reads, and returns `{ update, dirty, save, stop }` as needed (model: OpenXClient, `web/js/idp.js`).
- **`stop()` ends everything**: timers, `watch()`, sockets, observers, waiting searches. After every `await` check `box.isConnected` before painting.
- Names and answers reach the page as text (`textContent`, `h()`), never `innerHTML`. Only fixed icon strings may.
- **States**, each reachable with fake data: loading `<ak-empty kind="loading" heading="Reading">`; empty (heading, and the button that adds the first one); error `kind="error"`, what failed, the service's sentence, "Try again"; not allowed (401, 403). New data does not wipe what is typed or replace a button under the pointer.
- Edits in place show a bar with Discard and Save; leaving asks. A running job disables its button and keeps its dialog open until it is done.
- Destructive: `data-confirm` or `confirmDialog(..., { danger: true })` that names the thing and what is lost. OpenXClient always asks with a dialog, focus on Cancel.
- Keyboard: Tab reaches everything, Enter or Space acts, Escape closes the topmost, the focus ring stays visible.

**A small tool window (tray)** follows XP Remote: no system title bar, the window itself is `--panel`; notches `xs` with mark and name (left) and a round close button that hides to the tray (right); a narrow column of page names; then `h1` with one grey line, the overall state as a badge, one primary button, captions with groups of strips. **Installer**: the standard WiX dialogs with two own pictures, and the text rules below. Measures for both: `components.md`.

## 6. Texts

- Whole plain sentences. What happened, why, what to do. No codes, jargon, exclamation marks, "please", "successfully", and no em dashes anywhere, comments included.
- Buttons are verbs ("Save", "Add hardware"). Sentence case. "…" on a button or entry that asks more first.
- One term per thing: "sign in", never "log in"; "Delete" for what ceases to exist, "Remove" for taking out of a list. British spelling ("licence").
- Question: title "Delete role “Guard”?", text says what is lost, button repeats the verb. Done: "Deleted role “Guard”".

From OpenXClient (1, 2) and XP Remote (3):
1. "The service does not answer. Is it running?"
2. "Remove its claims first: Milestone deletes no identity provider that has claims."
3. "You can see the status. Linking, settings and renewals need administrator rights."

## 7. Motion

Every change a user causes is animated and shows where a thing comes from or went. Only `--t1` 120ms (press, hover), `--t2` 200ms (appears), `--t3` 320ms (a whole view), with `--ease`, `--ease-out`, `--ease-spring`. Move and fade (`transform`, `opacity`), never a size that pushes other things. Ready: `.in`, `.pop`, `.stagger`; dialogs, lists and toasts do it themselves. The tokens drop to 0.01ms under `prefers-reduced-motion` and `motion="off"`; only waiting signs keep moving.

## 8. Brand

Maker: Blickholm. The main logo is four hexagons set as a diamond (one on top, two in the middle, one below), white on black. Its master is an SVG from the owner in `web\brand\`, possibly not there yet; tray icon, installer, page and favicon come from it. Never redraw, recolour or reshape it, never draw a stand-in: while it is missing leave its place out and say so. Do not use the marks of OpenXClient or XP Remote.

## 9. Review checklist

Screenshots in dark and light first, then the code. Every "no" is a finding.

1. Is every control an `ak-` tag or a kit class, none drawn by hand?
2. Do settings and facts stand as `.row` in `.group` with a `.cap`?
3. Does every control in a strip lie in a pocket at its end?
4. Do title and main actions lie in notches with clean inner corners, covering no content?
5. Is there no own border, line, shadow or gradient on a pane, strip or card?
6. Is every state a `.badge` with the right tone, without dot, icon or fill?
7. Does the CSS use only tokens for colours, control heights, radii and times?
8. Does `app.css` hold only layout and restyle no kit part?
9. Is there at most one primary button in a view, and yellow only for on, primary, focus or captions?
10. Are loading, empty, error and not allowed all there, each shown with fake data?
11. Does the error say what happened and what to do, with a way to try again?
12. Are both themes readable, `--accent` and not `--fill` used for yellow text?
13. Does it hold in `compact` and `default` density, and in a narrow window?
14. Do long names break or end in "…" without widening their place?
15. Can everything be reached and used by keyboard, with a visible focus ring?
16. Has every icon button an `aria-label`, every control in a row a `label`?
17. Does no destructive action happen on one click, and does the question name the thing?
18. Are texts plain sentences, one term per thing, no em dash, nothing said twice?
19. Do motions use the tokens and only move and fade?
20. Is there no inline script, style or event attribute, nothing from another host, no foreign text through `innerHTML`?
21. Does `stop()` end every timer, stream and observer?
22. Is the logo the owner's file, unchanged, or left out?
23. Is `web\kit\` untouched?

## 10. Where the kit lives

`web\kit\` is a copy of acapkit's `ui\` (`design`, `core`, `elements`, `components`, `fake`, `kit.js`). Never change it here, and never copy a part out to change it. What is missing or wrong is fixed in acapkit and copied again: report the exact fault. acapkit's `node tools/acap.mjs gallery` shows every part in every state.

## Wizards (owner's rule)

Guide the user where a task has several steps or a right order: add hardware, first set-up of a server, join a site, set up a detector. Nobody should have to find the places.

- Use a wizard when the task has three or more steps, a right order, or choices that depend on earlier ones. A single setting is never a wizard.
- Each step asks one thing, says why in one sentence, has sensible defaults, and can go back without losing what was entered.
- The steps and where the user is are always visible. Work the system does in a step shows its progress and, when it fails, the cause and what to do; the user stays in the step and can try again.
- The end is a summary of what will be done, then the result per item (many cameras: each with its own state). Nothing is changed before the summary is confirmed, unless the step said so.
- Everything a wizard does can also be done and changed afterwards in the normal pages, and exists as a route (and MCP tool) without the wizard.
- A wizard that is left can be picked up again or leaves nothing half done.
- Built from the kit's parts and the cut out border shapes like every page; texts through the language files.

## Theme and language switches (owner's rule)

Every surface a person sees (web page, tray window, later the client) has both switches, small, in the same place everywhere (the foot of a tray window, the user menu of a page).

- **Theme**: three choices, System, Dark, Light. The default is System: it follows the theme of the operating system and changes with it while open. A choice made is kept for that user and surface.
- **Language**: the default is the language of the operating system or browser if the product has it, else English. The switch names each language in itself ("English", "Deutsch") and takes effect at once, without reload where possible. A choice made is kept.
- **Both are icon switches, not words** (owner's rule). Theme: three icon buttons in one group, a screen for System, a moon for Dark, a sun for Light, the chosen one marked. Language: one globe icon button that opens a small menu with the languages named in themselves, the chosen one marked. Each icon has a tooltip and an accessible name from the language files. Icons are inline SVG from the kit's set; where the kit lacks one, it is added in acapkit, and until then drawn in the same line weight in the product's own icons file.
- Native parts that belong to a surface (tray menu, tooltip, message boxes, installer) follow the same language choice; their texts come from the same language files.

## Dates, times and numbers follow the region (owner's rule)

How a date, a time or a number is written follows the **region** of the user's system, not the language chosen for the texts: 24 hours outside the United States, 12 hours with AM and PM in the United States, the region's order of day and month, its decimal sign. The words in it (month, weekday) are in the chosen language.

- One place formats: `web\js\lang.js`. It builds the `Intl` locale from the chosen language and the system's region (`navigator.language`, in the tray the region the tray program reports): English on an Austrian system is `en-AT`, so 24 hours. No component calls `Intl` or formats by hand.
- A service never formats for a person: it sends times as numbers or ISO text in UTC, and the page shows them in the user's time zone, saying the zone where it matters (recordings, events).
- The gallery has a way to set the region, so 12 and 24 hours are both seen.

## What this product's pages never have (owner's rules)

- **No fingerprint of a certificate anywhere in the UI**: not in the tray, not in lists, not in details. Trust is decided by accepting a server by its name and address.
- **No chips or badges in a tree.** A tree is icon and name. **State in a tree is the colour of the node's icon and a hover tooltip** that says the state and its cause in a short sentence; a group takes the most urgent state of its children. No dot, no number. Badges belong in lists and detail views.
- **No icon rail at the left** (OpenXClient has one, this product does not). The tree is the navigation; the mark and the product name stand above it.
- **No set-up code and no extra step** where the technician is at the system anyway.
- **A row says only what the list does not already say.** In a list of recording servers a row is the name and, below it, the IP address (or the host name, if an administrator set one): not the kind, not the port, not the version. Port and version are fields in the detail view.
- **No extra one-liners.** No loose line of helper text, counter or remark around a list, a tree or a field: no "10 more match. Type more to find them.", no "5 of 5", no sentence repeating what the control shows. The control does the work instead (the list scrolls to all results, the field's placeholder says what it finds). A line of text appears only when something needs the user: an empty state, an error with its cause, a warning before a change.
- **No version numbers in lists, overviews or rows.** A version is shown once, as a plain field in the detail view of the thing (and later in the update view), never repeated on every line.

## The tree of the system (owner's rules)

- Levels: system, site, servers (management, recording, failover), then under a recording server its **devices** (the hardware) and under a device its **cameras** (the sensors), and beside them a device's inputs and outputs when they exist.
- **Streams are never shown in the tree**: that is one level too many. Streams, their uses and the recording profiles are in the detail view of the camera.
- Every kind has an icon of its own in one family, in the kit's style: the servers share one base shape; a device (the hardware box) and a camera (a CCTV camera) are told apart at 16 px without colour.
- State is the icon's colour and a hover tooltip (see "What this product's pages never have").
- Built for thousands of nodes: children load when a node is opened, a long level is searched and scrolled, never rendered whole.

## Small controls (owner's rule)

- **Checkboxes are small**: the box is about the height of the text beside it (14 to 16 px in the compact density), never the size of a button. In a list row it sits quietly at the left and does not set the row's height. Its click area may be larger than the box.
- The same holds for radio buttons and row toggles: they follow the text size, not the control height token.
- If the kit's checkbox is larger, the product's own CSS makes it smaller with tokens, and the change is proposed to acapkit.

## Reviewing the cut-outs (owner's rule for whoever judges UI)

The cut out border shapes are the look, so a reviewer checks each one enlarged, not at a glance. The owner found a notch whose pill nearly touched the pocket; that must be caught before he sees it.

- For every notch and pocket on a screenshot, cut the corner out and enlarge it three times (a few lines of script do it), then look: is the gap between the pill and the pocket even on every side and the same as the other notches of the page; are the concave corners the same radius; does anything touch, overlap or show a double edge; is the content centred in its notch.
- Check with content of other sizes: a long name, a long German word, a narrow window. Two notches must never meet; the text gives way first.
- Compare left and right: a notch at the top right is the mirror of the one at the top left.
- A page is not judged done, and no screenshot goes to the owner, before this was done for each cut-out on it.

## Resizers (owner's rule)

- **Every side panel can be resized**: the tree column, a detail or inspector panel, a side bar, a split between a list and its detail, later the timeline's height. Where two areas share the space and the user may want more of one, there is a resizer between them.
- The resizer is the gap between the two panels: no visible bar at rest, the resize cursor and a faint line in `--accent` on hover and while dragging. It is wide enough to catch (the gap plus a few px each side).
- It works with the keyboard (focusable, arrow keys move it, Home and End go to the limits) and has an accessible name. A double click puts the default width back.
- It has a smallest and a largest size from tokens, so no panel can be made useless, and the size is remembered per user and per page (in the browser at first, with the user's settings later).
- On a narrow window, where the panel becomes a drawer, there is no resizer.
- One resizer component for all of these; if the kit has none, it is proposed to acapkit and built once in the product's shared files until then.

## A toast for work that takes time (owner's rule)

Something that runs longer than a moment (moving a device to another recording server, updating servers, a bulk change over many cameras: seconds to minutes) shows in the toast at the top right that it **is still running**.

- The toast carries a **progress ring** in place of its icon: a turning ring while the length is unknown, a ring that fills when the service reports how far it is (3 of 20, or a share). Beside it one line that says what runs, on what ("Moving Entrance camera to REC-02"), and the step it is in when the service names one.
- It stays as long as the work runs, never goes away by itself in that time, and can be put aside without stopping the work. When the work ends, the same toast turns into the result: done (then it leaves like any toast), or failed with the cause and what to do (then it stays until closed).
- Several running things stack, each with its ring; more than a few fold into one line with a count that opens the list.
- A work that can be stopped has its stop in the toast; stopping is never one stray click when it would leave things half done.
- The ring is drawn with tokens (`--accent` on a faint track), respects reduced motion (no turning: the share as a number), and has a text for screen readers that is not announced on every step.
- The page learns the progress from the service (owner's notes 2: the user always sees what the system does), so a long action on the service side reports its steps; a reload of the page finds the running work again.
- If the kit's toast cannot carry a ring, it is proposed to acapkit and built once in the product's shared files until then.
