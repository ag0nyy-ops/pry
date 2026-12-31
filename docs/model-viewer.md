<!-- pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE -->
# 3D viewer (v0.6, part 3)

| Format | Read by |
| --- | --- |
| gltf, glb | `gltf` crate: the default scene, node transforms applied, triangle primitives, base colour per material |
| obj | `tobj`: triangulated, diffuse colour from the .mtl when there is one |
| stl (ascii and binary) | `stl_io` |
| ply (ascii, binary little and big endian) | pry: vertex x/y/z, face lists of any size |
| off | pry |
| 3mf | pry: the `.model` part's meshes. Build transforms are ignored (objects are usually placed already) |

fbx, blend, dae, 3ds, x3d, wrl, bvh, abc, usd/usda/usdc/usdz aren't read yet. They open as text or hex.

## View

- The model is centred and scaled to fit, lit by one directional light plus ambient, with flat shading (face normals). The background is black.
- **Drag** orbits, the **wheel** zooms, **double-click** resets. The bar shows `zoom − view +` (the value resets) and `reset`.
- Info line: `N triangles · format`. At most 4,000,000 triangles are kept, and the line says how many the file had when it's cut.
- **Rendering:** on the GPU through egui's paint callback, into pry's own framebuffer with a 24-bit depth buffer, then blitted into the window. The window itself has no depth buffer, so its startup and every other viewer are unchanged. GPU buffers of closed models are freed on the GL thread on the next frame, so a resident pry doesn't collect them.

## macOS

SceneKit (`SCNView`) loads obj, stl, ply, usd and gltf (via Model I/O) natively. Match the controls and the info line.
