# Dependencies

The rules of `AGENTS.md` 5.4 in full. They hold for people and agents alike.

- **A new dependency is the last resort**: first the standard library, then a crate already in `Cargo.lock`, then a few lines of our own (not for cryptography, TLS or parsers of hostile input). It comes in a change of its own: what for, why not without it, licence, maintainer, what it brings (`cargo tree -p <crate>`), what it adds to the build time, whether it has a `build.rs` or is a procedural macro. The owner decides.
- Check that the package is real and the right one: follow the link from the project's repository to the registry, not a search.
- Lock files are committed and never edited by hand; cargo runs with `--locked`. Only crates.io and registry.npmjs.org. A version is taken when it has been out for 7 days (`.cargo\config.toml`).
- npm: `ignore-scripts` on, `npm ci --ignore-scripts`, exact versions. The page itself takes no npm package.
- Licences of what ships: MIT, BSD, ISC, Apache-2.0, Zlib, Unicode. Anything else: ask. No GPL. The one exception, decided by the owner: FFmpeg under LGPL 2.1 or later, as our own build (`tools\ffmpeg\`), loaded at run time and shipped with its licence and source.
- CI reports known holes (`cargo audit`) and every dependency a change adds.

End of the guide.
