# Relieve

Relieve is Nodalia's 3D modelling and rendering application, written in Rust with engines of its
own. It is at its very beginning: what exists today are the engines, without a window yet.

| Crate | What it does |
|---|---|
| `relieve-mesh` | Polygon meshes: primitives, extrude, inset, bevel, loop cut, subdivision, UVs, modifiers |
| `relieve-scene` | Objects, materials, lights, cameras, and the `.relieve` file |
| `relieve-io` | Reads and writes glTF, GLB, OBJ, STL and PLY |
| `relieve-render` | A path tracer on the CPU, with PNG and EXR output |

```bash
cargo test --workspace
```

Licence: MIT OR Apache-2.0.
