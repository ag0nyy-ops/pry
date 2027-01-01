// pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
//! The 3D viewer (v0.6): gltf/glb, obj, stl, ply, off and 3mf. Spec:
//! docs/model-viewer.md.
//!
//! Models load on the open thread into one flat triangle list (position,
//! face normal, colour), centred and scaled to fit. The view renders it on
//! the GPU through egui's paint callback, into its own framebuffer with a
//! depth buffer, then copies that into the window. The window itself has no
//! depth buffer, so opening other files costs exactly what it did before.

use std::path::Path;
use std::sync::{Arc, Mutex};

/// At most this many triangles are kept (about 330 MB of vertices).
pub const MAX_TRIANGLES: usize = 4_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Gltf,
    Obj,
    Stl,
    Ply,
    Off,
    ThreeMf,
}

impl Kind {
    pub fn from(found: &str, ext: &str) -> Option<Kind> {
        Some(match ext.to_ascii_lowercase().as_str() {
            "gltf" | "glb" => Kind::Gltf,
            "obj" => Kind::Obj,
            "stl" => Kind::Stl,
            "ply" => Kind::Ply,
            "off" => Kind::Off,
            "3mf" => Kind::ThreeMf,
            _ if found == "glb" => Kind::Gltf,
            _ => return None,
        })
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::Gltf => "gltf",
            Kind::Obj => "obj",
            Kind::Stl => "stl",
            Kind::Ply => "ply",
            Kind::Off => "off",
            Kind::ThreeMf => "3mf",
        }
    }
}

/// A loaded model: 9 floats per vertex (position, normal, colour), three
/// vertices per triangle, already centred on 0 with radius 1.
pub struct Mesh {
    pub verts: Vec<f32>,
    pub triangles: usize,
    /// Triangles in the file, when more than were kept.
    pub cut_at: Option<usize>,
}

const GREY: [f32; 3] = [0.82, 0.82, 0.82];

struct Builder {
    tris: Vec<([[f32; 3]; 3], [f32; 3])>,
    total: usize,
}

impl Builder {
    fn new() -> Builder {
        Builder { tris: Vec::new(), total: 0 }
    }

    fn add(&mut self, a: [f32; 3], b: [f32; 3], c: [f32; 3], color: [f32; 3]) {
        self.total += 1;
        if self.tris.len() < MAX_TRIANGLES && [a, b, c].iter().all(|p| p.iter().all(|v| v.is_finite())) {
            self.tris.push(([a, b, c], color));
        }
    }

    /// Fans a polygon into triangles.
    fn polygon(&mut self, pts: &[[f32; 3]], color: [f32; 3]) {
        for i in 1..pts.len().saturating_sub(1) {
            self.add(pts[0], pts[i], pts[i + 1], color);
        }
    }

    fn finish(self) -> Result<Mesh, String> {
        if self.tris.is_empty() {
            return Err("no triangles in the model".into());
        }
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        for (t, _) in &self.tris {
            for p in t {
                for k in 0..3 {
                    lo[k] = lo[k].min(p[k]);
                    hi[k] = hi[k].max(p[k]);
                }
            }
        }
        let centre = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0, (lo[2] + hi[2]) / 2.0];
        let radius = (0..3).map(|k| (hi[k] - lo[k]) / 2.0).fold(0.0f32, |a, b| a.hypot(b)).max(1e-9);
        let mut verts = Vec::with_capacity(self.tris.len() * 27);
        for (t, c) in &self.tris {
            let p: Vec<[f32; 3]> = t.iter().map(|v| [(v[0] - centre[0]) / radius, (v[1] - centre[1]) / radius, (v[2] - centre[2]) / radius]).collect();
            let n = normal(p[0], p[1], p[2]);
            for v in &p {
                verts.extend_from_slice(v);
                verts.extend_from_slice(&n);
                verts.extend_from_slice(c);
            }
        }
        let triangles = self.tris.len();
        Ok(Mesh { verts, triangles, cut_at: (self.total > triangles).then_some(self.total) })
    }
}

