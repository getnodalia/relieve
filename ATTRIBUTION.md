# Attribution

Every asset in this repository, with its author, source and licence. Code is `MIT OR Apache-2.0`
(`LICENSE-MIT`, `LICENSE-APACHE`); third-party Rust crates keep their own licences.
`cargo xtask assets` fails for a picture or a font that has no row here.

| Path | What | Author | Source | Licence |
|---|---|---|---|---|
| `assets/icons/relieve*.png`, `assets/icons/relieve*.svg` | App icon: Michelangelo Buonarroti (1475–1564), who carved figures out of the block, drawn in four flat tones in front of a block of stone | Nodalia, from the painting *Michelangelo Buonarroti* attributed to Daniele da Volterra (about 1545) | [The Met, object 436771](https://www.metmuseum.org/art/collection/search/436771), Open Access; SHA-256 of the file used `f788b61784620bbd399d5d46643787cf65a5dab02ff19b4f3b83f0506e4a89e4`; drawn with nodalia-design `tools/app-icon` | Painting: CC0 1.0. Artwork: `MIT OR Apache-2.0` |
| `assets/icons/hicolor/*/apps/dev.danielmiguelt.Relieve.*` | The same icon at each size, on the Colloid application grid | Nodalia | drawn from `assets/icons/relieve-linux.svg` | `MIT OR Apache-2.0` |
| `assets/app-icon/relieve.ico`, `assets/app-icon/relieve.icns` | The same icon for Windows and macOS | Nodalia | made from `assets/icons/relieve-1024.png` by `packaging/icons.sh` | `MIT OR Apache-2.0` |
| `packaging/macos/dmg/background.svg`, `packaging/macos/dmg/background.tiff`, `packaging/macos/dmg/dmg-layout.DS_Store` | The window of the macOS disk image: a ball that is half mesh and half finished, and three materials. The lettering is outlined from Sora | Nodalia | original work, drawn by `packaging/macos/dmg/draw_background.py` and `generate.py`; Sora from [nodalia-design](https://github.com/getnodalia/nodalia-design) | `MIT OR Apache-2.0`; Sora `OFL-1.1` |
| `assets/splash/melencolia-i.jpg` | The picture of the loading banner: *Melencolia I*, 1514 | Albrecht Dürer | [The Met, object 336228](https://www.metmuseum.org/art/collection/search/336228), Open Access; SHA-256 of the file used `ea8e4a7d78d56d7b1bfec95c640470a3a768b3f0f9d7bdb520c402791c27a330`; cropped to the plate, greyscale, 1080 px wide | CC0 1.0 |
| `docs/images/*.png` | Pictures of Relieve and a still it rendered, of its own sample scene | Nodalia | taken from the running program | `MIT OR Apache-2.0` |

No other asset files are committed. Interface icons, colours and the window controls are drawn by
`nodalia-theme`, from [nodalia-design](https://github.com/getnodalia/nodalia-design) (MIT). The
sample scenes and their materials are made by the program itself. Interface text is IBM Plex, inside
`nodalia-theme` (SIL Open Font License 1.1).
