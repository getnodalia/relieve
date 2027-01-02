<div align="center">
  <a href="https://getnodalia.com">
    <img src="https://raw.githubusercontent.com/getnodalia/nodalia-web/main/assets/brand/nodalia-wordmark-badge.svg" width="150" alt="Nodalia">
  </a>
  <br><br>
  <img src="assets/icons/hicolor/512x512/apps/dev.danielmiguelt.Relieve.png" width="192" alt="Relieve">
  <h1>Relieve</h1>
  <p><strong>The 3D application of the Nodalia suite.</strong></p>

  <p>
    <img src="https://img.shields.io/badge/status-early%20stage-orange" alt="Early stage">
    <img src="https://img.shields.io/badge/Rust-native-dea584?logo=rust&logoColor=black" alt="Native Rust">
    <img src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-2ea44f" alt="MIT OR Apache-2.0">
  </p>

  <p>
    <a href="#what-it-does">What it does</a> ·
    <a href="#screenshots">Screenshots</a> ·
    <a href="#download">Download</a> ·
    <a href="#build-and-run">Build</a> ·
    <a href="#layout">Layout</a> ·
    <a href="#license">License</a>
  </p>
</div>

<p align="center">
  <img src="docs/images/relieve-materials-dark.png" width="100%" alt="Relieve in the dark theme with three vases on a board: tools on the left, the scene in the middle, the list of objects and the material of the selected bowl on the right">
</p>

**Relieve** is Nodalia's 3D modelling, materials and rendering application, written in Rust with
engines of its own. Its interface follows the Nodalia Design Language, in English and Spanish, with
no account and no cloud. It is at an early stage: see [what is missing](#not-yet).

[**Relieve 0.3.0**](docs/release-notes/v0.3.0.md) · Return to the current scene from Home with Back. The starter cards adapt to the width of the window.

## Home in this branch

Start from an empty scene or a cube with a light and camera. The first card follows the
choice in Preferences. The tray shows recent files and a **Templates** tab with *Study in
stone* and *Three vases*. With no recent files, the templates appear first. Choose **Back
to scene** to return to the open model without replacing it.

## What it does

- **Modelling.** Ten primitives, edit mode with vertex, edge and face selection, extrude, inset,
  bevel, loop cut, subdivide, fill, bridge, merge, dissolve, move, rotate and scale with axis locks
  and typed amounts.
- **Modifiers** that leave the mesh as it was: subdivision, mirror, array, solidify, bevel,
  displace, deform, smooth, weld, triangulate and boolean.
- **Solids** joined, cut and crossed with each other, at once or as a modifier.
- **Materials and light.** Physically based materials with picture textures, varnish, the sheen of
  cloth, tinted glass and smoke, unwrapping by seams or charts, box, plane or sphere, a texture map
  edited by hand, with points that hold still while the rest follows, lights, cameras
  and a sky, which can be an HDR or EXR picture of a real place.
- **Nodes.** Materials that make their own patterns out of nineteen kinds of nodes, with a picture
  of what each one gives, and twelve ready to use: wood, marble, bricks, rust, leather and more.
  Files for other programs get pictures of what the nodes make.
- **Sculpting.** Eight brushes that follow the surface (draw, clay, inflate, smooth, flatten, pinch,
  crease and grab), mirrored on the sides you choose, and any mesh made again with even faces to
  sculpt on.
- **Light meshes that look fine.** Shade, light and the detail of a finer mesh become pictures on a
  light one, for games, the web and anything else that reads glTF.
- **Real sizes.** Scenes in millimetres, centimetres, metres, inches or feet, a ruler in the view,
  and the area, volume, lengths and angles of what is selected.
- **Views.** A GPU view (solid, material preview) and a path tracer on the CPU for the rendered view
  and for stills in PNG or EXR, which are cleaned of noise.
- **Files.** Its own `.rel`; reads and writes glTF, GLB, OBJ, STL and PLY.
- **To Orbe.** File, Send to Orbe writes the model into the `assets` folder of a project of
  [Orbe](https://github.com/getnodalia/orbe), Nodalia's game engine, which imports it by itself.
  Sending again updates it.
- **From a script.** Every action is a command with an id, which the window, the command line and
  the control channel all run.

## Screenshots

| The texture map of a mesh, edited beside it | A still from the path tracer |
|---|---|
| ![Relieve in the light theme with a bowl unwrapped into two pieces on the left and its mesh on the right](docs/images/relieve-textures-light.png) | ![A green bottle, a blue jar and a clay bowl on a wooden board, in soft light](docs/images/relieve-render-vases.png) |

![Relieve in the dark theme: a marble vase, a red jar and a copper bowl on a round wooden board, and below them the nodes that make the wood](docs/images/relieve-nodes-dark.png)

![Relieve in the light theme: a pumpkin being sculpted, with the brushes on the left and the round brush lying on its skin](docs/images/relieve-sculpt-light.png)

## Not yet

Rigging and animation, simulations, USD and FBX. See
[`ROADMAP.md`](ROADMAP.md) and the [parity matrix](docs/parity.md).

## Download

Packages are on the [releases page](https://github.com/getnodalia/relieve/releases/latest). None is
signed with a developer certificate, so the first start asks you to confirm.

| System | File | Notes |
|---|---|---|
| Linux x86_64 | `relieve-<version>-linux-x86_64.AppImage` | Make it executable and run it. |
| | `.deb`, `.rpm`, `.tar.gz` of the same name | `sudo apt install ./relieve-<version>-linux-x86_64.deb`, `sudo dnf install ./relieve-<version>-linux-x86_64.rpm`, or unpack the tarball. |
| macOS | `relieve-<version>-macos-universal.dmg` | Intel and Apple silicon. Ad hoc signed, not notarized: open the app with right click, Open. |
| Windows x64 | `relieve-<version>-windows-x64.msi` | SmartScreen warns on the first start (More info, Run anyway). |
| | `relieve-<version>-windows-x64-portable.zip` | Unpack anywhere. |

Each has the application and the `relieve-cli` command. Checksums are in `SHA256SUMS` (Linux),
`SHA256SUMS-macos` and `SHA256SUMS-windows`.

## Build and run

```bash
cargo run --release -p relieve                       # the application
cargo run --release -p relieve-cli -- commands       # everything a script can do
cargo run --release -p relieve-cli -- render sample:vases vases.png
cargo xtask ci                                       # format, lints, tests, layers, assets
```

On Linux the build needs the development packages of xkbcommon, Wayland, X11 and D-Bus.

## Layout

| Path | What it does |
|---|---|
| `crates/mesh` | Polygon meshes, their editing, modifiers and unwrapping |
| `crates/scene` | Objects, materials, lights, cameras and the `.rel` file |
| `crates/io` | glTF, GLB, OBJ, STL and PLY |
| `crates/render` | The path tracer |
| `crates/engine` | The session: selection, history and every command |
| `crates/viewport` | The GPU view |
| `apps/relieve`, `apps/relieve-cli` | The window and the command line |

## License

`MIT OR Apache-2.0`. See [`LICENSE-MIT`](LICENSE-MIT) and [`LICENSE-APACHE`](LICENSE-APACHE). Pictures and their sources are in [`ATTRIBUTION.md`](ATTRIBUTION.md).
