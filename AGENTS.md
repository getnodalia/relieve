# Relieve: instructions for agents

Engineering rules for every Nodalia repository: [getnodalia/foundation](https://github.com/getnodalia/foundation)
([engineering](https://github.com/getnodalia/foundation/blob/main/standards/engineering.md),
[CI](https://github.com/getnodalia/foundation/blob/main/standards/ci.md),
[security](https://github.com/getnodalia/foundation/blob/main/standards/security.md),
[dependencies](https://github.com/getnodalia/foundation/blob/main/standards/dependencies.md),
[NDL](https://github.com/getnodalia/foundation/blob/main/standards/ndl.md)).

## What this is

Nodalia's 3D modelling, materials and rendering application, in Rust with engines of its own.
egui/eframe with `nodalia-theme`; no web view. App ID `dev.danielmiguelt.Relieve`, accent
`#96612F`. `README.md` says what runs today and `ROADMAP.md` what does not exist yet; planned
features are never described as existing.

## Architecture

mesh, scene, io and render, engine, viewport, then the two apps. A crate depends only on crates
below it, and only the window uses egui, eframe, winit or rfd (`cargo xtask layers`). Anything the
command line also needs belongs in a crate, not in the window.

## Build and test

```bash
cargo xtask ci     # fmt, clippy -D warnings, tests, layers, assets
```

## Rules

- **Never crash.** No `unwrap`, `expect`, `panic!`, `todo!`, `unimplemented!`, `unreachable!` or
  `unsafe` outside tests. Files and parameters from outside are hostile: return errors, cap sizes
  and iterations, check indices.
- **Everything is a command.** What a person can do is a command by id in `crates/engine`;
  programmatic calls never open dialogs. A new command is covered by the junk-parameter test.
- **A mesh stays valid** after every operation (`Mesh::check`).
- **Clean room.** Learn from public papers, specifications and documentation. Never read or copy
  Blender's source or any other GPL code.
- **Words** go through `i18n::tr` with their Spanish in `apps/relieve/src/es.tsv`; colours come
  from the theme's tokens.
- **Assets** get a row in `ATTRIBUTION.md` in the same change. New sources carry
  `// SPDX-License-Identifier: MIT OR Apache-2.0`.
- **NDL.** Window controls are drawn on Linux only; the menu holds Preferences, Keyboard shortcuts
  and About; light or dark is chosen only in Preferences. Missing pieces go to nodalia-design.
- UI changes come with light and dark screenshots of the running app.
- Conventional commits. `main` changes only through pull requests.

## Release

A pull request that sets `[workspace.package] version` to a release version and adds
`docs/release-notes/vX.Y.Z.md` (format in that folder's README) releases it when it merges:
`release-auto.yml` tags it, `release-{linux,macos,windows}.yml` package it with `packaging/`, and it
is published. Nobody pushes a tag. Versions are SemVer; `main` carries a `-dev` one in between.

## Scene conventions

Z is up, lengths are metres, the frame is right handed. Cameras and lights look along their own
−Z with +Y up. Colours are linear sRGB, rotations are Euler angles applied X, then Y, then Z.

## Parity

A pull request that adds or fixes a feature updates `docs/parity.md` in the same change
(Foundation's [schema](https://github.com/getnodalia/foundation/blob/main/standards/parity-matrix-schema.md)).
