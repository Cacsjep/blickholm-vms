# What the owner asks of the product

Notes from the owner, in the order given. The first two hold from V1 on, for every service, page and tray window. The others are for the phases after V1 and are to be read before designing the video pipeline and the vision layers. A note becomes a rule in `AGENTS.md` or a decision in its section 8 when the work reaches it.

## 1. Error messages say why (from V1 on)

"The camera could not be connected" is not a message. A message says **what** did not work, **why** as exactly as the system knows it, and **what to do**.

- The cause is kept on the whole way from where it happened to the screen: no layer replaces it by a general sentence. Refused connection, time limit, wrong user or password, wrong port, certificate not the remembered one, wrong stream address, codec not supported, no licence at the camera: each is a sentence of its own.
- When the cause is not known, the message says what was tried and what came back (address, port, step, the answer of the other side), not "unknown error".
- The sentence need not be polished. It must let the reader know why.
- Secrets stay out of it (`bh-log` `scrub`), text from a camera is shown as text.

## 2. The user always sees what the system does (from V1 on)

Nothing happens silently, and nothing happens in the background without a sign.

- Every action shows that it runs, then that it ended, or why it did not: a loading state at the thing that changes, not only a toast.
- A change that makes a camera, a driver or a service restart shows that restart with its steps (applying, restarting, connecting, running) until it is over.
- Work the system starts by itself (reconnect, failover, update, migration) is visible in the same way.
- For the services this means: a long action has states that can be asked for or are sent, not one answer at the end.

## 3. Settings show their effect live (vision layers)

While a detector is being set up, the page shows the live value against the setting: for motion, the level reached right now beside the threshold and the sensitivity, and whether the current settings would trigger. The user sees "too sensitive" or "would not trigger" before saving.

## 4. Main stream and sub stream (adding a camera)

Many cameras have a long GOP. When a camera is added, the system tries to get the main stream and also a sub stream, and the analysis uses the sub stream where there is one. The vision layers always decode, so what they decode should be the small stream.

## 5. Vision layers are ordered and build on each other

Layers lie in an order and a layer uses what the layers below it produced, so nothing is invented twice. Example of the order: privacy mask at the bottom, then motion detection, then object detection; a tracker builds on the object detection (or lives in it). The object detector does not bring a motion detector of its own.

## 6. Several languages from day one

The product is built for more than one language from the start, so that nothing has to be pulled out of the code later. English is the language of the code, the log and the fallback; German is the second language from the first page on.

- No text a person reads is typed inside a component or a tray window. Every text has a key and lives in a language file, one file a language; one function gives the text for a key and fills in its values.
- A service does not send a finished sentence only. An error carries a stable code, the values that belong to it (address, port, name) and the English sentence. The page and the tray app show the text of their language for that code and fall back to the English sentence when they have none.
- Log lines stay English.
- Dates, times and numbers are formatted by the page for the language, never by the service.
- A check compares the language files: a key missing in one language is a finding.

## 7. Updates: the system says so, and one place updates everything

- When the system has access to the internet, it finds out by itself that a new version exists and shows it in the page and in the tray app. Without access nothing fails and nothing nags; an update file can be given by hand.
- From the page, the owner updates every part of the system (management server, every recording server, failover servers, tray apps) without going to each machine. Each machine shows its progress and its result as point 2 asks, and a machine that failed says why (point 1).
- What this asks of the base, from V1 on: every service reports its version to the management server; an installer runs without questions and over a running installation; a service can start the update of itself and comes back afterwards; an update file is checked (signature of the maker) before anything runs it; the order is safe (recording servers one after another, so recording never stops everywhere at once).
- The check for a new version sends nothing about the system except the version it has.

## 8. The technician is the user we build for

The person who installs, sets up and repairs the system must like working with it. Every decision is asked: does this save the technician a step, a trip or a guess?

- Few steps, sensible defaults, nothing typed twice, nothing that needs a second tool or a manual to find.
- What goes wrong can be found and fixed on site: points 1 and 2, a log that is easy to open and to send, a state that says which part is not well.
- Work on many machines or many cameras is done once for all of them (point 7 is the first case).
- A page or tray window is judged done only after going through it as the technician would, from a fresh installation.

## 9. Statistics

Every service can report numbers about itself, and the management server collects them, so the page shows the whole system in one place and over time.

- What a service knows best about itself: load of processor, memory and disks, free space and how long the archive reaches, network in and out, per camera the bit rate, frames per second, lost frames and reconnects, per vision layer the time a frame takes, the state of each part (point 2).
- The base is ready for it from V1 on: the status of a service has room for values with a name, a unit and a time, and the management server knows every service it can ask.
- Numbers are kept with an upper end (how long, how fine), never without limit.
- A number that says something is wrong (disk nearly full, frames lost) is shown with its cause as point 1 asks.

## 10. Logs that show what broke, and an audit log

When a customer sends logs, we must see what went on. And the product will need what an enterprise asks for, an audit log first. Not seventeen different logs: exactly two, each with one format.

- **The service log** (what the program did, for us and the technician). Files, one folder a service, written by `bh-log` only, the same line format everywhere, with an upper end in size and age. Files, because the log must work exactly when the database or the network does not. A line that reports a failure carries the cause and the error code (point 1), and what it was doing for whom (which server, which camera, which request), so one line can be followed across services.
- **One bundle for support.** From the page or the tray app, one action collects the logs of every service of the system, the versions, the states and the settings without secrets into one file to send. Nobody goes to each machine (points 7 and 8).
- **The audit log** (who did what, for the customer). In Postgres, one table, written by the management server: who, when, from where, what was changed, the value before and after, and whether it was allowed. Lines are only added, never changed; how long they are kept is a setting. What the tray app changes at a service is reported there too.
- Secrets never reach either log (`scrub`).
- Decided by the lead: these two and no third. A new need (events of cameras, statistics) is data of the product with its own table, not another log.

## 11. Heavy data goes the direct way first; several sites from the start

Decided by the owner: video, audio and archive are not always routed through the management server. A client on the same site as the recording server must not send its video over a management server somewhere else.

- **Direct first.** For live streams, playback and export the client tries the recording server itself. Only when it cannot be reached does the heavy data go through the management server as a relay. The user sees which way is in use (point 2), and a relay that is in use because the direct way failed says why (point 1).
- **The management server stays the place for everything light**: sign-in, configuration, who may see what, where a camera's video is. It tells the client the ways to a recording server (its addresses, in the order to try) and gives it what it needs to be let in there.
- **Several sites.** A system is not one building: recording servers stand at sites, the management server may stand elsewhere, links between sites can be slow or down. A recording server keeps recording and keeps its rules while the management server cannot be reached.
- What this asks of the base: a recording server has more than one address (local, external) and a site it belongs to; a client is recognised at the recording server without asking the management server for every request; a route between services never assumes the other side is near.

## 12. Scale: thousands of devices, a recording server that needs little

- **The system** handles thousands of devices, spread over recording servers.
- **One recording server** handles 200 to 300 cameras, depending on which vision layers run.
- **The measure is Milestone**: with plain motion detection on, its recording server runs a lot of cameras on one machine and takes very little of it. For the simple tasks (recording, motion detection) we reach that.
- What follows for the design, to be measured and not guessed: recording never decodes (the stream is written as it comes); motion detection works on the sub stream (point 4) and does not decode every frame when key frames or a lower rate are enough; the cost of a camera is known as a number (processor, memory, disk per camera) and is part of the statistics (point 9); a test with hundreds of simulated cameras exists before the feature is called done; lists, pages and queries are built for thousands of entries from the first version.

End of the guide.
