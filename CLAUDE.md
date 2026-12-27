# Working on SprockyCAD

Rules for whoever is building this, person or agent. The maintainer asks for
features and reviews them; they do not edit code.

## How a feature ships

1. Build it on a branch named `preview/<name>`, cut from `main`.
2. Push. CI builds every platform and publishes the channel `preview/<name>`.
   The maintainer tries it with `sprocky channel preview/<name>` and
   `sprocky update`.
3. When they say so, merge to `main`, bump the version in `Cargo.toml`, push.

Run `cargo test --release` and read its result before every push. CI runs the
same tests, and a failing one cancels the release.

## Every feature comes with its words and pictures

A preview is not finished until the same branch also carries:

- **Docs.** The page in `docs/` that covers the area (`AI.md`, `ASSEMBLIES.md`,
  `AGENTS.md`, `DESIGN.md`), or a new one. If agents can use the feature, the
  tool descriptions and guide in `crates/sprocky-ai/src/tools.rs` too.
- **README.** The feature list, and the "How it got here" and "What's next"
  tables when the feature belongs in them.
- **Website.** `site/index.html`, with new or retaken screenshots in
  `site/img/`. The site is published from `site/` when the branch reaches
  `main` (`.github/workflows/site.yml`), so it never describes something that
  is only in a preview. The README's pictures are served from there too.

Screenshots are taken from the real app in screenshot mode
(`SPROCKY_DEMO=<name> SPROCKY_SHOT=<file>`), never drawn. Retake any picture
that shows interface the feature changed. Say what a picture stages, if it
stages anything.

Write for the person using the program: what it does and how to use it, in
plain words. Do not describe something as working unless it was run.

## Also

- Commits are authored as the maintainer (`2904nando`, GitHub no-reply address).
- An unexpected error must never close the program or lose work.
- Report what was checked and what was not.
