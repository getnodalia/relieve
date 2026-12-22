# Parity matrix

Matrix revision: 1 · Reviewed: 2026-12-22 · App version at review: 0.1.0-dev
Method version: 1 · Targets: Blender (its user manual); no file or screen of it was compared
Platforms verified: Linux (software rendering, no physical GPU)

## Method

A, functional coverage: which of the capabilities below exist, can be reached and are tested.
B, readiness for real work: which whole jobs have been finished end to end.
C, evidence: 0 none, 1 our own synthetic tests, 2 round trip of files we wrote, 3 files from other
programs, 4 an independent reference. No percentages are claimed at this revision.

## A. Functions

| Feature | State | Reached by | Evidence | Limits |
|---|---|---|---|---|
| Primitives | functional | `object.add` | 1 | ten kinds |
| Selection (parts, loops, grow, linked) | functional | `select.*` | 1 | no box select by script |
| Extrude, inset, loop cut, merge, dissolve, bridge, fill | functional | `mesh.*` | 1 | |
| Bevel | functional | `mesh.bevel` | 1 | edges only, not vertices |
| Subdivision (Catmull-Clark) | functional | `mesh.subdivide`, modifier | 1 | no creases |
| Modifiers | functional | `modifier.*` | 1 | no booleans |
| Unwrap | experimental | `uv.unwrap` | 1 | no seams, no UV editor |
| Materials with textures | functional | `material.*` | 1 | no nodes, clear coat or volumes |
| Lights, cameras, sky | functional | `light.*`, `camera.*`, `world.set` | 1 | no environment pictures |
| GPU view | functional | the window | 1 | not tried on a physical GPU |
| Path traced stills, PNG and EXR | functional | `render.image`, `relieve-cli render` | 1 | CPU only, no denoising |
| `.relieve` files, recovery | functional | `file.*` | 2 | |
| glTF and GLB | experimental | `file.import`, `file.export` | 2 | not opened in another program yet |
| OBJ, STL, PLY | experimental | `file.import`, `file.export` | 2 | not opened in another program yet |
| Booleans, sculpting, animation, nodes, simulation, USD, FBX | planned | | 0 | |

## B. Whole jobs

| Job | State |
|---|---|
| Model from a primitive, give it materials and render a still | tried in the window on our own scenes |
| Import a model from another program, edit and export it | not tried with other programs' files |

## Revision history

- 2026-12-22, revision 1: first matrix.