fn normal(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> [f32; 3] {
    let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
    let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    if l > 0.0 {
        [n[0] / l, n[1] / l, n[2] / l]
    } else {
        [0.0, 0.0, 1.0]
    }
}

pub fn load(path: &Path, kind: Kind) -> Result<Mesh, String> {
    let mut b = Builder::new();
    match kind {
        Kind::Gltf => gltf_mesh(path, &mut b)?,
        Kind::Obj => {
            let mut obj = std::io::BufReader::new(std::fs::File::open(path).map_err(|e| e.to_string())?);
            let options = tobj::LoadOptions { triangulate: true, single_index: false, ..Default::default() };
            let (models, materials) = tobj::load_obj_buf(&mut obj, &options, |mtl| {
                let file = mtl
                    .to_str()
                    .and_then(|name| crate::safepath::beside(path, name))
                    .and_then(|p| std::fs::File::open(p).ok())
                    .ok_or(tobj::LoadError::OpenFileFailed)?;
                tobj::load_mtl_buf(&mut std::io::BufReader::new(file))
            })
            .map_err(|e| e.to_string())?;
            let mats = materials.unwrap_or_default();
            for m in models {
                let mesh = &m.mesh;
                let color = mesh.material_id.and_then(|i| mats.get(i)).and_then(|m| m.diffuse).unwrap_or(GREY);
                let pos = |i: u32| {
                    let i = i as usize * 3;
                    [mesh.positions.get(i).copied().unwrap_or(0.0), mesh.positions.get(i + 1).copied().unwrap_or(0.0), mesh.positions.get(i + 2).copied().unwrap_or(0.0)]
                };
                for t in mesh.indices.chunks_exact(3) {
                    b.add(pos(t[0]), pos(t[1]), pos(t[2]), color);
                }
            }
        }
        Kind::Stl => {
            let mut f = std::io::BufReader::new(std::fs::File::open(path).map_err(|e| e.to_string())?);
            let m = stl_io::read_stl(&mut f).map_err(|e| e.to_string())?;
            let v = |i: usize| {
                let p = m.vertices[i];
                [p[0], p[1], p[2]]
            };
            for t in &m.faces {
                b.add(v(t.vertices[0]), v(t.vertices[1]), v(t.vertices[2]), GREY);
            }
        }
        Kind::Ply => ply(&std::fs::read(path).map_err(|e| e.to_string())?, &mut b)?,
        Kind::Off => off(&std::fs::read_to_string(path).map_err(|e| e.to_string())?, &mut b)?,
        Kind::ThreeMf => three_mf(path, &mut b)?,
    }
    b.finish()
}

fn gltf_mesh(path: &Path, b: &mut Builder) -> Result<(), String> {
    let gltf::Gltf { document: doc, blob } = gltf::Gltf::open(path).map_err(|e| e.to_string())?;
    for buffer in doc.buffers() {
        if let gltf::buffer::Source::Uri(uri) = buffer.source() {
            let local = uri.starts_with("data:") || (!uri.contains(':') && crate::safepath::beside(path, &crate::html::percent_decode(uri)).is_some());
            if !local {
                return Err("the model points at a file outside its folder".into());
            }
        }
    }
    // Buffers only: pry draws no textures.
    let buffers = gltf::import_buffers(&doc, Some(path.parent().unwrap_or(Path::new(""))), blob).map_err(|e| e.to_string())?;
    fn mul(a: &[[f32; 4]; 4], b: &[[f32; 4]; 4]) -> [[f32; 4]; 4] {
        let mut r = [[0.0; 4]; 4];
        for (c, col) in r.iter_mut().enumerate() {
            for (row, v) in col.iter_mut().enumerate() {
                *v = (0..4).map(|k| a[k][row] * b[c][k]).sum();
            }
        }
        r
    }
    let ident = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];
    let scene = doc.default_scene().or_else(|| doc.scenes().next()).ok_or("the file has no scene")?;
    // A list instead of recursion, and each node once: a crafted file can nest
    // deeply enough to overflow the stack, or make a node its own child.
    let mut stack: Vec<(gltf::Node, [[f32; 4]; 4])> = scene.nodes().map(|n| (n, ident)).collect();
    stack.reverse();
    let mut seen = std::collections::HashSet::new();
    while let Some((node, parent)) = stack.pop() {
        if !seen.insert(node.index()) {
            continue;
        }
        let m = mul(&parent, &node.transform().matrix());
        if let Some(mesh) = node.mesh() {
            for prim in mesh.primitives() {
                if prim.mode() != gltf::mesh::Mode::Triangles {
                    continue;
                }
                let c = prim.material().pbr_metallic_roughness().base_color_factor();
                let color = [c[0], c[1], c[2]];
                let r = prim.reader(|buf| buffers.get(buf.index()).map(|d| &d.0[..]));
                let Some(pos) = r.read_positions() else { continue };
                let pos: Vec<[f32; 3]> = pos
                    .map(|p| {
                        let w = [p[0], p[1], p[2], 1.0];
                        [0, 1, 2].map(|k| (0..4).map(|j| m[j][k] * w[j]).sum())
                    })
                    .collect();
                match r.read_indices() {
                    Some(ix) => {
                        let ix: Vec<u32> = ix.into_u32().collect();
                        for t in ix.chunks_exact(3) {
                            if let (Some(a), Some(bb), Some(cc)) = (pos.get(t[0] as usize), pos.get(t[1] as usize), pos.get(t[2] as usize)) {
                                b.add(*a, *bb, *cc, color);
                            }
                        }
                    }
                    None => {
                        for t in pos.chunks_exact(3) {
                            b.add(t[0], t[1], t[2], color);
                        }
                    }
                }
            }
        }
        stack.extend(node.children().map(|c| (c, m)));
    }
    Ok(())
}

