# Nodalia migration

What Relieve still lacks to be like the rest of Nodalia.

- Accent: `Accent::Relieve` does not exist in nodalia-design; the bronze is set in
  `apps/relieve/src/theme.rs`.
- Fonts: the window uses the engineering suite's IBM Plex.
- macOS: no native menu bar yet.
- Release: macOS and Windows packages are not signed (no certificates); there are no ARM64 builds of
  Linux or Windows. The Windows program has no icon of its own inside.
- The disk image background belongs in nodalia-design (`tools/dmg-background`).
- Thumbnails of scenes in the file manager.
- Languages: English and Spanish only.
- Website page and Nodalia Launcher entry.
