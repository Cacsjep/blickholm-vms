// Reading something again and again while a view shows it.

/**
 * `load()` is asked at once and every `every` milliseconds while the page is seen; `show(value)` gets what came, `fail(problem)`
 * why nothing came. Gives `{ again(), stop() }`.
 */
export function follow(load, { every, show, fail }) {
  let timer = null;
  let isStopped = false;
  /** An answer to an older question is not shown over a newer one. */
  let asked = 0;

  async function again() {
    clearTimeout(timer);
    asked += 1;
    const mine = asked;
    let done;
    try {
      const value = await load();
      done = () => show(value);
    } catch (problem) {
      done = () => fail(problem);
    }
    if (isStopped || mine !== asked) return;
    done();
    if (!isStopped && !document.hidden) timer = setTimeout(again, every);
  }

  const seen = () => { if (!document.hidden) again(); };
  document.addEventListener('visibilitychange', seen);
  again();
  return {
    again,
    stop() {
      isStopped = true;
      clearTimeout(timer);
      document.removeEventListener('visibilitychange', seen);
    },
  };
}
