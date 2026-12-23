// The recordings of all cells on one clock. The clock is here and nowhere else: the players get the time and
// draw what belongs to it. It starts when every camera has its first picture, or after a moment.

/** The speeds of the dial. */
export const SPEEDS = [0.25, 0.5, 1, 2, 4, 8, 16, 32];
/** Up to these speeds every picture is shown, above them only the start points. */
const ALL_UP_TO = { forward: 4, backward: 1 };
/** So long the clock waits for a slow camera. */
const PATIENCE = 2000;
/** While the timeline is dragged: at most ten jumps a second, fewer when pictures take longer. */
const OFTEN = 100;
const SELDOM = 400;
/** The hand rests for this long: the exact picture is wanted. */
const RESTS = 200;
/** How long a step waits for its picture. */
const STEP_WAITS = 3000;
/** Behind by this much (microseconds, at normal speed) for this long (ms): the computer is too slow. */
const BEHIND = 1_000_000;
const SLOW_FOR = 2000;
/** What was recorded in the last seconds may still be in memory. */
export const NEWEST = 10_000;

const micros = (ms) => Math.round(ms * 1000);

export class Session {
  #players = [];
  #time;
  #at = performance.now();
  /** Negative is backward, 0 is standing. */
  #speed = 0;
  #isWaiting = false;
  #waitsSince = 0;
  /** What the players are sending: `{ isBack, keys }`, or null after a jump. */
  #stream = null;
  #drag = null;
  #step = null;
  #slowSince = null;
  #keysOnly = false;
  #repaint = 0;
  #changed;
  #painted;
  #tooSlow;

  /**
   * `time`: where it begins, in milliseconds since 1970. `changed()` runs when it plays, stands or has
   * another speed, `painted()` with every repaint, `tooSlow()` when it goes on with fewer pictures.
   */
  constructor({ time, changed, painted, tooSlow }) {
    this.#time = Math.min(time, Date.now() - NEWEST);
    this.#changed = changed;
    this.#painted = painted;
    this.#tooSlow = tooSlow;
    this.#repaint = requestAnimationFrame(this.#frame);
  }