/// PLY: ascii and binary (both byte orders); vertex x/y/z, face lists.
fn ply(data: &[u8], b: &mut Builder) -> Result<(), String> {
    let end = data.windows(10).position(|w| w == b"end_header").ok_or("no PLY header")?;
    let header = std::str::from_utf8(&data[..end]).map_err(|_| "bad PLY header")?;
    let body_start = end + 10 + data[end + 10..].iter().take(2).take_while(|&&c| c == b'\r' || c == b'\n').count();
    let mut fmt = "";
    // (name, count, props: (name, type, list count type))
    let mut elements: Vec<(String, usize, Vec<(String, String, Option<String>)>)> = Vec::new();
    for line in header.lines() {
        let w: Vec<&str> = line.split_whitespace().collect();
        match w.as_slice() {
            ["format", f, ..] => fmt = f,
            ["element", name, n] => elements.push((name.to_string(), n.parse().map_err(|_| "bad element count")?, Vec::new())),
            ["property", "list", ct, it, name] => {
                if let Some(e) = elements.last_mut() {
                    e.2.push((name.to_string(), it.to_string(), Some(ct.to_string())));
                }
            }
            ["property", t, name] => {
                if let Some(e) = elements.last_mut() {
                    e.2.push((name.to_string(), t.to_string(), None));
                }
            }
            _ => {}
        }
    }
    let size = |t: &str| match t {
        "char" | "uchar" | "int8" | "uint8" => 1,
        "short" | "ushort" | "int16" | "uint16" => 2,
        "int" | "uint" | "float" | "int32" | "uint32" | "float32" => 4,
        "double" | "float64" => 8,
        _ => 0,
    };
    let body = &data[body_start..];
    let mut verts: Vec<[f32; 3]> = Vec::new();
    match fmt {
        "ascii" => {
            let mut words = std::str::from_utf8(body).map_err(|_| "bad PLY body")?.split_ascii_whitespace();
            let mut next = || words.next().and_then(|w| w.parse::<f64>().ok()).ok_or("PLY body ends early");
            for (name, n, props) in &elements {
                // Nothing to read, however many the header claims.
                let n = if props.is_empty() { 0 } else { *n };
                for _ in 0..n {
                    let mut p = [0.0f32; 3];
                    let mut face = Vec::new();
                    for (pname, _, list) in props {
                        if list.is_some() {
                            let k = next()? as usize;
                            for _ in 0..k {
                                face.push(next()? as usize);
                            }
                        } else {
                            let v = next()?;
                            match pname.as_str() {
                                "x" => p[0] = v as f32,
                                "y" => p[1] = v as f32,
                                "z" => p[2] = v as f32,
                                _ => {}
                            }
                        }
                    }
                    if name == "vertex" {
                        verts.push(p);
                    } else if name == "face" {
                        let pts: Vec<[f32; 3]> = face.iter().filter_map(|&i| verts.get(i).copied()).collect();
                        b.polygon(&pts, GREY);
                    }
                }
            }
        }
        "binary_little_endian" | "binary_big_endian" => {
            let le = fmt == "binary_little_endian";
            let mut i = 0usize;
            let read = |i: &mut usize, t: &str| -> Result<f64, String> {
                let n = size(t);
                let s = body.get(*i..*i + n).ok_or("PLY body ends early")?;
                *i += n;
                let mut a = [0u8; 8];
                a[..n].copy_from_slice(s);
                if !le {
                    a[..n].reverse();
                }
                Ok(match t {
                    "char" | "int8" => a[0] as i8 as f64,
                    "uchar" | "uint8" => a[0] as f64,
                    "short" | "int16" => i16::from_le_bytes([a[0], a[1]]) as f64,
                    "ushort" | "uint16" => u16::from_le_bytes([a[0], a[1]]) as f64,
                    "int" | "int32" => i32::from_le_bytes([a[0], a[1], a[2], a[3]]) as f64,
                    "uint" | "uint32" => u32::from_le_bytes([a[0], a[1], a[2], a[3]]) as f64,
                    "float" | "float32" => f32::from_le_bytes([a[0], a[1], a[2], a[3]]) as f64,
                    "double" | "float64" => f64::from_le_bytes(a),
                    _ => return Err(format!("PLY type {t}")),
                })
            };
            for (name, n, props) in &elements {
                let n = if props.is_empty() { 0 } else { *n };
                for _ in 0..n {
                    let mut p = [0.0f32; 3];
                    let mut face = Vec::new();
                    for (pname, t, list) in props {
                        if let Some(ct) = list {
                            let k = read(&mut i, ct)? as usize;
                            for _ in 0..k {
                                face.push(read(&mut i, t)? as usize);
                            }
                        } else {
                            let v = read(&mut i, t)?;
                            match pname.as_str() {
                                "x" => p[0] = v as f32,
                                "y" => p[1] = v as f32,
                                "z" => p[2] = v as f32,
                                _ => {}
                            }
                        }
                    }
                    if name == "vertex" {
                        verts.push(p);
                    } else if name == "face" {
                        let pts: Vec<[f32; 3]> = face.iter().filter_map(|&i| verts.get(i).copied()).collect();
                        b.polygon(&pts, GREY);
                    }
                }
            }
        }
        f => return Err(format!("PLY format '{f}' isn't supported")),
    }
    Ok(())
}

