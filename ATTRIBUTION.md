# Attribution

Every asset in this repository, with its author, source and licence. Code is `MIT OR Apache-2.0`
(`LICENSE-MIT`, `LICENSE-APACHE`); third-party Rust crates keep their own licences.
`cargo xtask assets` fails for a picture or a font that has no row here.

| Path | What | Author | Source | Licence |
|---|---|---|---|---|
| `assets/icons/relieve-portrait-1024.png`, `assets/icons/relieve*.png`, `assets/icons/relieve*.svg`, `assets/icons/relieve.ico` | App icon: Albrecht Dürer (1471–1528), who taught how to draw bodies in space, cut out in black and white on Relieve's bronze | Nodalia, from the woodcut *Portrait of Dürer* by Erhard Schön (early 16th century) | [The Met, object 388467](https://www.metmuseum.org/art/collection/search/388467), Open Access; SHA-256 of the file used `efdf9e3989f721fcb0d00eee141882081ecc1d4c34e24a9bfe74c2eed19be678`; made with nodalia-design `tools/app-portrait` | Woodcut: CC0 1.0. Artwork: `MIT OR Apache-2.0` |
| `assets/icons/hicolor/*/apps/dev.danielmiguelt.Relieve.*` | The same icon at each size, on the Colloid application grid | Nodalia | made from the artwork above with `tools/app-portrait/icon-set.py` | `MIT OR Apache-2.0` |
| `assets/splash/melencolia-i.jpg` | The picture of the loading banner: *Melencolia I*, 1514 | Albrecht Dürer | [The Met, object 336228](https://www.metmuseum.org/art/collection/search/336228), Open Access; SHA-256 of the file used `ea8e4a7d78d56d7b1bfec95c640470a3a768b3f0f9d7bdb520c402791c27a330`; cropped to the plate, greyscale, 1080 px wide | CC0 1.0 |

No other asset files are committed. Interface icons, colours and the window controls are drawn by
`nodalia-theme`, from [nodalia-design](https://github.com/getnodalia/nodalia-design) (MIT). The
sample scenes and their materials are made by the program itself. Interface text is IBM Plex, inside
`nodalia-theme` (SIL Open Font License 1.1).
