# Users, rights and the way in

Marks: **decided** (by the owner, with the note: N1 to N29 are the owner's notes, see `docs\architecture.md`), **[P]** proposed. "Not:" names the rejected alternative. The tables are in `docs\architecture\model.md`.

## 1. Users and groups

- **decided** (N13): users, roles and rights exist once, at the parent. Nobody keeps four users per site.
- **decided** (N16): rights are given to a user group; a user is in one or more groups.
- **decided** (N19): a fresh management server needs no set-up code. The first administrator is created in the web page right after installation.
- **[P]** Rights go to groups only. A single person with special rights gets a group with one member. Not: a second place to look for why somebody may do something.
- **[P]** The group "Administrators" is there from the start with every right on the whole installation. The last user in it cannot be removed or switched off.
- **decided** (N29): our own users first, later sign-in through the company's identity system (OpenID Connect). **[P]** It then fills groups; the grants stay the same.
- **[P]** Who has lost every administrator gets back in at the computer of the management server, with `bh-ctl` and administrator rights there. That works on a cut-off child too, so no site needs an emergency user of its own. Not: a spare account whose password lies in a drawer.

## 2. Rights

- **[P]** A **right** is a verb, a **role** is a named set of them, and a **grant** says: this group has this role here.

| Right | What it allows |
|---|---|
| see | the thing is in the tree and the search, with its state |
| live, playback, sound | what the word says; masked where a mask is set |
| see without mask | live, playback and export of a masked camera as it is |
| export | take recordings out |
| control | outputs, PTZ, speaking |
| lock | protect a span from deletion, and end that |
| configure | change settings, add and remove |
| delete recordings | before their days are over |
| operate | restart, update, storages, certificates |
| manage access | users, groups, roles, grants, below this place |
| read the audit log | entries about things below this place |

- **[P]** "Where" is one of: the installation, a site, a recording server, a folder, a device, a sensor, and "this camera model within one of these places" (N16 asks that a right can name a model). It holds for everything below, also for what is added later.
- **[P]** Grants add up. There is no "deny". Not: rules nobody can follow. A camera in two folders is seen by the groups of both.
- **[P]** The page answers "why may this group see this camera" with the grants that lead there, and "what does this group see" with a list. Not: a table of ticks and a guess.
- **[P]** What a user may not see does not exist for them: it is in no list, no count and no search, and asking for its id gives the answer for "not found".
- **[P]** A device part goes with its sensor, or with the device when it names none.

**Changes that quietly give rights** **[P]**. A folder and a server carry rights, so filing is not harmless:

- Putting a camera into a folder needs "manage access" on the camera and "configure" on the folder. Otherwise somebody with a folder of their own could take in any camera.
- Moving a device to another server needs "configure" on both. The page says which groups gain or lose it.
- The model of a camera is read from the device and never typed, and a grant by model always has a place around it.

## 3. The sub-administrator

- **decided** (N13): an administrator gives a sub-administrator one site, or one recording server of a site and not the other.
- **[P]** That is a grant like any other: the role "Administrator" at that site or server. They see only that part and give only rights they hold there themselves.
- **[P]** They make users and put them into groups whose grants all lie within their part. They cannot change a user who also has rights elsewhere, and the page says so.
- **[P]** A sensor counts to its home server also while a failover server records it. Not: rights that move with the recording.

## 4. Sign-in and sessions

- **[P]** A session is a cookie that scripts cannot read, as today. Not: a token in the storage of the browser.
- **[P]** Ending a session, switching off a user or taking away a right works on open streams too: it comes to the recording servers with the configuration and is applied at once. Not: a check only at the start.
- **built** in the services, the page is open: a program that uses MCP signs in with an **access key** of a user: it has a name, an end date (1 to 365 days) and a mark of its last use, and never more rights than its user. It is shown once and stored as its SHA-256: it is random and long, so a slow hash would protect nothing more. A user has at most 20, each with a name of its own. The actions `key.list`, `key.add` and `key.end` need the right to manage access and reach the keys of all users, but a new key is always for the signed-in user. Ending a key refuses its plans that wait. **[P]** Later a key may be limited to reading or to some rights of the user. **decided** (N28): with it a program reads within the key's rights; every change waits until a person confirms it in the page (`ways.md` 6). Not: the user's password in the settings of another program.

## 5. Being let in at a recording server

- **decided** (N11): live, playback and export go to the recording server directly first. It recognises a client without asking the management server for each request.
- **[P]** By a **ticket** `{"user","groups","session","servers","until"}`, signed (Ed25519) by the management server that runs its site, valid for 60 minutes and renewed every 10 in the background. The public key, roles and grants come with the configuration, so the recording server decides itself what the groups may see. Not: a shared secret, or a list of cameras in the ticket.
- **To change in the way through the management server** (`recording.md` 8). It connects downwards; the design has the recording server open its half from below (`model.md` 6), so that no port has to be open at a site. And there are no tickets: the recording server believes its management server, by the certificate, and nobody else; `ticket` is known and answered with `media.no_tickets`.
- **[P]** A ticket is checked by signature, time, server and right per sensor, and never stands in an address, because addresses reach logs. A download gets a one-time address, valid one minute.
- **[P]** The page asks where a camera is, with the action `sensor.ways`:

  `{"ticket":"...","ways":[{"kind":"direct","address":"192.0.2.10:8444","hashes":["..."]},{"kind":"relay","path":"..."}]}`

  `hashes` are those of the recording server's certificate for browsers. The same port number holds for HTTPS and for WebTransport over UDP. It tries the direct ones in order, 2 s each, then the relay, and the direct ones again each minute. The user sees which way is in use, and why when it is the relay (N11). Not: both at once.
- **[P]** For a camera of a child, the parent passes this question down; the child checks and signs. The relay then goes through the child and the parent. Not: a second signer at every recording server.
- **[P]** The relay has a limit per server and says when it is full. Not: video that chokes the sign-in.
- **The direct way, not built.** **decided** (N28): WebTransport, while the way through the management server runs over TCP; on one UDP port per recording server with the number of its HTTPS port; where it is blocked, video goes through the management server, and the page says which way and why. **[P]** It accepts a self-signed certificate by its hash (ECDSA P-256, under 2 weeks [D]), so the recording server has a second certificate for browsers, changed each week. It needs a QUIC crate: a change of its own, after the trial. Chrome asks first when a page from a public address connects into the local network [D]. What travels on both: `docs\architecture\recording.md` 8.
- **decided** (N29): a token lives at most about an hour. A recording server that is cut off serves the people who are already signed in for that long. **[P]** Then their streams end, and the page says why; recording goes on.
- **decided** (N29): a child site that is cut off signs its own operators in from its copy of the users. **[P]** Up to 30 days after the last contact with the parent; the page counts them down from the seventh day on. After that only the way in at the computer itself is left (section 1).
- **decided** (N29): without the right "see without mask" no unmasked stream leaves the server. How a mask is applied: `docs\architecture\layers.md` 1.

## 6. Doing things

- **[P]** The right an action needs stands in its description, and one place checks it for the page, the smart bar and MCP alike (`docs\architecture\ways.md`). A handler never checks rights itself. Not: a check that one of two hundred handlers forgets.
- **decided** (`AGENTS.md`): what the page hides, the service refuses too.
- **decided** (N10): the audit log says who, when, from where, what, before and after, and whether it was allowed. **[P]** It also says by which way: page, smart bar, MCP with the name of the key, or agent. Refused tries are written too, with an upper end per user and minute.

End of the guide.
