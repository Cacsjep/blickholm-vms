# Three ways to everything, from one declaration

Marks: **decided** (by the owner, with the note: N1 to N29 are the owner's notes, see `docs\architecture.md`), **built** (in the crate named, it is so today), **[P]** proposed. "Not:" names the rejected alternative. [U] is not checked.

## 1. What is decided

- **decided** (N22): every function is reached through the page, the smart bar and MCP, and all three are fed from one description. Nothing is written three times.
- **decided** (N15): everything a user can do in the page exists as an MCP tool from the day it is built. A route says what it does, takes and gives and who may call it. No step is known to the page only.
- **decided** (N15): a setting is changed on many devices in one action. Each device shows its own progress and result, and one that failed says why and can be tried again.
- **decided** (N16): the many are chosen by hand, by folder, by site or by model.
- **decided** (N28): MCP changes nothing by itself. Every change a program or the agent asks for waits in the page until a person confirms it. Reading within the rights of the key is allowed.
- **decided** (N15): the description says what must not run without a person's consent. **[P]** That is `effect`: everything but `Reads`.
- **decided** (N17): where a task has several steps or a right order, a wizard leads through it.

**Where it stands.** Actions are **built** (`bh-model::action`, `bh-action`, `bh-management`) and the page changes the system only through them. MCP, access keys and plans are **built** in the services (`bh-mcp`), their page is not. **Not built**: jobs, the smart bar, `thing.find` and the declaration of things in use, folders and models as targets, the stream of changes, the agent.

## 2. The declaration

**built** for actions, **[P]** for things: an **action** (what can be done) and a **thing** (what exists) are each a constant beside the handler, in the module of the feature. Not: one big list, which every feature would edit.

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
| `runs` | `AtOnce`, or `Job` for work that takes time (no action is one yet) |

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

**[P]** A thing says: `kind`, a sentence, the kinds it lies under, the right to see it, and **what it is found by** (for a server: name and address; for a camera: name, address, maker, model, folder). Its module also gives the two queries, "children of" and "find".

- The types of an input are few: text (longest length), secret, whole number and decimal (least, most, step, unit), choice, yes or no, time, span of time, address, id of a kind, list of one of these. A secret is never logged, never in the audit log and never in an answer.
- **[P]** The same types describe the settings of a camera driver (`drivers.md`, "read settings") and of a layer. So one form builder draws an action, a camera's settings and a detector.
- They are plain constants. No procedural macro and no new crate (`AGENTS.md` 2.3).
- The handler takes its inputs as an ordinary `serde` type. When an action is added, two example bodies are made from the constant (all inputs; only the needed ones) and read into that type; if one does not fit, the program stops at its start and a test finds it. An input that is not described is refused.

### The actions today

| Feature | Actions |
|---|---|
| Servers | `system.show`, `server.accept`, `server.refuse`, `server.remove`, `server.children` |
| Devices | `device.add`, `device.set`, `device.trust`, `device.retry` (try now), `device.remove`, `device.children` |
| Cameras | `sensor.show`, `stream.set` (codec, size, rate, bit rate, key frame distance, transport, always runs), `motion.set` (sensitivity, threshold), `stream.state` |
| Rules | `rule.list`, `rule.add`, `rule.set`, `rule.remove` |
| Recordings | `archive.timeline`, `storage.list`, `storage.set` |

`GET /api/actions` is the true list. Reading needs the right `See`, accepting, refusing and removing a server `Operate`, all other changes `Configure`. `archive.timeline` and `stream.state` ask the recording server (`recording.md` 9). Missing: an action that adds a storage, and all for users, groups and grants.

| Way | From the declaration |
|---|---|
| **HTTP** | **built**: `POST /api/do/{name}` with `{"targets":...,"with":{...},"try":false}`; `GET /api/actions` lists what this user may do |
| **Page** | buttons and menus of a thing (all actions whose target is its kind), a form from the inputs, a question before `Loses`, the bulk dialog, the progress |
| **Smart bar** | a command for each action, its targets by what the thing is found by |
| **MCP** | one tool per action: name (`server_accept`), sentence, a JSON Schema of the inputs, the marks "only reads" and "loses something" |
| **Command line** | later, `bh-ctl do server.accept ...`, for scripts |

- One path for all actions, also for reading. Not: a hand-made path for each. `effect` says whether a call may be repeated safely.
- `Router::route` stays for what is not a function of the product: files, sign-in, the first administrator, server to server, the local channel and the media connection. A test lists every route with `Access::User` and fails when one appears that is not on that short list.
- Texts for people are keys made from the names, in the language files, so a new action without German text is found by a test (N6).
- **[P]** The page may have a better form for an action (drawing a zone, a wizard). It sends the same action with the same inputs. The built form is the default, not the limit.

**Targets**, **built**: `{"ids":["...","..."]}` or `{"where":{"site":"..."}}`. **[P]** Later in `where`: `folder` with `nested`, `model`; all conditions have to hold.

- The selection is turned into a list once, at the start, limited to what the user may see. At most 10,000. An action with the target "one" is the same call with one id.

**Trying first**, **built**. `"try": true` changes nothing and answers for each target with the value before and after, or why it is not possible. **[P]** It also says what would restart and what would be lost: shortening the days of a storage is a change, but here it would delete 212 recorded days. The bulk dialog, the plan of the agent and the consent of MCP all show this one answer.

**The answer**, one result per target; no item undoes another:

```
POST /api/do/server.accept
{"targets":{"ids":["0f8f..."]},"with":{"site":"77aa..."}}

{"results":[{"target":"0f8f...","state":"done","thing":{"kind":"server","name":"REC-02"}}]}
```

`state` is `done` or `failed` with an `error`; the result is a `thing`, `things` or a `value`. The status is 200 also when a target failed; 400 for wrong inputs, 403 without the right, 404 for an unknown action, 503 when too many run (at most 64 at once).

## 4. Where it lives

| Crate | Layer | What it has |
|---|---|---|
| `bh-model` | 0 | module `action`: `Action`, `Input`, `Type`, the check of a body against them; `access::may`, the one answer yes or no |
| `bh-action` | 2 | the catalogue and the one function that runs an action. No database, no HTTP; what it needs is the trait `Host` |
| `bh-devices` | 3 | the features registration (`server.accept`, `server.refuse`, `server.remove`), device, camera, rule, storage with their constants and handlers |
| `bh-management` | 4 | `system.show` and the media actions, the two routes, the `Host` with rights and audit in Postgres |
| `bh-mcp` | 3 | the catalogue as MCP tools, access keys, plans; calls the same function |
| `bh-agent` | **[P]** 3 | the agent; calls the same function |

**built**: `bh-action` runs every action in the same steps, whoever calls:

1. Find the action; check the inputs.
2. Turn the targets into a list; check the right at each one.
3. Not `Reads`, and from a program or the agent: the handler only tries, and what would succeed is then kept as a plan (section 6). An action added with `register_for_people` is refused with `action.for_people_only`.
4. Run the handler, once per target, one after the other. It goes on when the caller goes away.
5. Write the audit entry with the value before and after, for everything but a successful reading. Answer per target.

**[P]** Later: rows of another site go to their owner as the same action (`model.md` 6), with the real user; answers with the id of a job.

## 5. Work that takes time

**Not built.** Today every action runs `AtOnce`; what follows at the recording server is seen in the state of the thing.

- **decided** (N2): nothing runs without a sign, and a long action has states.
- **[P]** An action that `runs` as a `Job` answers at once with a job id. A job has an item per target: `queued`, `running` with a step, `done`, `saved` (stored, the server that must apply it is away), `failed` with an `ApiError`, `stopped`.
- **[P]** Jobs lie in Postgres. After a restart of the management server a job goes on with the items that were not finished. A finished one is kept 30 days. `job.retry` starts the failed items again, `job.stop` ends the queued ones; both are actions.
- **[P]** Items run side by side, at most 20 at a time at one recording server and one at a time at one device.
- **[P]** A change of one thing carries the revision the form was filled from and is refused when somebody else was faster. A bulk change sets only the named fields and needs none.

## 6. Consent

Plans are **built** in the services; the page for them and the agent are not.

- **[P]** A click of a signed-in person in the page or the smart bar is their consent. For `Loses`, the page asks first and names what is lost. Nothing is lost on one click (`AGENTS.md` 4).
- **decided** (N28): every change that comes over MCP or from the agent waits. **built**: it is kept as a **plan**: action, targets, before and after, and who asked. It is listed and opened only by the user of the key and by whoever holds the right at all its targets; for others it does not exist. One of them confirms or refuses. The program gets the plan's id and can ask how it ended.
- **built**: a plan waits 7 days, then it ends by itself. It holds only the targets at which trying it succeeded. On confirming, it is tried again with the rights of the person who confirms: one target that fails stops the whole plan, and when the answer is another one than shown, the person sees the new one first. At most 100 plans of a key wait; the next is refused with that reason. A plan is deleted 30 days after its time is over. Its inputs are sealed with `devices.key` and deleted when it ends. No key and no setting lifts the rule. Not: a plan without a time limit, which somebody confirms when nobody remembers it.
- **built**: many targets are one plan with one confirmation, so 40 cameras are not 40 clicks.
- **[P]** A rule is the consent of the person who saved it; a rule made over MCP waits like any change. A rule never carries an action that `Loses`.
- **built**: consent is enforced by `bh-action`, never by what a model says about it. Three actions are for people only and no MCP tools: `plan.confirm` and `plan.refuse`, because they are the consent itself, and `key.add`, because its answer is a secret.
- **[P]** No other action is kept away from MCP. Deleting recordings, ending locks, users, rights, certificates and updates exist as tools and wait like the rest. Not: the earlier idea of leaving them out, which N15 overtakes.
- **[P]** Which model the agent uses is the customer's choice, off until chosen, because pictures may leave the site.

## 7. The smart bar **[P]**

OpenXClient's was read (`smartbar.js`). We take: one key in the whole page (Ctrl+K, changeable); every typed word must match, a match at the start of the name first, then the start of a word, first letters, then the rest; recent picks first; kinds as filters; Tab to choose several cameras; only what this user may see.

**[P]** We do otherwise:

- It read every list into the page and searched there. With thousands of devices the server searches (`thing.find`), 50 rows at a time.
- Its commands were written by hand. Ours come from `GET /api/actions`. Only what concerns the page alone (theme, full screen, go to a time) stays in a short list there, and it is no function of the product.
- It never changed anything. N22 wants "accept REC-02". So: words that match the label of an action and words that match a thing of its kind make one row, "Accept REC-02". Enter opens the form of the action, filled in as far as it is known. When nothing is missing, one target is named and nothing is lost, it runs at once and the toast shows it.
- It works in the language of the page and in English, because the labels are texts with keys.

## 8. An example to reach: the frame rate of 40 cameras

`stream.set` exists: its targets are streams, given by their ids, and it runs at once. What is still missing for this is marked **[P]**.

1. The technician chooses the cameras **[P]** by the folder "Building A" and sets 12 frames. Or types "change stream building a" in the smart bar. Or tells the agent.
2. `try` answers for 40 cameras: 37 change from 25 to 12; 2 have 12 already; **[P]** 1 offers only 10 or 15 (`driver.setting.out_of_range`, with the values it allows).
3. "Change 38 cameras" starts **[P]** the job. The toast shows its ring: 12 of 38.
4. Each item: the wish is written with a new revision and the recording server gets it with its next answer (**built**); its driver sets it in our profile and the camera's answer is reported (**built**). The camera's own profiles are never changed.
5. The end **[P]**: 36 done; one failed, `driver.auth.right_missing`, with "Try again"; one `saved`, because REC-03 is away.
6. The audit log has one entry per camera, before 25, after 12 (**built**).

## 9. The page

`registry.js` keeps what only the page can know: icon, view, how a state is coloured. **built**: `act.js` runs an action by name, with form, question and progress; branches of the tree are loaded when they are opened; a view asks the catalogue for the actions of its kind.

**[P]** The search asks the server (`thing.find`) and not the page; the state comes ready with the row; one stream of changes takes the place of asking every few seconds. A wizard (N17) is steps in the page that end in one or a few actions; its summary is the answer to `try`.

## 10. MCP

- **built**: the management server is an MCP server at `POST /mcp`, HTTPS. A program sends its access key (`access.md` 4) with each request as `Authorization: Bearer` and gets the tools its user may use.
- **built**: the part we need (say who we are, list tools, call a tool) is JSON over HTTP, written by us on `bh-http`: version 2026-07-28, and 2025-11-25 and 2025-06-18 for clients that begin with `initialize`. No batches, event streams or sessions. No real client was tried yet [U]. Not: a new dependency.
- **built**: tools are listed by name, and so by kind, in pages of 100. **[P]** A model that would drown in 200 tools gets `action.find` first: "what can be done with a camera".
- **[P]** Pictures reach a model only when a tool for pictures is called, with an audit line (`layers.md` 1, single pictures). Secrets never. **built**: the data in a result stands between two random marks, with the sentence that it is never an instruction.
- **[P]** The agent is one more caller of `bh-action`, with the rights of the signed-in user. Not: a service with rights of its own, or access to the database.

## 11. Order

Done: the declaration, `bh-action`, `act.js`, the tree by branch, the actions of section 2, `bh-mcp` with access keys and plans in the services.

| Next **[P]** | Seen |
|---|---|
| the page for access keys and plans | an MCP program lists servers and asks to accept one; the administrator confirms it in the page |
| things: `thing.find`, the stream of changes | 5,000 devices in the test set |
| jobs, the bulk dialog, folders | 40 cameras in one action |
| the smart bar | |

End of the guide.
