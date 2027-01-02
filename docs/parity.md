# Parity matrix

Matrix revision: 16 · Reviewed: 2027-01-02 · App version at review: 0.3.1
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
| Modifiers | functional | `modifier.*` | 1 | eleven kinds |
| Booleans (join, cut, cross) | functional | `object.boolean`, modifier | 4 | closed solids that do not pass through themselves; 411 results had the volume another engine (Manifold) gives |
| Unwrap, seams | functional | `uv.*` | 3 | pieces are moved, turned, scaled, joined and packed by hand or by command; points are pinned, a map is relaxed, and the rest of a piece can follow what is dragged (a pin holds a vertex in every piece it is in); 321 downloaded models were unwrapped, lengths off by 15% in the median |
| Materials with textures | functional | `material.*` | 1 | varnish, sheen, tinted glass and even smoke, checked against known results; no pictures for varnish, sheen or smoke |
| Material nodes | functional | `node.*`, `material.ready` | 1 | nineteen kinds and twelve ready-made materials; the path tracer and the GPU view gave the same numbers for each kind; no groups, no curves; files of other programs get pictures of what they make |
| Nodes to pictures | functional | `object.bake`, `file.export` (`pictures`) | 1 | colour, opacity, roughness, metal, relief and light; a test holds the renders of one material before and after to 3 % on a ball and a box; the twelve ready-made ones were compared by eye; a written file had no error in the glTF validator and opened in three.js; varnish and fuzz become one number, and an OBJ gets the mean roughness and metal |
| Shade, light and detail to pictures | functional | `object.bakeShade`, `object.bakeLight`, `object.bakeDetail`, the window “Make pictures” | 1 | shade by a wall within 0.03 of the exact value; pictures of light within 4 % of the render; the relief taken from waves within 3° of theirs, and from a ball within 6°; a written file had no error in the glTF validator; no cage to say where the finer surface is looked for, and glTF files carry no tangents, so a reader makes its own |
| Lights, cameras, sky | functional | `light.*`, `camera.*`, `world.set`, `world.picture` | 1 | the working view shows no shadows from the sky |
| Units and measuring | functional | `scene.units`, `measure`, `transform.size`, the ruler | 1 | lengths only: angles are always degrees; the ruler's marks are not kept in the scene |
| GPU view | functional | the window | 1 | not tried on a physical GPU |
| Path traced stills, PNG and EXR | functional | `render.image`, `relieve-cli render` | 1 | CPU only |
| Noise removal | functional | `render.set` (`clean`) | 1 | finished pictures only; on one scene of ours the squared error fell 5 to 7 times against a picture of 2048 paths; not compared with other denoisers |
| Creator Home and window controls | experimental | Home, menu and title bar | 0 | Desktop checks on Windows and macOS pending |
| Scene presets and templates | experimental | Creator Home sheets, rendered samples, recent files and return to scene | 1 | Linux launch checked in Spanish at 940 × 620 and 1360 × 860 in both themes. Native macOS and Windows checks pending. |
| Opening files from the file manager | functional | the window | 1 | tried on Linux only |
| Looking for updates | experimental | the window | 1 | 0.1.0 is the first release, so no update has been installed yet |
| `.rel` files, recovery | functional | `file.*` | 2 | |
| glTF and GLB | functional | `file.import`, `file.export` | 4 | 82 downloaded files kept triangles, areas, pictures and texture maps; 1288 written files had no error in the glTF validator (and later one of ours with varnish, sheen and volume); smoke has no place in glTF and is left out |
| OBJ, STL, PLY | functional | `file.import`, `file.export` | 4 | 1206 downloaded files compared with trimesh and plyfile on the way in and out |
| Send to Orbe | functional | `file.sendToOrbe` | 1 | a GLB and a note of where it came from in the project’s `assets`; Orbe 0.3.1 imported three of our scenes with the same number of meshes and materials, a pattern of nodes arriving as a picture; never over a model that did not come from Relieve unless told; animation does not exist yet |
| Sculpting | functional | `sculpt.stroke` (eight brushes, mirrored, inverted), the brushes in the window | 1 | no masks, no brush textures, no pen pressure, no detail that adapts under the brush |
| Even faces for sculpting | functional | `mesh.remesh` | 1 | sharp edges are rounded; the texture map is lost |
| Animation, geometry nodes, simulation, USD, FBX | planned | | 0 | |

## B. Whole jobs

| Job | State |
|---|---|
| Model from a primitive, give it materials and render a still | tried in the window on our own scenes |
| Sculpt a model, make a light one of it and hand it on with its detail | tried in the window with one model of 161 000 faces; the light one of 2 488 opened in three.js with its relief and shade |
| Import a model from another program, edit and export it | import and export tried with 1289 downloaded models, editing them only by script |

## Revision history

- 2027-01-02, revision 16. Checked both scene choices and template previews on Linux in Spanish with fresh profiles.
- 2027-01-02, revision 15. Shared Creator start screen with both scene presets, a sample gallery and recent models.
- 2027-01-02, revision 14. Responsive Home cards, return to scene and Windows caption.

- 2026-12-23, revision 13: models sent straight into a project of Orbe.
- 2026-12-23, revision 12: shade, light and the detail of finer meshes as pictures.
- 2026-12-23, revision 11: sculpting, and meshes made again with even faces.
- 2026-12-23, revision 10: pinning and relaxing in the texture map.
- 2026-12-23, revision 9: nodes to pictures, and lone specks no longer leave squares in cleaned pictures.
- 2026-12-23, revision 8: materials from nodes.
- 2026-12-23, revision 7: the first release, 0.1.0.
- 2026-12-23, revision 6: pictures of the sky all around as light (HDR, EXR, PNG, JPEG).
- 2026-12-22, revision 5: units and measuring, opening files from the file manager, updates.
- 2026-12-22, revision 4: varnish, sheen, tinted glass, smoke and noise removal.
- 2026-12-22, revision 3: the texture map is edited by hand.
- 2026-12-22, revision 2: booleans, seams, and real files compared with other programs.
- 2026-12-22, revision 1: first matrix.
