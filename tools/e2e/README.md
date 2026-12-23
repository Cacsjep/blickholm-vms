# End-to-end test of the page

`run.mjs` proves the real web page against the real services, without a person: it goes through the first set-up, creates the administrator, signs out, is refused with a wrong password, signs in, sees a recording server that waits, accepts it, and asks the recording server whether it knows. Then it adds a simulated camera (`bh-sim-device`) in the wizard, finds it in the tree, sees it live, asks whether the recording server sees its motion and recorded it, and sees a recorded picture and the timeline in the archive. After each step in the page it takes a picture.

It has no npm package and no build step. The steps in the page are in `lib/story.mjs` and `lib/camera-story.mjs`; the texts it looks for come from `web/lang/en.json`.

## What it needs

- Node.js 22 or newer.
- Docker, running. Postgres runs in it as the container `bh-e2e-pg-<letters>`, with the letters of the run's temporary folder `bh-e2e-<letters>`, reachable from this computer only.
- Chrome, Chromium or Edge, else the `chrome-headless-shell` of Puppeteer or Playwright. `BH_E2E_CHROME` names another one. With the normal Chrome, under an account that has certificates of its own, the test is also the proof that a browser is not asked for a certificate: Chrome would wait for a choice and the first step would fail. The browser has to decode H.264, which some builds of Chromium cannot.
- The debug builds: `cargo build --locked -p bh-management -p bh-recording -p bh-worker -p bh-ctl -p bh-sim-device`. A release build does not work, because `BH_TEST_LOCAL_ADMIN` and `BH_DEBUG_CHANNEL` exist in debug builds only.
- Another system may run on the same computer, installed or left by `--keep`. Each run has free network ports, a data folder, a container and a local channel of its own: `BH_DEBUG_CHANNEL` puts a random suffix into the channel's name for everything the run starts. The test looks first and stops when a service answers there all the same, which means that the build is too old to know the variable.
- For motion found in the pictures: FFmpeg 6 or 7 as shared libraries, which `bh-worker` loads. `BH_FFMPEG_DIR` names their folder and is passed on to the services; without it `ffmpeg` beside the program (Windows) or the system (Linux) is searched. Without FFmpeg the recording server guesses motion from the sizes of the frames, and the test still passes: the line of the step "see motion" says which of the two decided, and why. With `BH_E2E_PICTURES=1`, as in CI, the step fails unless pictures decide.
- On Linux the folder `/run/blickholm-vms`, writable: `sudo install -d -o "$USER" /run/blickholm-vms`.

## How to run it

```
node tools/e2e/run.mjs [--keep] [--shots <folder>] [--target <build folder>]
```

- `--shots`: where all pictures go, also that of a failure. Choose a folder outside the repository.
- `--target`: the build folder; without it `CARGO_TARGET_DIR`, else `target`.
- `--keep`: leaves everything running, the simulated camera too, and prints what runs, its `BH_DEBUG_CHANNEL` (set it to reach the services with `bh-ctl`), and one line that ends all of it. The process named for the camera holds its input open: the camera ends with it. On Windows cargo cannot replace programs that run: to go on building meanwhile, copy the five programs to `<folder>\debug\` and keep a run made with `--target <folder>`.

Exit code 0: passed. 1: failed, or something could not be cleaned up. 64: wrong usage.

A failure says what was expected and what was there, and shows the errors of the page, what Chrome has open, the last protocol messages (names only) and the last log lines of the services and of Chrome.

## What it leaves behind

Nothing: services, simulated camera, Chrome, container and temporary folder are removed, also after a failure and after Ctrl+C. The exceptions are the pictures in `--shots`, the pictures of a failed run without `--shots` (the path is printed), and the image `postgres:16-alpine` in Docker, so that the next run does not load it again. A run that was killed may leave its container: a later run removes it once the run's temporary folder is deleted. A container whose folder is still there is never touched.

The pictures of a failed run lie in `bh-e2e-<letters>` in the temporary folder of the system: delete that folder when you have looked at them.