  /** The time in milliseconds since 1970. */
  now = () => (this.#isRunning ? this.#time + (performance.now() - this.#at) * this.#speed : this.#time);

  /** The same for the players, in microseconds. */
  clock = () => micros(this.now());

  get speed() { return this.#speed; }
  get isPlaying() { return this.#speed !== 0; }
  get #isRunning() { return this.#speed !== 0 && !this.#isWaiting && !this.#drag; }

  add(player) {
    this.#players.push(player);
    if (this.#stream) player.play(this.#stream.isBack, this.#stream.keys);
    else player.goto(false);
  }

  remove(player) {
    this.#players = this.#players.filter((one) => one !== player);
  }

  /** Goes to a time. Not `exact`: the timeline is being dragged and more follows. */
  seek(time, exact = true) {
    this.#stand(Math.min(time, Date.now()));
    this.#step = null;
    this.#keysOnly = false;
    if (!exact) {
      this.#drag = { ...(this.#drag ?? { sentAt: 0 }), movedAt: performance.now(), isSent: false, isExact: false };
      return;
    }
    const isThere = this.#drag?.isExact && this.#drag.time === this.#time;
    this.#drag = null;
    if (this.#speed) this.#start();
    else if (!isThere) this.#goto(false);
  }

  /** `speed` is negative for backward. */
  play(speed) {
    this.#stand(this.now());
    this.#step = null;
    this.#speed = speed;
    const isBack = speed < 0;
    const keys = this.#needsKeys();
    if (this.#stream?.isBack !== isBack || this.#stream.keys !== keys) this.#start();
    this.#changed();
  }

  pause() {
    this.#stand(this.now());
    this.#speed = 0;
    this.#isWaiting = false;
    this.#changed();
  }

  /** One picture of `player` on (1) or back (-1); the others go with it. */
  step(direction, player) {
    if (this.#step) return;
    if (this.#speed) this.pause();
    const isBack = direction < 0;
    const isHere = !this.#stream && !isBack && player.next(false, this.clock()) !== null;
    if (!isHere && (this.#stream?.isBack !== isBack || this.#stream.keys)) {
      this.#stream = { isBack, keys: false };
      for (const one of this.#players) one.play(isBack, false);
    }
    this.#step = { isBack, player, until: performance.now() + STEP_WAITS };
  }

  stop() {
    cancelAnimationFrame(this.#repaint);
    this.#players = [];
  }

  #stand(time) {
    this.#time = time;
    this.#at = performance.now();
  }

  #needsKeys() {
    return this.#keysOnly || Math.abs(this.#speed) > ALL_UP_TO[this.#speed < 0 ? 'backward' : 'forward'];
  }

  #goto(keys) {
    this.#stream = null;
    for (const player of this.#players) player.goto(keys);
  }

  #start() {
    this.#stream = { isBack: this.#speed < 0, keys: this.#needsKeys() };
    this.#isWaiting = true;
    this.#waitsSince = performance.now();
    this.#slowSince = null;
    for (const player of this.#players) player.play(this.#stream.isBack, this.#stream.keys);
  }

  #frame = () => {
    this.#repaint = requestAnimationFrame(this.#frame);
    const active = this.#players.filter((player) => player.isActive);
    this.#dragged(active);
    this.#wait(active);
    if (this.#isRunning) this.#passGap(active);
    // The recordings of the present are not all on the disk yet.
    if (this.#isRunning && this.#speed > 0 && this.now() > Date.now()) this.pause();
    const now = this.clock();
    const rate = this.#isRunning ? this.#speed : 0;
    for (const player of this.#players) player.tick(now, rate);
    this.#stepped();
    this.#watchSpeed(active);
    this.#painted();
  };

  /** A jump to a start point now and then, and the exact picture when the hand rests. */
  #dragged(active) {
    const drag = this.#drag;
    if (!drag) return;
    const now = performance.now();
    if (!drag.isSent) {
      const since = now - drag.sentAt;
      if (since < OFTEN || (since < SELDOM && active.some((player) => !player.isSettled))) return;
      Object.assign(drag, { isSent: true, sentAt: now });
      this.#goto(true);
    } else if (!drag.isExact && now - drag.movedAt > RESTS) {
      Object.assign(drag, { isExact: true, time: this.#time });
      this.#goto(false);
    }
  }

  #wait(active) {
    if (!this.#speed) return;
    // Without any camera there is nothing the clock could be of.
    if (!active.length) {
      if (!this.#isWaiting) {
        this.#stand(this.now());
        this.#isWaiting = true;
      }
      this.#waitsSince = performance.now();
      return;
    }
    if (!this.#isWaiting) return;
    if (!active.every((player) => player.isReady) && performance.now() - this.#waitsSince < PATIENCE) return;
    this.#stand(this.#time);
    this.#isWaiting = false;
  }

  /** Where none of the cameras has recordings, the clock goes on to where the first one has. */
  #passGap(active) {
    const now = this.clock();
    const gaps = active.map((player) => player.gap(now));
    if (gaps.some((to) => to === null)) return;
    const to = this.#speed > 0 ? Math.min(...gaps) : Math.max(...gaps);
    if (Number.isFinite(to)) {
      this.#stand(to / 1000);
    } else {
      this.pause();
      // Playing on asks again: more may be recorded by then.
      this.#stream = null;
    }
  }

  #stepped() {
    if (!this.#step) return;
    const { isBack, player, until } = this.#step;
    const to = player.next(isBack, this.clock());
    if (to !== null) this.#stand(to / 1000);
    else if (performance.now() < until && player.isActive && !player.isAtEnd) return;
    this.#step = null;
  }

  /** A decoder that does not keep up shows ever older pictures; with start points alone it does. */
  #watchSpeed(active) {
    if (!this.#isRunning || this.#stream.keys) return;
    const now = this.clock();
    const isSlow = active.some((player) => player.isBehind(now, BEHIND * Math.max(1, this.#speed)));
    if (!isSlow) this.#slowSince = null;
    else this.#slowSince ??= performance.now();
    if (this.#slowSince === null || performance.now() - this.#slowSince < SLOW_FOR) return;
    this.#keysOnly = true;
    this.#stand(this.now());
    this.#start();
    this.#tooSlow();
  }
}
