# Relieve

Relieve is Nodalia's 3D modelling, materials and rendering application, written in Rust with
engines of its own. Its interface follows the Nodalia Design Language, in English and Spanish.

It is in early development: there is no release yet.

## What works today

- **Modelling.** Ten primitives, edit mode with vertex, edge and face selection, extrude, inset,
  bevel, loop cut, subdivide, fill, bridge, merge, dissolve, move, rotate and scale with axis locks
  and typed amounts.
- **Modifiers** that leave the mesh as it was: subdivision, mirror, array, solidify, bevel,
  displace, deform, smooth, weld, triangulate and boolean.
- **Solids** joined, cut and crossed with each other, at once or as a modifier.
- **Materials and light.** Physically based materials with picture textures, varnish, the sheen of
  cloth, tinted glass and smoke, unwrapping by seams or charts, box, plane or sphere, a texture map
  edited by hand, lights, cameras and a sky, which can be an HDR or EXR picture of a real place.
- **Real sizes.** Scenes in millimetres, centimetres, metres, inches or feet, a ruler in the view,
  and the area, volume, lengths and angles of what is selected.
- **Views.** A GPU view (solid, material preview) and a path tracer on the CPU for the rendered view
  and for stills in PNG or EXR, which are cleaned of noise.
- **Files.** Its own `.relieve`; reads and writes glTF, GLB, OBJ, STL and PLY.
- **From a script.** Every action is a command with an id, which the window, the command line and
  the control channel all run.

## Not yet

Sculpting, rigging and animation, node editors, simulations, USD and FBX. See
[`ROADMAP.md`](ROADMAP.md) and the [parity matrix](docs/parity.md).

## Running it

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
| `crates/scene` | Objects, materials, lights, cameras and the `.relieve` file |
| `crates/io` | glTF, GLB, OBJ, STL and PLY |
| `crates/render` | The path tracer |
| `crates/engine` | The session: selection, history and every command |
| `crates/viewport` | The GPU view |
| `apps/relieve`, `apps/relieve-cli` | The window and the command line |

Licence: MIT OR Apache-2.0. Pictures and their sources are in [`ATTRIBUTION.md`](ATTRIBUTION.md).
