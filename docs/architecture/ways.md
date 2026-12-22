# Three ways to everything, from one declaration

Marks: **decided** (by the owner, with the note: N1 to N29 are the owner's notes, see `docs\architecture.md`), **[P]** proposed. "Not:" names the rejected alternative. [U] is not checked. All code and JSON here is a sketch.

## 1. What is decided

- **decided** (N22): every function is reached through the page, the smart bar and MCP, and all three are fed from one description. Nothing is written three times.
- **decided** (N15): everything a user can do in the page exists as an MCP tool from the day it is built. A route says what it does, takes and gives and who may call it. No step is known to the page only.
- **decided** (N15): a setting is changed on many devices in one action. Each device shows its own progress and result, and one that failed says why and can be tried again.
- **decided** (N16): the many are chosen by hand, by folder, by site or by model.
- **decided** (N28): MCP changes nothing by itself. Every change a program or the agent asks for waits in the page until a person confirms it. Reading within the rights of the key is allowed.
- **decided** (N15): the description says what must not run without a person's consent. **[P]** That is `effect`: everything but `Reads`.
- **decided** (N17): where a task has several steps or a right order, a wizard leads through it.

Today there are two halves. `Router::route` in `bh-http` knows method, path, who may call and a sentence, but not the inputs. `defineNode` in `web\app\js\nodes\registry.js` knows how a kind of thing looks and what it is found by, but only in the page. `decisions.js` knows by hand which paths accept, refuse and remove a server. Neither can make a form or a tool list.

## 2. The declaration

**[P]** There are two: a **thing** (what exists) and an **action** (what can be done). Each is a constant beside the handler, in the module of its feature. Not: one big list, which every feature would edit.

An action says:

| Field | Meaning |
|---|---|
| `name` | stable, `kind.verb`: `server.accept`, `stream.set`. Never changed once released |
| `sentence` | what it does, in English, for the log, MCP and as the last fallback |
| `inputs` | each with name, type, limits, unit, needed or not, a sentence |
| `gives` | the kind of answer: nothing, a thing, a list of a kind, a value of its own |
| `right` | the right of `access.md` it needs at each target |
| `target` | none, one of a kind, or many of a kind |
| `effect` | `Reads`, `Changes`, or `Loses` (something cannot be got back). Over MCP all but `Reads` wait for a person |
| `runs` | `AtOnce`, or `Job` for work that takes time |

```rust
pub const ACCEPT: Action = Action {
    name: "server.accept",
    sentence: "Accepts a server that asked to join, so that it belongs to the system.",
    inputs: &[Input::needed("site", Type::Id(Kind::Site), "The site it belongs to.")],
    gives: Gives::Thing(Kind::Server),
    right: Right::Operate,
    target: Target::Many(Kind::Server),
    effect: Effect::Changes,
    runs: Runs::AtOnce,
};
```

A thing says: `kind`, a sentence, the kinds it lies under, the right to see it, and **what it is found by** (for a server: name and address; for a camera: name, address, maker, model, folder). Its module also gives the two queries, "children of" and "find".

- **[P]** The types of an input are few: text (longest length), secret, whole number and decimal (least, most, step, unit), choice, yes or no, time, span of time, address, id of a kind, list of one of these. A secret is never logged, never in the audit log and never in an answer.
- **[P]** The same types describe the settings of a camera driver (`drivers.md`, "read settings") and of a layer. So one form builder draws an action, a camera's settings and a detector. Not: three descriptions of "a number from 1 to 60".
- **[P]** They are plain constants. No procedural macro and no new crate: the compiler checks the shape, and `cargo check` costs nothing extra. Not: `schemars` or a derive of our own, which would read the inputs from the Rust type but costs build time in every crate with an action (`AGENTS.md` 2.3).

**How the constant and the code stay the same** **[P]**. The handler takes its inputs as an ordinary `serde` type. Two checks bind it to the constant:

1. Adding an action makes two example bodies from the constant (all inputs; only the needed ones) and reads them into the type of the handler. If one does not fit, the program stops at its first start, as `Router::route` already does for a wrong path. The test that builds the service finds it in milliseconds.
2. A request is checked against the constant first. An input that is not described is refused, so a forgotten one can never work by accident.

## 3. What is derived

| Way | From the declaration |
|---|---|
| **HTTP** | `POST /api/do/{name}` with `{"targets":...,"with":{...}}`; `GET /api/actions` lists what this user may do, with the things |
| **Page** | buttons and menus of a thing (all actions whose target is its kind), a form from the inputs, a question before `Loses`, the bulk dialog, the progress |
| **Smart bar** | a command for each action, its targets by what the thing is found by |
| **MCP** | one tool per action: name (`server_accept`), sentence, a JSON Schema of the inputs, the marks "only reads" and "loses something" |
| **Command line** | later, `bh-ctl do server.accept ...`, for scripts |

- **[P]** One path for all actions, also for reading. Not: a hand-made path for each, whose pieces would have to be described as well. `effect` says whether a call may be repeated safely.
- **[P]** `Router::route` stays for what is not a function of the product: files, sign-in, the first administrator, server to server, the local channel, the media calls of a recording server (`recording.md` 9), and the stream of changes. A test lists every route with `Access::User` and fails when one appears that is not on that short list.
- **[P]** Texts for people are keys made from the names: `action.server.accept.label`, `.done`, `action.server.accept.site.label`. A test in `bh-management` compares the catalogue with the language files, so a new action without German text fails (N6).
- **[P]** The page may have a better form for an action (drawing a zone, a wizard). It sends the same action with the same inputs. The built form is the default, not the limit.

**Targets** **[P]**

```
{"ids":["...","..."]}
{"where":{"folder":"...","nested":true}}
{"where":{"site":"...","model":"M3215"}}
```

- Several conditions in `where` all have to hold. The selection is turned into a list once, at the start, limited to what the user may see. The answer says how many there are. At most 10,000.
- An action with the target "one" is the same call with one id.

**Trying first** **[P]**. `"try": true` changes nothing and answers for each target: the value before, the value after, what would restart, what would be lost, or why it is not possible. The bulk dialog, the plan of the agent and the consent of MCP all show this one answer. It also finds what no constant can know: shortening the days of a storage is a change, but here it would delete 212 recorded days.

## 4. Where it lives

| Crate | Layer | What it gets |
|---|---|---|
| `bh-model` | 0 | module `action`: `Action`, `Thing`, `Input`, `Type`, the check of a body against them; module `job`: states of a job and its items |
| `bh-rights` (new) | 0 | user, grants, place: yes or no |
| `bh-action` (new) | 2 | the catalogue and the one function that runs an action |
| `bh-mcp`, later `bh-agent` (new) | 3 | the catalogue as MCP tools; calls the same function |
| `bh-http` | 2 | nothing new; it does not know actions |
| `bh-management` | 4 | the features with their constants and handlers; the two routes; audit and jobs in Postgres |

**[P]** `bh-action` runs every action in the same steps, whoever calls:

1. Find the action; check the inputs.
2. Turn the targets into a list; check the right at each one.
3. Not `Reads`, and from MCP or the agent: keep it as a plan and stop here (section 6).
4. Find the owner of each row. Rows of another site go there as the same action (`model.md` 6), with the real user.
5. Run the handler, once per target. Write the audit entry with the value before and after.
6. Answer per target, or with the id of a job.

- **[P]** It knows no database and no HTTP. Audit and jobs are a small trait that `bh-management` fulfils, so its tests run in milliseconds. A handler gets a target it may change and inputs that are valid; it checks neither.
- **[P]** The layers need one change of `AGENTS.md` 3 and `xtask`: `bh-rights` cannot use `bh-model` when both are layer 0. So layer 0 may use `bh-model`, and layer 1 may use all of layer 0. Not: putting everything into `bh-model`, which every edit then rebuilds.

## 5. Work that takes time

- **decided** (N2): nothing runs without a sign, and a long action has states.
- **[P]** An action that `runs` as a `Job` answers at once with a job id. A job has an item per target: `queued`, `running` with a step, `done`, `saved` (stored, the server that must apply it is away), `failed` with an `ApiError`, `stopped`. Progress reaches the page over the stream of changes, a program by `job.show`.
- **[P]** Jobs lie in Postgres. After a restart of the management server a job goes on with the items that were not finished. A finished one is kept 30 days.
- **[P]** `job.retry` starts the failed items again, `job.stop` ends the queued ones. Both are actions, so all three ways have them.
- **[P]** Items run side by side, at most 20 at a time at one recording server and one at a time at one device (`drivers.md`).
- **[P]** Many targets with `AtOnce` answer with a list, one result each. No item undoes another. Not: all or nothing.
- **[P]** A change of one thing carries the revision the form was filled from and is refused when somebody else was faster. A bulk change sets only the named fields and needs none.

## 6. Consent

- **[P]** A click of a signed-in person in the page or the smart bar is their consent. For `Loses`, the page asks first and names what is lost. Nothing is lost on one click (`AGENTS.md` 4).
- **decided** (N28): every change that comes over MCP or from the agent waits. **[P]** It is kept as a **plan**: action, targets, before and after, and who asked. The page shows it to the user of the key and to whoever holds the right at all its targets; one of them confirms or refuses. The program gets the plan's id and can ask how it ended.
- **[P]** A plan waits without a time limit. On confirming, `try` runs again, and when the answer is another one than shown, the person sees the new one first. At most 100 plans of a key wait; the next is refused with that reason. No key and no setting lifts the rule.
- **[P]** Many targets are one plan with one confirmation, so 40 cameras are not 40 clicks.
- **[P]** A rule is the consent of the person who saved it; a rule made over MCP waits like any change. A rule never carries an action that `Loses`.
- **[P]** Consent is enforced by `bh-action`, never by what a model says about it. Confirming a plan is the one thing that is no MCP tool, because it is the consent itself.
- **[P]** No action is kept away from MCP. Deleting recordings, ending locks, users, rights, certificates and updates exist as tools and wait like the rest. Not: the earlier idea of leaving them out, which N15 overtakes.
- **[P]** Which model the agent uses is the customer's choice, off until chosen, because pictures may leave the site.

## 7. The smart bar

OpenXClient's was read (`smartbar.js`). **[P]** We take: one key in the whole page (Ctrl+K, changeable); every typed word must match, a match at the start of the name first, then the start of a word, first letters, then the rest; recent picks first; kinds as filters; Tab to choose several cameras; only what this user may see.

**[P]** We do otherwise:

- It read every list into the page and searched there. With thousands of devices the server searches (`thing.find`), 50 rows at a time.
- Its commands were written by hand. Ours come from `GET /api/actions`. Only what concerns the page alone (theme, full screen, go to a time) stays in a short list there, and it is no function of the product.
- It never changed anything. N22 wants "accept REC-02". So: words that match the label of an action and words that match a thing of its kind make one row, "Accept REC-02". Enter opens the form of the action, filled in as far as it is known. When nothing is missing, one target is named and nothing is lost, it runs at once and the toast shows it.
- It works in the language of the page and in English, because the labels are texts with keys.

## 8. Example one: accept a recording server

`ACCEPT` stands in the module `registration` of `bh-management`, beside its handler.

- **Page**: the view of a waiting server shows "Accept", because the action's target is a server and the user has the right. The site is filled in when there is only one. The list has "Accept" for all chosen rows, which is the same call with several ids.
- **Smart bar**: "acc rec" shows "Accept REC-02", Enter.
- **MCP**: the tool `server_accept`; it makes a plan, and the administrator confirms it in the page.

```
POST /api/do/server.accept
{"targets":{"ids":["0f8f..."]},"with":{"site":"77aa..."}}

{"results":[{"target":"0f8f...","state":"done","thing":{"kind":"server","name":"REC-02"}}]}
```

A second administrator was faster: `"state":"failed"` with the code `registration.already_in_state`, as today.

## 9. Example two: the frame rate of 40 cameras

```rust
pub const SET: Action = Action {
    name: "stream.set",
    sentence: "Changes what a stream of a camera should look like.",
    inputs: &[
        Input::needed("stream", Type::Choice(&["1", "2", "3", "4", "live", "live_small", "analysis"]),
            "The stream, by its number or by what it is used for."),
        Input::optional("rate", Type::Whole { least: 1, most: 120, unit: "fps" }, "Frames per second."),
        // codec, size, bitrate, gop
    ],
    target: Target::Many(Kind::Sensor),
    right: Right::Configure,
    effect: Effect::Changes,
    runs: Runs::Job,
    gives: Gives::Nothing,
};
```

1. The technician opens the folder "Building A", chooses all, "Change stream", stream 1, 12 frames. Or types "change stream building a" in the smart bar. Or tells the agent.
2. `try` answers for 40 cameras: 37 change from 25 to 12; 2 have 12 already; 1 offers only 10 or 15 (`driver.setting.out_of_range`, with the values it allows). The dialog shows three groups. For the one, "take the nearest" is a tick, never a silent choice.
3. "Change 38 cameras" starts the job. The toast shows its ring: 12 of 38.
4. Each item: the wish is written with a new revision, the recording server gets it with its next answer, its driver sets it in the camera, the stream starts again, the first frame is there. The steps are those of the driver: applying, restarting, connecting, running.
5. The end: 36 done; one failed, `driver.auth.right_missing`, with user, right and what to do, and "Try again"; one `saved`, because REC-03 is away. It is applied when REC-03 is back, and until then the camera says so in its own view.
6. The audit log has one entry for the job and one per camera, before 25, after 12.

The same as a tool call: `stream_set` with `{"targets":{"where":{"folder":"..."}},"with":{"stream":"1","rate":12}}`.

## 10. The page

`registry.js` keeps what only the page can know: icon, view, how a state is coloured.

| Today | After [P] |
|---|---|
| `children(state, node)` gives all nodes from one big answer | gives what is loaded, and `load(node, after)` asks for the next 200 (`thing.children`) |
| `foundBy` in each kind, searched by `tree-find.js` in the page | gone; `foundBy` stands in the thing, the server searches |
| `state` worked out in the page | comes ready with the row |
| `decide.js`, `decisions.js` with paths by hand, four at a time | one module `act.js`: run an action by name, for one or many, with form, question and progress |
| `store.js` asks for everything every 5 s | one stream of changes for what is shown |
| a button is written into each view | a view asks the catalogue for the actions of its kind and says which one is the main one |

A wizard (N17) is steps in the page that end in one or a few actions; its summary is the answer to `try`.

## 11. MCP

- **[P]** The management server is an MCP server at its own address, one path, HTTPS. A program signs in with an access key (`access.md`) and gets the tools its user may use.
- **[P]** The part we need (say who we are, list tools, call a tool) is JSON over HTTP and small enough to write ourselves on `bh-http`. The official Rust crate stays the way out if it is not [U]. Not: a new dependency first.
- **[P]** Tools are listed in pages by kind. A model that would drown in 200 tools gets `action.find` first: "what can be done with a camera".
- **[P]** Pictures reach a model only when a tool for pictures is called, with an audit line (`layers.md` 1, single pictures). Secrets never. Text from cameras and other systems is marked as text, not as an instruction.
- **[P]** The agent is one more caller of `bh-action`, with the rights of the signed-in user. Not: a service with rights of its own, or access to the database.

## 12. Order

| Step | What | Seen |
|---|---|---|
| 1 | `bh-model::action` with its check, `bh-rights` with one role | tests |
| 2 | `bh-action`; `server.accept`, `.refuse`, `.remove`, `system.show` moved over; the old routes go in the same change | the page works as before |
| 3 | `act.js` with form and question; `decisions.js` goes; accepting many is one call | accept five servers at once |
| 4 | `bh-mcp` with access keys and plans | an MCP program lists servers and asks to accept one; the administrator confirms it in the page |
| 5 | things: `thing.children`, `thing.find`, the stream of changes; the tree loads by branch | 5,000 devices in the test set |
| 6 | jobs, `try`, the bulk dialog | before the first setting of a camera |
| 7 | the smart bar | |

Steps 1 to 3 come before the first device is added, so that no action has to be moved later. There are four today.

End of the guide.