/// OFF: `OFF`, counts, vertices, then faces as `n i0 i1 ...`.
fn off(text: &str, b: &mut Builder) -> Result<(), String> {
    let mut words = text.lines().map(|l| l.split('#').next().unwrap_or("")).flat_map(str::split_whitespace);
    let head = words.next().ok_or("empty OFF file")?;
    if !head.ends_with("OFF") {
        return Err("not an OFF file".into());
    }
    let mut num = || words.next().and_then(|w| w.parse::<f64>().ok()).ok_or("OFF ends early");
    let (nv, nf, _ne) = (num()? as usize, num()? as usize, num()?);
    let mut verts = Vec::with_capacity(nv.min(10_000_000));
    for _ in 0..nv {
        verts.push([num()? as f32, num()? as f32, num()? as f32]);
    }
    for _ in 0..nf {
        let k = num()? as usize;
        let mut pts = Vec::with_capacity(k.min(64));
        for _ in 0..k {
            if let Some(p) = verts.get(num()? as usize) {
                pts.push(*p);
            }
        }
        b.polygon(&pts, GREY);
    }
    Ok(())
}

/// 3MF: a zip with 3D/3dmodel.model; every object's mesh, build transforms
/// ignored (objects are usually placed already).
fn three_mf(path: &Path, b: &mut Builder) -> Result<(), String> {
    use quick_xml::events::Event;
    let mut z = zip::ZipArchive::new(std::fs::File::open(path).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let name = (0..z.len())
        .filter_map(|i| z.by_index_raw(i).ok().and_then(|f| f.name().ok().map(|n| n.into_owned())))
        .find(|n| n.to_ascii_lowercase().ends_with(".model"))
        .ok_or("no .model part")?;
    let part = z.by_name(&name).map_err(|e| e.to_string())?;
    let xml = String::from_utf8(crate::safepath::read_capped(part).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let mut r = quick_xml::Reader::from_str(&xml);
    let mut verts: Vec<[f32; 3]> = Vec::new();
    let attr = |e: &quick_xml::events::BytesStart, k: &str| -> Option<String> {
        e.attributes().flatten().find(|a| a.key.local_name().as_ref() == k).map(|a| a.value.to_string())
    };
    loop {
        match r.read_event() {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => match e.local_name().as_ref() {
                "mesh" => verts.clear(),
                "vertex" => {
                    let f = |k| attr(&e, k).and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
                    verts.push([f("x"), f("y"), f("z")]);
                }
                "triangle" => {
                    let i = |k| attr(&e, k).and_then(|v| v.parse::<usize>().ok());
                    if let (Some(a), Some(bb), Some(c)) = (i("v1").and_then(|i| verts.get(i)), i("v2").and_then(|i| verts.get(i)), i("v3").and_then(|i| verts.get(i))) {
                        b.add(*a, *bb, *c, GREY);
                    }
                }
                _ => {}
            },
            Ok(Event::Eof) => break,
            Err(e) => return Err(e.to_string()),
            _ => {}
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// The view

use eframe::egui::{self, Color32, FontId, Rect, Sense, Vec2};
use eframe::glow::{self, HasContext};

/// GL objects to delete, on the GL thread, once their view is gone.
static TRASH: Mutex<Vec<Gpu>> = Mutex::new(Vec::new());

struct Gpu {
    program: glow::Program,
    vao: glow::VertexArray,
    vbo: glow::Buffer,
    fbo: Option<(glow::Framebuffer, glow::Renderbuffer, glow::Renderbuffer, i32, i32)>,
}

unsafe impl Send for Gpu {}

/// Frees GL objects of closed models. Call with the window's GL context.
pub fn empty_trash(gl: &glow::Context) {
    let mut t = TRASH.lock().unwrap();
    for g in t.drain(..) {
        unsafe {
            gl.delete_program(g.program);
            gl.delete_vertex_array(g.vao);
            gl.delete_buffer(g.vbo);
            if let Some((f, c, d, _, _)) = g.fbo {
                gl.delete_framebuffer(f);
                gl.delete_renderbuffer(c);
                gl.delete_renderbuffer(d);
            }
        }
    }
}

struct Shared {
    verts: Option<Vec<f32>>,
    gpu: Option<Gpu>,
    count: i32,
    error: Option<String>,
}

pub struct View {
    shared: Arc<Mutex<Shared>>,
    pub triangles: usize,
    pub cut_at: Option<usize>,
    pub format: &'static str,
    yaw: f32,
    pitch: f32,
    distance: f32,
}

impl Drop for View {
    fn drop(&mut self) {
        if let Some(g) = self.shared.lock().unwrap().gpu.take() {
            TRASH.lock().unwrap().push(g);
        }
    }
}

impl View {
    pub fn new(mesh: Mesh, format: &'static str) -> View {
        let count = (mesh.verts.len() / 9) as i32;
        View {
            shared: Arc::new(Mutex::new(Shared { verts: Some(mesh.verts), gpu: None, count, error: None })),
            triangles: mesh.triangles,
            cut_at: mesh.cut_at,
            format,
            yaw: 0.6,
            pitch: 0.35,
            distance: 3.0,
        }
    }

    pub fn reset(&mut self) {
        (self.yaw, self.pitch, self.distance) = (0.6, 0.35, 3.0);
    }

    pub fn zoom(&mut self, dir: i32) {
        self.distance = (self.distance * if dir > 0 { 0.85 } else { 1.0 / 0.85 }).clamp(1.2, 30.0);
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let resp = ui.interact(rect, ui.scope_id().with("model"), Sense::click_and_drag());
        if resp.dragged() {
            let d = resp.drag_delta();
            self.yaw += d.x * 0.01;
            self.pitch = (self.pitch + d.y * 0.01).clamp(-1.55, 1.55);
        }
        if resp.double_clicked() {
            self.reset();
        }
        if resp.hovered() {
            let wheel = ui.input(|i| i.smooth_scroll_delta.y);
            if wheel != 0.0 {
                self.distance = (self.distance * (1.0 - wheel * 0.001)).clamp(1.2, 30.0);
            }
        }
        let aspect = rect.width() / rect.height().max(1.0);
        let mvp = mvp(self.yaw, self.pitch, self.distance, aspect);
        let shared = self.shared.clone();
        let cb = eframe::egui_glow::CallbackFn::new(move |info, painter| {
            let vp = info.viewport_in_pixels();
            let mut s = shared.lock().unwrap();
            if let Err(e) = unsafe { draw(painter.gl(), &mut s, &mvp, vp.left_px, vp.from_bottom_px, vp.width_px, vp.height_px) } {
                s.error = Some(e);
            }
        });
        ui.painter().add(egui::PaintCallback { rect, callback: Arc::new(cb) });

        let painter = ui.painter_at(rect);
        let mut info = format!("{} triangles · {}", self.triangles, self.format);
        if let Some(n) = self.cut_at {
            info.push_str(&format!(" (of {n}; the rest is over the cap)"));
        }
        if let Some(e) = &self.shared.lock().unwrap().error {
            info = format!("couldn't draw the model: {e}");
        }
        let galley = painter.layout_no_wrap(info, FontId::monospace(12.0), Color32::from_gray(200));
        let pos = rect.left_bottom() + Vec2::new(12.0, -10.0 - galley.size().y);
        painter.rect_filled(Rect::from_min_size(pos - Vec2::new(4.0, 2.0), galley.size() + Vec2::new(8.0, 4.0)), 0.0, Color32::from_black_alpha(170));
        painter.galley(pos, galley, Color32::from_gray(200));
    }
}

/// Column-major perspective * view for an orbit camera around the origin.
pub fn mvp(yaw: f32, pitch: f32, distance: f32, aspect: f32) -> [f32; 16] {
    let eye = [distance * pitch.cos() * yaw.sin(), distance * pitch.sin(), distance * pitch.cos() * yaw.cos()];
    let f = {
        let l = (eye[0] * eye[0] + eye[1] * eye[1] + eye[2] * eye[2]).sqrt();
        [-eye[0] / l, -eye[1] / l, -eye[2] / l]
    };
    let up = [0.0, 1.0, 0.0];
    let cross = |a: [f32; 3], b: [f32; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let norm = |a: [f32; 3]| {
        let l = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt().max(1e-9);
        [a[0] / l, a[1] / l, a[2] / l]
    };
    let s = norm(cross(f, up));
    let u = cross(s, f);
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let view = [s[0], u[0], -f[0], 0.0, s[1], u[1], -f[1], 0.0, s[2], u[2], -f[2], 0.0, -dot(s, eye), -dot(u, eye), dot(f, eye), 1.0];
    let (near, far) = (0.05, 100.0);
    let t = 1.0 / (0.8f32 / 2.0).tan();
    let proj = [t / aspect, 0.0, 0.0, 0.0, 0.0, t, 0.0, 0.0, 0.0, 0.0, (far + near) / (near - far), -1.0, 0.0, 0.0, 2.0 * far * near / (near - far), 0.0];
    let mut out = [0.0; 16];
    for c in 0..4 {
        for r in 0..4 {
            out[c * 4 + r] = (0..4).map(|k| proj[k * 4 + r] * view[c * 4 + k]).sum();
        }
    }
    out
}

unsafe fn draw(gl: &glow::Context, s: &mut Shared, mvp: &[f32; 16], x: i32, y: i32, w: i32, h: i32) -> Result<(), String> {
    if w <= 0 || h <= 0 {
        return Ok(());
    }
    if s.gpu.is_none() {
        let verts = s.verts.take().unwrap_or_default();
        s.gpu = Some(upload(gl, &verts)?);
    }
    let g = s.gpu.as_mut().unwrap();
    // Our own framebuffer with a depth buffer, sized to the view.
    if g.fbo.is_none_or(|f| f.3 != w || f.4 != h) {
        if let Some((f, c, d, _, _)) = g.fbo.take() {
            gl.delete_framebuffer(f);
            gl.delete_renderbuffer(c);
            gl.delete_renderbuffer(d);
        }
        let f = gl.create_framebuffer()?;
        let c = gl.create_renderbuffer()?;
        let d = gl.create_renderbuffer()?;
        gl.bind_renderbuffer(glow::RENDERBUFFER, Some(c));
        gl.renderbuffer_storage(glow::RENDERBUFFER, glow::RGBA8, w, h);
        gl.bind_renderbuffer(glow::RENDERBUFFER, Some(d));
        gl.renderbuffer_storage(glow::RENDERBUFFER, glow::DEPTH_COMPONENT24, w, h);
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(f));
        gl.framebuffer_renderbuffer(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::RENDERBUFFER, Some(c));
        gl.framebuffer_renderbuffer(glow::FRAMEBUFFER, glow::DEPTH_ATTACHMENT, glow::RENDERBUFFER, Some(d));
        let ok = gl.check_framebuffer_status(glow::FRAMEBUFFER) == glow::FRAMEBUFFER_COMPLETE;
        gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        if !ok {
            return Err("framebuffer incomplete".into());
        }
        g.fbo = Some((f, c, d, w, h));
    }
    let (fbo, _, _, _, _) = g.fbo.unwrap();
    let scissor = gl.is_enabled(glow::SCISSOR_TEST);
    gl.disable(glow::SCISSOR_TEST);
    gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
    gl.viewport(0, 0, w, h);
    gl.clear_color(0.0, 0.0, 0.0, 1.0);
    gl.clear_depth_f32(1.0);
    gl.clear(glow::COLOR_BUFFER_BIT | glow::DEPTH_BUFFER_BIT);
    gl.enable(glow::DEPTH_TEST);
    gl.disable(glow::BLEND);
    gl.disable(glow::CULL_FACE);
    gl.use_program(Some(g.program));
    gl.uniform_matrix_4_f32_slice(gl.get_uniform_location(g.program, "u_mvp").as_ref(), false, mvp);
    gl.bind_vertex_array(Some(g.vao));
    gl.draw_arrays(glow::TRIANGLES, 0, s.count);
    gl.bind_vertex_array(None);
    gl.disable(glow::DEPTH_TEST);
    // Copy into the window at the callback's place.
    gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(fbo));
    gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, None);
    if scissor {
        gl.enable(glow::SCISSOR_TEST);
    }
    gl.blit_framebuffer(0, 0, w, h, x, y, x + w, y + h, glow::COLOR_BUFFER_BIT, glow::NEAREST);
    gl.bind_framebuffer(glow::FRAMEBUFFER, None);
    gl.viewport(x, y, w, h);
    gl.enable(glow::BLEND);
    Ok(())
}

unsafe fn upload(gl: &glow::Context, verts: &[f32]) -> Result<Gpu, String> {
    let sv = eframe::egui_glow::ShaderVersion::get(gl);
    let decl = sv.version_declaration();
    let newer = sv.is_new_shader_interface();
    let es = matches!(sv, eframe::egui_glow::ShaderVersion::Es100 | eframe::egui_glow::ShaderVersion::Es300);
    let (attr, vary_out, vary_in) = if newer { ("in", "out", "in") } else { ("attribute", "varying", "varying") };
    let vs = format!(
        "{decl}uniform mat4 u_mvp; {attr} vec3 a_pos; {attr} vec3 a_nrm; {attr} vec3 a_col; {vary_out} vec3 v_col;\n\
         void main() {{ vec3 l = normalize(vec3(0.4, 0.8, 0.5)); float d = abs(dot(normalize(a_nrm), l));\n\
         v_col = a_col * (0.25 + 0.75 * d); gl_Position = u_mvp * vec4(a_pos, 1.0); }}"
    );
    let fs = if newer {
        format!("{decl}{}{vary_in} vec3 v_col; out vec4 o_col; void main() {{ o_col = vec4(v_col, 1.0); }}", if es { "precision mediump float;\n" } else { "" })
    } else {
        format!("{decl}{}{vary_in} vec3 v_col; void main() {{ gl_FragColor = vec4(v_col, 1.0); }}", if es { "precision mediump float;\n" } else { "" })
    };
    let program = gl.create_program()?;
    let mut shaders = Vec::new();
    for (kind, src) in [(glow::VERTEX_SHADER, vs), (glow::FRAGMENT_SHADER, fs)] {
        let sh = gl.create_shader(kind)?;
        gl.shader_source(sh, &src);
        gl.compile_shader(sh);
        if !gl.get_shader_compile_status(sh) {
            return Err(gl.get_shader_info_log(sh));
        }
        gl.attach_shader(program, sh);
        shaders.push(sh);
    }
    gl.bind_attrib_location(program, 0, "a_pos");
    gl.bind_attrib_location(program, 1, "a_nrm");
    gl.bind_attrib_location(program, 2, "a_col");
    gl.link_program(program);
    if !gl.get_program_link_status(program) {
        return Err(gl.get_program_info_log(program));
    }
    for sh in shaders {
        gl.detach_shader(program, sh);
        gl.delete_shader(sh);
    }
    let vao = gl.create_vertex_array()?;
    let vbo = gl.create_buffer()?;
    gl.bind_vertex_array(Some(vao));
    gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
    let bytes = std::slice::from_raw_parts(verts.as_ptr() as *const u8, std::mem::size_of_val(verts));
    gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes, glow::STATIC_DRAW);
    let stride = 9 * 4;
    for (i, off) in [(0u32, 0i32), (1, 12), (2, 24)] {
        gl.enable_vertex_attrib_array(i);
        gl.vertex_attrib_pointer_f32(i, 3, glow::FLOAT, false, stride, off);
    }
    gl.bind_vertex_array(None);
    gl.bind_buffer(glow::ARRAY_BUFFER, None);
    Ok(Gpu { program, vao, vbo, fbo: None })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count(b: Builder) -> usize {
        b.finish().map(|m| m.triangles).unwrap_or(0)
    }

    #[test]
    fn a_gltf_buffer_outside_its_folder_is_refused() {
        let path = std::env::temp_dir().join(format!("pry-model-{}.gltf", std::process::id()));
        for uri in ["//evil.example/share/x.bin", "file:///C:/Windows/win.ini", "%2F%2Fevil.example%2Fx.bin", "../secret.bin"] {
            let doc = format!(r#"{{"asset":{{"version":"2.0"}},"scenes":[{{"nodes":[0]}}],"nodes":[{{}}],"buffers":[{{"uri":"{uri}","byteLength":4}}]}}"#);
            std::fs::write(&path, doc).unwrap();
            let err = load(&path, Kind::Gltf).err().unwrap();
            assert!(err.contains("outside its folder"), "{uri}: {err}");
        }
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn off_and_ply_ascii() {
        let mut b = Builder::new();
        off("OFF\n4 2 0\n0 0 0\n1 0 0\n1 1 0\n0 1 0\n4 0 1 2 3\n3 0 1 2\n", &mut b).unwrap();
        assert_eq!(count(b), 3, "a quad fans into two triangles, plus one");
        let ply_txt = b"ply\nformat ascii 1.0\nelement vertex 3\nproperty float x\nproperty float y\nproperty float z\nelement face 1\nproperty list uchar int vertex_indices\nend_header\n0 0 0\n1 0 0\n0 1 0\n3 0 1 2\n";
        let mut b = Builder::new();
        ply(ply_txt, &mut b).unwrap();
        assert_eq!(count(b), 1);
    }

    #[test]
    fn ply_binary_little_endian() {
        let mut d = b"ply\nformat binary_little_endian 1.0\nelement vertex 3\nproperty float x\nproperty float y\nproperty float z\nelement face 1\nproperty list uchar int vertex_indices\nend_header\n".to_vec();
        for v in [[0f32, 0., 0.], [1., 0., 0.], [0., 1., 0.]] {
            for c in v {
                d.extend_from_slice(&c.to_le_bytes());
            }
        }
        d.push(3);
        for i in [0i32, 1, 2] {
            d.extend_from_slice(&i.to_le_bytes());
        }
        let mut b = Builder::new();
        ply(&d, &mut b).unwrap();
        let m = b.finish().unwrap();
        assert_eq!(m.triangles, 1);
        // Centred and scaled: every coordinate within the unit sphere.
        assert!(m.verts.chunks_exact(9).all(|v| (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt() <= 1.0001));
        // Face normal of a triangle in the xy plane points along z.
        assert!((m.verts[5].abs() - 1.0).abs() < 1e-5);
    }

    #[test]
    fn obj_stl_gltf_and_3mf_files() {
        use std::io::Write;
        let d = std::env::temp_dir().join(format!("pry-model-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("t.obj"), "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nf 1 2 3 4\n").unwrap();
        assert_eq!(load(&d.join("t.obj"), Kind::Obj).unwrap().triangles, 2);
        std::fs::write(d.join("t.stl"), "solid t\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\nendsolid t\n").unwrap();
        assert_eq!(load(&d.join("t.stl"), Kind::Stl).unwrap().triangles, 1);
        // glTF with an embedded base64 buffer: one triangle, indexed.
        let mut buf = Vec::new();
        for v in [[0f32, 0., 0.], [1., 0., 0.], [0., 1., 0.]] {
            for c in v {
                buf.extend_from_slice(&c.to_le_bytes());
            }
        }
        for i in [0u16, 1, 2] {
            buf.extend_from_slice(&i.to_le_bytes());
        }
        buf.extend_from_slice(&[0, 0]);
        let b64 = {
            const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
            let mut o = String::new();
            for c in buf.chunks(3) {
                let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
                o.push(T[(n >> 18) as usize & 63] as char);
                o.push(T[(n >> 12) as usize & 63] as char);
                o.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
                o.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
            }
            o
        };
        let gltf = format!(
            r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],"nodes":[{{"mesh":0}}],"meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}},"indices":1}}]}}],
"buffers":[{{"byteLength":{},"uri":"data:application/octet-stream;base64,{b64}"}}],
"bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":36}},{{"buffer":0,"byteOffset":36,"byteLength":6}}],
"accessors":[{{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}},{{"bufferView":1,"componentType":5123,"count":3,"type":"SCALAR"}}]}}"#,
            buf.len()
        );
        std::fs::write(d.join("t.gltf"), gltf).unwrap();
        assert_eq!(load(&d.join("t.gltf"), Kind::Gltf).unwrap().triangles, 1);
        let p = d.join("t.3mf");
        let mut w = zip::ZipWriter::new(std::fs::File::create(&p).unwrap());
        w.start_file("3D/3dmodel.model", zip::write::SimpleFileOptions::default()).unwrap();
        w.write_all(br#"<model><resources><object id="1"><mesh><vertices><vertex x="0" y="0" z="0"/><vertex x="1" y="0" z="0"/><vertex x="0" y="1" z="0"/></vertices><triangles><triangle v1="0" v2="1" v3="2"/></triangles></mesh></object></resources></model>"#).unwrap();
        w.finish().unwrap();
        assert_eq!(load(&p, Kind::ThreeMf).unwrap().triangles, 1);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn crafted_models_end_in_an_error() {
        // A million million vertices with nothing in them.
        let ply_head = b"ply\nformat ascii 1.0\nelement vertex 1000000000000\nend_header\n";
        let mut b = Builder::new();
        ply(ply_head, &mut b).unwrap();
        assert!(off("OFF 0 1 0 1e300", &mut b).is_err());
        assert_eq!(count(b), 0);
        // A node that is its own child.
        let p = std::env::temp_dir().join(format!("pry-cycle-{}.gltf", std::process::id()));
        std::fs::write(&p, r#"{"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],"nodes":[{"children":[0]}]}"#).unwrap();
        assert!(load(&p, Kind::Gltf).is_err());
        std::fs::remove_file(&p).unwrap();
    }

    #[test]
    fn camera_puts_the_origin_in_front() {
        let m = mvp(0.3, 0.2, 3.0, 1.5);
        // The origin projects inside the view volume.
        let (x, y, z, w) = (m[12], m[13], m[14], m[15]);
        assert!(w > 0.0 && (x / w).abs() < 1.0 && (y / w).abs() < 1.0 && (z / w).abs() < 1.0);
    }
}
