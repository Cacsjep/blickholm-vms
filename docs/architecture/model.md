# The data model

Marks: **decided** (by the owner, with the note: N1 to N29 are the owner's notes, see `docs\architecture.md`), **[P]** proposed. "Not:" names the rejected alternative. [U] is not checked or not measured.

Words: a **sensor** is one picture source of a device; the page calls it "camera". The **large** and the **small stream** are the main and sub stream of N4. The **home server** of a device is the recording server it is assigned to. A **child** is a management server under a **parent**. The **owner** of a row is the one management server that may write it.

## 1. The shape

- **decided** (N13): everything below is in the model from the start, also what no feature uses yet.

```
installation
  site ............ child sites under a parent (the levels: open)
    management server
    recording server, failover server, failover group
      storage (one is the default)
      device (the box: address, login, driver)
        sensor (camera)
          stream ......... codec, size, frames; used for live, analysis
          layer .......... in an order, names its streams
        part: input, output, microphone, speaker, metadata stream
  rule ..................... says what happens with cameras, also recording
  folder (nested) .......... holds sensors; a sensor may be in several
  user, user group, role, grant
```

- **decided** (N13): a device has one or more sensors, a sensor one or more streams, and the uses live, recording and analysis are chosen apart.
- **[P]** Archive, rights, rules and folders hang on the sensor, not on the device. A device that breaks is replaced; "replace a device" puts the new box under the old sensors and nothing else changes. Not: a new camera with an empty archive.
- **[P]** A device part has its own id, so rights, rules and events can name it. Not: a field in the settings of the device.
- **[P]** A thing stores what it belongs to once. A device names its home server and the server names its site; nobody stores the site on the device. Not: two answers that can differ.
- **[P]** Every wanted setting stands apart from what was applied and what was measured. "25 wanted, the camera made 20 of it" is a sentence the page can say (N1, N2). Not: one field that is sometimes the wish and sometimes the truth.
- **[P]** A choice nobody made is stored as "automatic", not as the thing the system picked. When the streams of a camera change, the automatic choice follows. Not: a stored default that goes stale.

## 2. Ids

- **[P]** Every id is a random UUID given out by the management server that owns the row, as `ServerId` is today. Two sites that are joined later never collide.
- **[P]** The number of a user (`UserId`, `bh_user.id`) becomes a UUID before anything else refers to it. Two management servers both have a user 1 today, so joining them would mix up people.
- **[P]** In Postgres an id is of the type `uuid` (16 bytes instead of 37), read and written as text with a cast in the SQL, so no new crate is needed. `bh_registration.id` changes in the same migration. Not: text ids in tables with millions of events.

## 3. The entities

"Many" marks what one action may change on many at once (N15).

### Places and servers

| Entity | Fields | Belongs to | Many |
|---|---|---|---|
| **Site** | name, time zone, the management server that runs it | parent site or none | time zone |
| **Server** | display name, host name it reported, role (management, recording, failover), version, certificate remembered, state of joining | site | site, failover, update |
| **Server address** | IPv4 address or full name, port, local or external, found or set by a person, order to try | server | no |
| **Failover group** | name, its failover servers in order | site | no |
| **Failover choice** | one failover server or one group | recording server | yes |
| **Storage** | name, folder on the server, days kept, limit, free reserve, is it the default | recording server | days, limit, reserve |

- **decided** (N20): a server is addressed by its IPv4 address, taken from the connection itself. Its name is only a display name. An administrator may set a full name for one server; it is checked when set, and the page says when it stops resolving. The certificate stays what identifies the server, so a name that leads elsewhere is refused.
- **decided** (N11): a recording server has several addresses, local and external. **[P]** The one from the connection is the first local one; an external one is typed. Behind an address translator the seen address is the translator's, and then a person corrects it in the page.
- **[P]** A site without a management server is run by its parent's. Not: a management server in every small building.
- **decided** (N13): a recording server uses one failover server or one group, as in Milestone.

### Devices

| Entity | Fields | Belongs to | Many |
|---|---|---|---|
| **Device** | name, driver and its settings, IPv4 address, port, login name, password, on or off; read from it: maker, model, firmware, serial number, hardware address; its certificate; how it was signed in to; what is unprotected (N28) | home server | home server, login, on or off, driver settings |
| **Sensor** | name, number on the device, description, on or off, may it be moved (PTZ); storage or automatic; also record the small stream | device | on or off, description, storage, small stream |
| **Part** | kind (input, output, microphone, speaker, metadata), number, name, on or off, the sensor it goes with, normal state of an input, pulse of an output | device | on or off, normal state, pulse |
| **Stream** | the driver's key for it, name, wanted codec, size, frames per second, bit rate, key frame distance (1 s in our profile, N28); our own profile or one of the camera's; always keep running or only when needed; what the device offers | sensor | all wanted values |
| **Stream use** | use (live, live small, analysis), stream or automatic | sensor | yes |

- **decided** (N24): a device is reached through a driver, and the model never knows which one. The driver's own settings are kept as the driver describes them. What a driver is and says: `docs\architecture\drivers.md`.
- **decided** (N4): adding a camera looks for a main and a sub stream, and analysis takes the sub stream. **[P]** That is what "automatic" means: recording and live take the largest, analysis and live small the smallest that is large enough.
- **decided** (N27): adding creates stream profiles of our own where the camera allows it and never touches existing ones; else the highest resolution is the large stream and a lower one the small. A stream is pulled only while something needs it. Only the stream chosen for recording is recorded; the small one beside it is an option per camera.
- **[P]** `live` and `live small` are two uses, and the page picks by the size of the tile. Not: 16 tiles in 4K.
- **[P]** The password of a device is encrypted in Postgres with a key that is a file of the owning management server. It goes to the home server and its failover servers only, over the connection where both sides show their certificate, and lies encrypted there too. A parent gets no copy. Reading it back is not possible in the page. Not: plain text, or one key for all sites.

### Recording

- **decided** (N29): there is no node with defaults and no default recording profile. A new camera gets the default storage of its recording server and nothing else. **Rules decide what happens with a camera**, and recording is something a rule starts. The system comes with the rule "when motion is detected on any camera, record that camera", which a person can change.
- **[P]** The recording profiles of N13 are what the action **record** of a rule carries. One rule may keep everything for 24 hours, a second one motion for 30 days, on the same camera.

| Field of "record" | Default |
|---|---|
| stream | automatic: the large one |
| seconds before, seconds after | 10, 10 |
| the seconds before come from | the same stream; or the small one, "save bandwidth" (`recording.md` 3) |
| days kept | empty: those of the storage |
| storage, by its name | empty: that of the camera |
| with sound, with metadata | no, yes |

- **[P]** **How long is said on both, the storage first.** A storage has days (30 at first) and a limit in size. A rule may name its own days, longer or shorter. When several rules want the same moment, the longest wins; the limit of the storage ends all of them. Not: only on the rule, where a disk fills because of a sum nobody sees; not only on the storage, where N13's two lengths would need two disks.
- **[P]** Days named by a rule are written with the recording. A rule that is changed or deleted later loses nothing that was recorded. Changing the days of a storage holds for old recordings too, and the page first says what would go. To make recordings shorter by hand there is the action `archive.trim`.
- **[P]** A rule for many servers names a storage by its name ("Long"). A server without one of that name uses its default and says so in its state.
- **[P]** The recording server makes its first storage itself at its first start, in its data folder, and marks it as default. The page suggests another disk when that is the system disk.
- **[P]** The view of a camera shows what it does and why: "records on motion, rule 'Motion everywhere', kept 30 days on Archive 1", or "does not record: no rule is for this camera". The wizard that adds cameras ends with the same sentence.

### Layers, rules, people

| Entity | Fields | Belongs to | Many |
|---|---|---|---|
| **Layer** | kind, place in the order, its streams or automatic, settings, on or off | sensor | yes |
| **Rule** | name, cameras it is for and those it is not for, while or when, if, then, on or off | installation or site | on or off |
| **Schedule** | name, spans of a week, days with an exception | site | no |
| **Connector** | kind, settings, the server it runs on | site | no |
| **Folder** | name | parent folder or none | no |
| **Folder entry** | sensor | folder | yes |
| **User** | name, password hash, language, on or off | installation | group, on or off |
| **User group** | name, its users | installation | no |
| **Role** | name, its rights | installation | no |
| **Grant** | user group, role, where | installation | yes |

- **decided** (N18): a vision layer names the streams it works on, with a sensible default: `docs\architecture\layers.md`.
- **decided** (N16): user groups, nested folders, a camera in several folders, and a choice by site and by model without filing. Rights: `docs\architecture\access.md`.
- **decided** (N20): servers work in UTC. **[P]** A schedule is written in the time zone of its site. Postgres knows the zones, so the management server sends the changes of the next two years with the configuration and no service needs a table of zones. Not: a schedule that is an hour wrong after the clock change.

### What the system writes itself

| Entity | Where it lives |
|---|---|
| Segment and its index | files of the recording server (`recording.md`) |
| Archive home: which server recorded a sensor, from when to when | Postgres, from reports |
| Lock: a span that is never deleted, who and why | Postgres, a copy at the server |
| Applied state: per thing its revision, state, step and error | Postgres, from reports |
| Event | outbox file, then Postgres |
| Job and its items | Postgres (`ways.md`) |
| Audit entry | Postgres, only added to |
| Statistic | memory when fine, Postgres when coarse (`operations.md`) |

## 4. The tables

**[P]** Only a management server writes to Postgres, each to its own. Recording servers have none. Not: database access from every site.

| Table | Important keys and rules |
|---|---|
| `bh_site` | `parent_id`; no circle, checked in the one function that writes it |
| `bh_server` | today's `bh_registration`, renamed; `site_id` is empty until accepted; `fingerprint` once |
| `bh_server_address` | (`server_id`, `position`) |
| `bh_failover_group`, `bh_failover_member` | (`group_id`, `position`); a server once per group |
| `bh_failover` | `server_id` is the key; exactly one of `target_server_id`, `target_group_id` |
| `bh_storage` | (`server_id`, `path`) once, (`server_id`, `name`) once; one default per server |
| `bh_device` | `server_id`; (`server_id`, `address`, `port`) once; password as encrypted bytes |
| `bh_sensor` | (`device_id`, `number`) once |
| `bh_device_part` | (`device_id`, `kind`, `number`) once |
| `bh_stream` | (`sensor_id`, `driver_key`) once; also (`sensor_id`, `id`), for the two tables that name a stream |
| `bh_stream_use` | (`sensor_id`, `use`); points to (`sensor_id`, `id`) of the stream, so a use never names the stream of another camera |
| `bh_layer`, `bh_layer_stream` | (`sensor_id`, `position`) once; the stream as above |
| `bh_folder`, `bh_folder_sensor` | `parent_id`, no circle; (`folder_id`, `sensor_id`) |
| `bh_user`, `bh_user_group`, `bh_group_member` | name in lower case once |
| `bh_role`, `bh_grant` | a grant names exactly one kind of place |
| `bh_rule` | `site_id`, empty for the whole installation |
| `bh_schedule`, `bh_connector` | `site_id` |
| `bh_applied` | (`server_id`, `kind`, `id`) |
| `bh_gone` | (`server_id`, `kind`, `id`), `revision` |
| `bh_archive_home`, `bh_lock` | `sensor_id`, from, to |
| `bh_event` | (`server_id`, `seq`) and time; a partition per day |
| `bh_audit` | only added to; a partition per month |
| `bh_job`, `bh_job_item` | (`job_id`, `position`) |
| `bh_stat` | (`subject`, `name`, `time`) |

- **[P]** What a rule in a type decides is not repeated in SQL (as today: "which values are valid is decided in bh-model"). SQL holds what only it can hold: once, belongs to, exactly one of.
- **[P]** Settings that differ by driver, layer or connector are one `jsonb` column, checked by the description of that kind before it is written. Not: a table for each kind of layer.
- **[P]** Deleting a device that has recordings asks what happens to them: keep until their time is over, or delete now. The sensor row stays, marked as removed, as long as an archive names it. Not: recordings without a name.

## 5. How a recording server learns its part

- **[P]** Every row it needs carries a `revision`. All writes of a management server raise one counter row in the same transaction, so revisions become visible in their order. Not: a sequence, where a slower transaction with a lower number is missed by whoever asked in between.
- **[P]** The recording server asks: `GET /api/server/config?after=812` waits up to 30 s and answers

  `{"revision":815,"full":false,"put":[{"kind":"sensor","id":"...","value":{}}],"gone":[{"kind":"layer","id":"..."}]}`

  A gap that reaches further back than `bh_gone` (30 days) is answered with everything. For 300 cameras that is about 1 MB [U]. Not: pushed changes, where a missed one is lost.
- **[P]** Its part is: itself, its storages, its devices with everything below them, the layers, schedules, rules and connectors that run there, the grants and roles that reach its sensors, and the key that signs tickets. A failover server gets the part of every server it stands in for, beforehand.
- **[P]** A device that moves to another server is `gone` for the old one and `put` for the new one, in one transaction. The new one starts when the old one has said it stopped, or after 30 s. Its old recordings stay where they are (`bh_archive_home`).
- **[P]** Each thing is applied alone and reported: `applying` with the step, `applied`, or `failed` with an `ApiError` (N1, N2). Not: all or nothing, where one wrong camera stops 299.
- **decided** (N11): it keeps recording and keeps its rules when the management server cannot be reached. **[P]** It starts from its last configuration, a file written beside the old one and then exchanged, with the logins encrypted. Reports wait in the outbox. Not: waiting at start.

## 6. Several sites as one installation

- **decided** (N13): another management server is added as a child under a parent. One tree, one page, one set of users, kept at the parent. It must never feel as if it was added later.
- **[P]** From other systems [D]: Milestone's federated sites give us the tree of complete systems in which a child runs alone; we leave its separate roles per site. Its Interconnect gives us recordings fetched later over a slow link; we leave cameras of a lesser kind. Genetec's federation gives us names and states copied up; we leave the configuration at the remote system.
- **[P]** **Each row has one owner that writes it; others have a copy.** Not: two writers and conflicts settled by hand.

| Owner | Rows |
|---|---|
| The parent | sites, users, user groups, roles, grants, folders and what lies in them, rules for the whole installation |
| The management server that runs the site | everything else |

- **[P]** Folders belong to the parent because rights hang on them and a folder may hold cameras of several sites.
- **[P]** Copies lie in the same tables as own rows. Lists, search, folders and bulk changes then work over the whole installation with one query. One function answers who owns a row, and every write goes through it. Not: a second set of tables for remote things, which is multi-site added later.
- **[P]** The lower side opens every connection. The child keeps a request waiting at the parent, as a recording server does at its management server. Not: an open port at each site.
- **[P]** Down, `GET /api/site/config?after=57`: the users, groups, roles, grants, folders and rules that reach this site, and ended sessions. Not: all users to every site.
- **[P]** Up, `POST /api/site/report`: tree and states at once; events from `warning` up and those a rule of the parent names; all audit entries; hourly statistics. A search asks the child for the rest. Not: everything over a slow link.
- **[P]** A change goes to the owner, from whichever page. The parent hands the action down (`ways.md`) with the real user. The child checks the right with its copy, writes, and answers. Not: one shared account for the parent.
- **decided** (N29): a change made at the parent while the site is away is refused with the reason. One level of sites under a parent first; `parent_id` would allow more.

**Joining a second management server** **[P]**

1. The administrator of the child types the parent's IPv4 address in the page of the child. It is the same two steps as for a recording server; no token.
2. The parent shows it as waiting. Its administrator accepts it and says where in the tree it goes. Both remember the certificate of the other.
3. The page shows the users of the child beside those of the parent: each becomes an existing user, is created, or is dropped. Same names are proposed as the same person, never joined without a look. Groups, roles and folders go the same way; the folders come in under a folder with the name of the site.
4. Rules: those of the child for its whole system become rules of its site. The page lists the parent's rules for the whole installation that will now hold there too, so nobody is surprised by what is recorded.
5. The summary is confirmed. Then users and rights of the child come from the parent, and the child reports its tree. Recording never stops.

On leaving, the child keeps its copy as its own and goes on alone.

- **[P]** Parent away: the child records, runs rules, configures its devices and signs people in from its copy, up to 30 days (`access.md` 5). Users, rights, folders and rules of the installation cannot be changed there, and the page says why. The parent shows the last known state and its age. Not: a child that waits.

## 7. The tree, and how thousands stay fast

- **decided** (N12): thousands of devices from the first version. **decided** (skill `blickdesign`): the levels are system, site, servers, devices, cameras, with inputs and outputs beside the cameras. **Streams are never in the tree**; they and their uses are in the detail view of the camera. State is the colour of the icon and a tooltip, no chips.
- **[P]** The folders are a second order over the same cameras, chosen at the head of the tree. Not: folders mixed into the hardware.

| What | When it is loaded |
|---|---|
| system, sites, servers and their groups | at sign-in; tens to a few hundred rows |
| devices of a server | when the server is opened, 200 a page, on by scrolling |
| cameras and parts of a device | when the device is opened |
| streams, layers, and the rules that reach a camera | with the detail view of that camera |
| search | asked at the server, at most 50 at a time, on by scrolling |
| state | of what is on the screen, then only changes |

- **[P]** Pages are cut by key: `after` holds the name and id of the last row. Not: by number of rows, which slows down and skips.
- **[P]** A closed branch must show the most urgent state below it. The management server keeps the states in memory and adds them up per device, server and site when one changes. A row of the tree carries the state that is ready. Not: the page adding up 5,000 cameras.
- **[P]** The page says which rows it shows and gets the changes of those. Today's `GET /api/system` every 5 s with everything in it ends with the first device.
- **[P]** 5,000 devices make about 20,000 streams [U]. That is small for Postgres; plain indexes are enough and the search starts without an index for parts of words. Only events and tracks are large. `cargo xtask test-db` gets a set of 5,000 devices, and a page of the tree has a budget of 50 ms there [U].

## 8. What must grow in `bh-model`

| Module | New | Changed |
|---|---|---|
| `id` | `SiteId`, `DeviceId`, `SensorId`, `PartId`, `StreamId`, `RuleId`, `StorageId`, `LayerId`, `FolderId`, `GroupId`, `RoleId`, `JobId`, all from one plain macro (`macro_rules`) | `UserId` moves here and becomes a UUID |
| `name` | `DisplayName`: 1 to 64 characters, any language | servers get one beside the `HostName` they report |
| `site` | `Site`, `TimeZoneName` | |
| `server` | `Server`, `ServerAddress` (`Place`: local, external; `Found`: seen, set), `FailoverChoice`, `FailoverGroup` | takes over what is kept of `Registration` |
| `registration` | | asks with `ServiceKind`, so that a management server can join too |
| `device` | `Device`, `DeviceFacts`, `Sensor`, `Part`, `PartKind` | |
| `source` | | `SourceKind` gives way to the name of a driver, see `drivers.md` |
| `stream` | `Stream`, `StreamWish`, `StreamOffer`, `StreamUse`, `Choice` (automatic or this one) | |
| `storage` | `Storage`, `Keep` (days, limit) | |
| `layer`, `event`, `rule` | see `layers.md` | |
| `access` | `Right`, `Role`, `Grant`, `Scope`, `Folder` | `UserRole` goes; the first administrator is a grant |
| `change` | `Revision`, `ConfigChange`, `Applied` | |
| `action` | see `ways.md` | |

- **[P]** The crate stays under its 6,000 lines this way. When it does not, `layer` and `event` leave first. The types of a rule are here, its evaluation is in `bh-rules`.
- **[P]** Order: ids and names, site and server, device to stream, storage and rule, then access. Each is one change with its migration and its queries.

End of the guide.
