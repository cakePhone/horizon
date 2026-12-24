//! Cloud visibility and flat/fancy cell geometry (`CloudRenderer`).
use std::sync::Arc;

use crate::gfx::{frame_targets, submit};
use crate::mesher::Vertex;

/// `EnvironmentAttributes.CLOUD_HEIGHT`'s default, and the overworld's `visual/cloud_height`.
pub const CLOUD_HEIGHT: f32 = 192.33;

/// Whether the cloud color has any packed alpha (vanilla gates the clouds on it).
pub fn has_color(alpha: f32) -> bool {
    (alpha.clamp(0.0, 1.0) * 255.0) as u8 > 0
}

/// `LevelRenderer`: skip OFF clouds and colors with no packed alpha.
pub fn visible(mode: &str, alpha: f32) -> bool {
    mode != "false" && has_color(alpha)
}

/// `compute_cloud_color`'s answer: the edited colour replaces the game's only when every
/// component is finite and in 0..=1; otherwise the game's whole colour stays.
pub fn accepted_color(original: [f32; 4], edited: [f32; 4]) -> [f32; 4] {
    if edited
        .iter()
        .all(|v| v.is_finite() && (0.0..=1.0).contains(v))
    {
        edited
    } else {
        original
    }
}

/// `buildFlatCell`: bottom plane, in both windings for the culled cloud pipeline.
pub fn flat_cell(x: f32, z: f32, bottom: f32) -> [[[f32; 3]; 4]; 2] {
    let p = [
        [x + 12.0, bottom, z],
        [x + 12.0, bottom, z + 12.0],
        [x, bottom, z + 12.0],
        [x, bottom, z],
    ];
    [p, [p[3], p[2], p[1], p[0]]]
}

/// Direction order is DOWN, UP, NORTH, SOUTH, WEST, EAST; inward faces use bits 6..12.
pub fn face_mask(x: i32, z: i32, bottom: f32, empty: [bool; 4]) -> u16 {
    let mut mask = 0;
    if bottom <= 0.0 {
        mask |= 1 << 1;
    }
    if bottom + 4.0 >= 0.0 {
        mask |= 1;
    }
    for (i, visible) in [z > 0, z < 0, x > 0, x < 0].into_iter().enumerate() {
        if empty[i] && visible {
            mask |= 1 << (i + 2);
        }
    }
    if x.abs() <= 1 && z.abs() <= 1 {
        mask |= 63 << 6;
    }
    mask
}

/// Exterior faces first, then reversed interior faces, in vanilla emission order.
pub fn faces(mask: u16) -> impl Iterator<Item = (u8, bool)> {
    [1, 0, 2, 3, 4, 5]
        .into_iter()
        .filter(move |d| mask & (1 << d) != 0)
        .map(|d| (d, false))
        .chain(
            (0..6)
                .filter(move |d| mask & (1 << (d + 6)) != 0)
                .map(|d| (d, true)),
        )
}

/// `CloudRenderer.prepare`: the cell radius for the Cloud Distance option
/// (in chunks), independent of the render distance.
pub fn radius_cells(cloud_range_chunks: i32) -> i32 {
    ((cloud_range_chunks * 16) as f32 / 12.0).ceil() as i32
}

/// Cells the mesh's origin snaps to. The mesh is a window on the cloud pattern around the
/// camera's cell, so it used to be rebuilt, and the whole array re-uploaded, on every cell
/// crossed: 6.5 MB, about 11 ms at the default 128-chunk range, the worst frame of a flight.
/// Anchoring the origin to a coarser grid rebuilds it once every `SNAP_CELLS` cells instead,
/// and `Uniform::offset` carries the remaining shift. The mesh has [`MARGIN_CELLS`] more cells
/// than the range so that the shift leaves no cell short of the cloud fog end uncovered.
const SNAP_CELLS: i64 = 4;

/// Blocks past the next snap cell's edge the camera may be while the mesh before it stands in
/// for the next one ([`Rebuild`]): more than it flies in the frames a build takes.
const STAND_IN_SLACK: f32 = 2.0;

/// Cells the mesh's radius has past the range's. While a mesh is drawn the camera is up to
/// `SNAP_CELLS * 12 + STAND_IN_SLACK` blocks from its origin on X and on Z at once, 70.7 along
/// the diagonal, so it takes six cells (72 blocks) for every cell within the fog distance to be
/// in the mesh; the cells past it have alpha 0 (`entity.wgsl`'s `fs_entity`).
const MARGIN_CELLS: i32 = SNAP_CELLS as i32 + 2;

/// From this many cells a rebuild shares them with the frame's helper threads
/// (`crate::par::extend_frame`): a few hundred microseconds of cells on one core, where waking
/// the helpers costs tens. The default 128-chunk range walks about 96,000, a rebuild of
/// milliseconds on the frame that crosses a snap cell.
const SHARED_CELLS: usize = 16_384;

#[derive(Clone)]
pub struct CellIter {
    radius: i32,
    ring: i32,
    x: i32,
    pending_z: Option<i32>,
}

impl CellIter {
    pub fn new(radius: i32) -> Self {
        Self {
            radius,
            ring: 0,
            x: 0,
            pending_z: None,
        }
    }
}

impl Iterator for CellIter {
    type Item = (i32, i32);

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if let Some(z) = self.pending_z.take() {
            let x = self.x;
            self.x += 1;
            return Some((x, z));
        }
        let r2 = self.radius * self.radius;
        while self.ring <= 2 * self.radius {
            let min_abs = self.ring - self.radius;
            while self.x <= self.ring {
                if min_abs > 0 && self.x > -min_abs && self.x < min_abs {
                    self.x = min_abs;
                }
                let x = self.x;
                let z = self.ring - x.abs();
                if z <= self.radius && x * x + z * z <= r2 {
                    if z != 0 {
                        self.pending_z = Some(z);
                        return Some((x, -z));
                    } else {
                        self.x += 1;
                        return Some((x, 0));
                    }
                }
                self.x += 1;
            }
            self.ring += 1;
            self.x = -self.ring;
        }
        None
    }
}

/// CloudRenderer builds cells in expanding Manhattan rings, nearest first.
pub fn cells(radius: i32) -> CellIter {
    CellIter::new(radius)
}

/// The cloud texture: its width, height and which cells are filled.
type Texture = (u32, u32, Vec<bool>);

/// Per-frame cloud inputs. Resources are immutable for the renderer's lifetime:
/// resource-pack reloads replace the renderer and its cache together.
pub struct Input<'a> {
    pub texture: &'a (u32, u32, Vec<bool>),
    pub uv: [f32; 2],
    pub camera: glam::DVec3,
    /// Camera-sampled `visual/cloud_height` (`EnvironmentAttributes.CLOUD_HEIGHT`).
    pub height: f32,
    pub time: i64,
    pub partial_tick: f64,
    pub range: i32,
    pub fast: bool,
    pub color: [f32; 4],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct MeshKey {
    cell_x: i64,
    cell_z: i64,
    radius: i32,
    fast: bool,
    // The two vertical face tests include both surfaces at the boundaries.
    top: bool,
    bottom: bool,
    // The camera's cell within the snapped origin's, for the 3x3 cells whose inward
    // faces are drawn. Only read while the camera is inside the layer.
    sub_x: i32,
    sub_z: i32,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct Uniform {
    offset: [f32; 4],
    colors: [[f32; 4]; 4],
}

impl Uniform {
    #[inline]
    pub fn offset(&self) -> [f32; 3] {
        [self.offset[0], self.offset[1], self.offset[2]]
    }

    #[inline]
    pub fn alpha(&self) -> f32 {
        self.colors[0][3]
    }
}

/// How far the clouds have drifted, in ticks: the game time within one trip across the cloud
/// texture (`width` cells of 400 ticks), plus the partial tick (`CloudRenderer.prepare`).
pub fn drift(time: i64, partial_tick: f64, width: u32) -> f64 {
    time.rem_euclid(i64::from(width) * 400) as f64 + partial_tick
}

impl Input<'_> {
    /// The vertical offset and exterior face tests for the cloud parity probe.
    #[cfg(feature = "test-support")]
    pub fn layer_state(&self) -> (f32, bool, bool) {
        let (key, uniform) = self.state();
        (uniform.offset[1], key.top, key.bottom)
    }

    /// `CloudRenderer.prepare`: offset the sampled layer by the camera's double-precision
    /// position before narrowing it to a float for both the mesh and the shader.
    fn state(&self) -> (MeshKey, Uniform) {
        let (w, h, _) = self.texture;
        let offset = drift(self.time, self.partial_tick, *w);
        let mut x = self.camera.x + offset * 0.030_000_001;
        let mut z = self.camera.z + 3.96;
        let (tw, th) = (f64::from(*w) * 12.0, f64::from(*h) * 12.0);
        x -= (x / tw).floor() * tw;
        z -= (z / th).floor() * th;
        let cell_x = (x / 12.0).floor() as i64 / SNAP_CELLS * SNAP_CELLS;
        let cell_z = (z / 12.0).floor() as i64 / SNAP_CELLS * SNAP_CELLS;
        let bottom = (f64::from(self.height) - self.camera.y) as f32;
        // In fast mode every filled cell emits the same flat double-sided quad regardless of
        // camera height, so vertical movement through the cloud layer needs no mesh rebuild.
        let (top, bottom_face, sub_x, sub_z) = if self.fast {
            (false, false, 0, 0)
        } else {
            let top = bottom <= 0.0;
            let bottom_face = bottom + 4.0 >= 0.0;
            // The inward faces of the 3x3 cells around the camera are only seen from inside the
            // layer; outside it they are back-facing, so the mesh need not follow the camera there.
            let (sub_x, sub_z) = if top && bottom_face {
                (
                    (x / 12.0).floor() as i32 - cell_x as i32,
                    (z / 12.0).floor() as i32 - cell_z as i32,
                )
            } else {
                (0, 0)
            };
            (top, bottom_face, sub_x, sub_z)
        };
        let key = MeshKey {
            cell_x,
            cell_z,
            // More than the range, for the cells the snapped origin can uncover.
            radius: radius_cells(self.range) + MARGIN_CELLS,
            fast: self.fast,
            top,
            bottom: bottom_face,
            sub_x,
            sub_z,
        };
        let colors = [1.0, 0.7, 0.8, 0.9].map(|shade| {
            let [r, g, b, a] = self.color;
            [r * shade, g * shade, b * shade, a]
                .map(|v| (v.clamp(0.0, 1.0) * 255.0) as u8 as f32 / 255.0)
        });
        (
            key,
            Uniform {
                offset: [
                    -(x - cell_x as f64 * 12.0) as f32,
                    bottom,
                    -(z - cell_z as f64 * 12.0) as f32,
                    0.0,
                ],
                colors,
            },
        )
    }
}

const CELL_FILLED: u8 = 0x80;

/// Precomputed per-texel occupancy and 4-neighbour emptiness bits for the cloud
/// texture. Replaces 5 wrapped lookups (and 10 `i64::rem_euclid` divisions) per
/// filled cell with a single byte load from an L2-resident table (64 KiB for
/// vanilla's 256×256 texture).
struct CloudMask {
    w: u32,
    h: u32,
    source_ptr: usize,
    source_len: usize,
    filled_count: u32,
    /// `0` for empty cells; `CELL_FILLED` plus bits 2..=5 for empty north/south/west/east
    /// neighbours (matching `face_mask` direction bits).
    bits: Box<[u8]>,
}

impl CloudMask {
    fn matches(&self, texture: &(u32, u32, Vec<bool>)) -> bool {
        self.w == texture.0
            && self.h == texture.1
            && self.source_ptr == texture.2.as_ptr() as usize
            && self.source_len == texture.2.len()
    }

    fn build(texture: &(u32, u32, Vec<bool>)) -> Self {
        let (w, h, cells) = texture;
        let (w_usize, h_usize) = (*w as usize, *h as usize);
        let total = w_usize.saturating_mul(h_usize);
        if total == 0 || cells.len() < total {
            return Self {
                w: *w,
                h: *h,
                source_ptr: cells.as_ptr() as usize,
                source_len: cells.len(),
                filled_count: 0,
                bits: Box::new([]),
            };
        }
        let mut bits = vec![0u8; total].into_boxed_slice();
        let mut filled_count = 0u32;
        for tz in 0..h_usize {
            let row = tz * w_usize;
            let row_n = (if tz == 0 { h_usize - 1 } else { tz - 1 }) * w_usize;
            let row_s = (if tz + 1 == h_usize { 0 } else { tz + 1 }) * w_usize;
            for tx in 0..w_usize {
                if !cells[row + tx] {
                    continue;
                }
                let tx_w = if tx == 0 { w_usize - 1 } else { tx - 1 };
                let tx_e = if tx + 1 == w_usize { 0 } else { tx + 1 };
                let mut b = CELL_FILLED;
                if !cells[row_n + tx] {
                    b |= 1 << 2;
                }
                if !cells[row_s + tx] {
                    b |= 1 << 3;
                }
                if !cells[row + tx_w] {
                    b |= 1 << 4;
                }
                if !cells[row + tx_e] {
                    b |= 1 << 5;
                }
                bits[row + tx] = b;
                filled_count += 1;
            }
        }
        Self {
            w: *w,
            h: *h,
            source_ptr: cells.as_ptr() as usize,
            source_len: cells.len(),
            filled_count,
            bits,
        }
    }
}

/// Number of clockwise angular pie sectors partitioning the cloud disc around `(0, 0)`.
/// Because a camera frustum cuts a single arc through the disc, visible sectors coalesce
/// into 1–2 contiguous index ranges (1–2 `draw_indexed` calls per pass) while still
/// culling ~70–75% of cloud vertices outside the camera's field of view.
const SECTOR_COUNT: usize = 16;

/// A contiguous index range in [`Mesh::tile_indices`] for one angular sector of the cloud slab.
/// Bounds are in mesh-local coordinates; add [`Uniform::offset`] per frame for camera-relative AABB.
#[derive(Clone, Copy, Debug)]
pub(crate) struct CloudTile {
    pub min_x: f32,
    pub max_x: f32,
    pub min_z: f32,
    pub max_z: f32,
    pub first_index: u32,
    pub index_count: u32,
}

/// The cloud cells around a snapped origin, rebuilt when the key changes: once every
/// [`SNAP_CELLS`] cells the camera crosses, and every cell while the camera is inside the
/// layer, where the inward faces follow it. The renderer copies the vertices to the GPU on
/// a rebuild, which is why the origin snaps at all.
#[derive(Default)]
pub(crate) struct Mesh {
    key: Option<MeshKey>,
    cells: Vec<(i16, i16)>,
    cached_radius: Option<i32>,
    mask: Option<CloudMask>,
    wrap_x: Vec<usize>,
    wrap_z: Vec<usize>,
    quads: Vec<Quad>,
    uv: [f32; 2],
    pub tile_indices: Vec<u32>,
    tiles: Vec<CloudTile>,
    quad_tile: Vec<u8>,
}

/// One quad of the mesh: the cell it is in, from the snapped origin, and which of
/// [`FACES`] it is. [`Quad::vertices`] writes out the four vertices at upload, so the
/// mesh keeps 6 bytes a quad on the CPU instead of the 176 the GPU holds.
#[derive(Clone, Copy)]
pub(crate) struct Quad {
    x: i16,
    z: i16,
    face: u8,
}

/// Each face's corners, from the cell's low corner, its shade and normal.
type Face = ([[f32; 3]; 4], u32, [i8; 4]);
/// 0 and 1: top and bottom. 2..6: the sides, north, south, west, east. 6..12: the inward
/// faces, in vanilla's emission order (directions 0..6, reversed winding, inverted
/// normals). 12 and 13: the flat cell, seen from below and above.
#[rustfmt::skip]
const FACES: [Face; 14] = {
    const X: f32 = 12.0;
    const Y: f32 = 4.0;
    const O: f32 = 0.0;
    [
        ([[O, Y, O], [O, Y, X], [X, Y, X], [X, Y, O]], 0, [0, 127, 0, 0]),
        ([[X, O, O], [X, O, X], [O, O, X], [O, O, O]], 1, [0, -127, 0, 0]),
        ([[O, O, O], [O, Y, O], [X, Y, O], [X, O, O]], 2, [0, 0, -127, 0]),
        ([[X, O, X], [X, Y, X], [O, Y, X], [O, O, X]], 2, [0, 0, 127, 0]),
        ([[O, O, X], [O, Y, X], [O, Y, O], [O, O, O]], 3, [-127, 0, 0, 0]),
        ([[X, O, O], [X, Y, O], [X, Y, X], [X, O, X]], 3, [127, 0, 0, 0]),
        ([[O, O, O], [O, O, X], [X, O, X], [X, O, O]], 1, [0, 127, 0, 0]),
        ([[X, Y, O], [X, Y, X], [O, Y, X], [O, Y, O]], 0, [0, -127, 0, 0]),
        ([[X, O, O], [X, Y, O], [O, Y, O], [O, O, O]], 2, [0, 0, 127, 0]),
        ([[O, O, X], [O, Y, X], [X, Y, X], [X, O, X]], 2, [0, 0, -127, 0]),
        ([[O, O, O], [O, Y, O], [O, Y, X], [O, O, X]], 3, [127, 0, 0, 0]),
        ([[X, O, X], [X, Y, X], [X, Y, O], [X, O, O]], 3, [-127, 0, 0, 0]),
        ([[X, O, O], [X, O, X], [O, O, X], [O, O, O]], 0, [0; 4]),
        ([[O, O, O], [O, O, X], [X, O, X], [X, O, O]], 0, [0; 4]),
    ]
};
const INWARD: u8 = 6;
const FLAT: u8 = 12;

impl Quad {
    #[inline(always)]
    fn vertices(self, uv: [f32; 2]) -> [crate::mesher::Vertex; 4] {
        let (corners, light, normal) = FACES[usize::from(self.face)];
        let (x0, z0) = (f32::from(self.x) * 12.0, f32::from(self.z) * 12.0);
        corners.map(|[x, y, z]| crate::mesher::Vertex {
            normal,
            pos: [x0 + x, y, z0 + z],
            uv,
            layer: 4,
            color: u32::MAX,
            light,
            glint_uv: [0.0, 0.0],
        })
    }
}

#[inline(always)]
fn emit_fancy_cell(
    quads: &mut Vec<Quad>,
    vert_mask: u8,
    side_bits: u8,
    rel: [i32; 2],
    cell: (i16, i16),
) {
    let (x, z) = cell;
    let mut push = |face| quads.push(Quad { x, z, face });
    if vert_mask & (1 << 1) != 0 {
        push(0);
    }
    if vert_mask & 1 != 0 {
        push(1);
    }
    let [rel_x, rel_z] = rel;
    let vis = (u8::from(rel_z > 0) << 2)
        | (u8::from(rel_z < 0) << 3)
        | (u8::from(rel_x > 0) << 4)
        | (u8::from(rel_x < 0) << 5);
    let sides = side_bits & vis;
    if sides != 0 {
        for face in 2..6 {
            if sides & (1 << face) != 0 {
                push(face);
            }
        }
    }
    if rel_x.abs() <= 1 && rel_z.abs() <= 1 {
        for face in INWARD..FLAT {
            push(face);
        }
    }
}

#[inline(always)]
fn emit_flat_cell(quads: &mut Vec<Quad>, (x, z): (i16, i16)) {
    quads.extend_from_slice(&[
        Quad { x, z, face: FLAT },
        Quad {
            x,
            z,
            face: FLAT + 1,
        },
    ]);
}

impl Mesh {
    /// Builds the mesh again on the next `prepare`, as for new clouds: its vertices did not
    /// reach the GPU.
    pub fn forget(&mut self) {
        self.key = None;
    }

    /// How many vertices [`Self::write_vertices`] writes.
    pub fn vertex_count(&self) -> usize {
        self.quads.len() * 4
    }

    /// Each quad's four vertices, in the order [`Self::tile_indices`] counts them.
    pub fn write_vertices(&self, mut out: impl FnMut(&[crate::mesher::Vertex; 4])) {
        for quad in &self.quads {
            out(&quad.vertices(self.uv));
        }
    }

    #[cfg(test)]
    fn vertices(&self) -> Vec<crate::mesher::Vertex> {
        let mut out = Vec::with_capacity(self.vertex_count());
        self.write_vertices(|quad| out.extend_from_slice(quad));
        out
    }

    /// Spatial tiles partitioning [`Self::tile_indices`], ordered nearest-first from the slab center.
    pub fn tiles(&self) -> &[CloudTile] {
        &self.tiles
    }

    /// Top Y height of the cloud slab in mesh-local coordinates (`0.0` for fast, `4.0` for fancy).
    pub fn tile_top(&self) -> f32 {
        if self.key.as_ref().is_some_and(|k| k.fast) {
            0.0
        } else {
            4.0
        }
    }

    fn rebuild_tiles(&mut self, _radius: i32) {
        self.tiles.clear();
        self.tile_indices.clear();
        let quads = self.quads.len();
        if quads == 0 {
            self.tile_indices.shrink_to_fit();
            self.quad_tile.clear();
            self.quad_tile.shrink_to_fit();
            return;
        }
        let inv_tau = SECTOR_COUNT as f32 / std::f32::consts::TAU;
        let mut counts = [0u32; SECTOR_COUNT];
        let mut min_x = [f32::INFINITY; SECTOR_COUNT];
        let mut max_x = [f32::NEG_INFINITY; SECTOR_COUNT];
        let mut min_z = [f32::INFINITY; SECTOR_COUNT];
        let mut max_z = [f32::NEG_INFINITY; SECTOR_COUNT];
        self.quad_tile.clear();
        self.quad_tile.reserve(quads);
        for quad in &self.quads {
            let v = quad.vertices([0.0; 2]);
            let [qmin_x, qmin_z] =
                [0, 2].map(|a| v.iter().map(|v| v.pos[a]).fold(f32::INFINITY, f32::min));
            let [qmax_x, qmax_z] =
                [0, 2].map(|a| v.iter().map(|v| v.pos[a]).fold(f32::NEG_INFINITY, f32::max));
            let cx = 0.5 * (qmin_x + qmax_x);
            let cz = 0.5 * (qmin_z + qmax_z);
            // Map angle in [-PI, PI] into clockwise sector 0..SECTOR_COUNT so
            // frustum-visible sectors form a single contiguous arc (at most 2
            // ranges across the wrap boundary).
            let angle = cz.atan2(cx) + std::f32::consts::PI;
            let s = ((angle * inv_tau) as usize).min(SECTOR_COUNT - 1);
            self.quad_tile.push(s as u8);
            counts[s] += 1;
            min_x[s] = min_x[s].min(qmin_x);
            max_x[s] = max_x[s].max(qmax_x);
            min_z[s] = min_z[s].min(qmin_z);
            max_z[s] = max_z[s].max(qmax_z);
        }
        let mut write_pos = [0usize; SECTOR_COUNT];
        let mut cursor = 0u32;
        for s in 0..SECTOR_COUNT {
            if counts[s] == 0 {
                continue;
            }
            let idx_count = counts[s] * 6;
            write_pos[s] = cursor as usize;
            self.tiles.push(CloudTile {
                min_x: min_x[s],
                max_x: max_x[s],
                min_z: min_z[s],
                max_z: max_z[s],
                first_index: cursor,
                index_count: idx_count,
            });
            cursor += idx_count;
        }
        self.tile_indices.resize(quads * 6, 0);
        for (q, &sector) in self.quad_tile.iter().enumerate() {
            let s = sector as usize;
            let dst = write_pos[s];
            let b = (q as u32) * 4;
            self.tile_indices[dst..dst + 6].copy_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
            write_pos[s] = dst + 6;
        }
        let needed = quads * 6;
        if self.tile_indices.capacity() > (needed + needed / 2).max(6144) {
            self.tile_indices.shrink_to(needed + needed / 4);
        }
    }

    #[cfg(test)]
    fn prepare(&mut self, input: &Input<'_>) -> (bool, Uniform) {
        self.prepare_on(input, true)
    }

    /// Returns true only when vertices must be uploaded. Sub-cell motion and color changes
    /// update only the uniform, as in CloudRenderer.prepare. `helpers`: whether the calling
    /// thread is the frame's, which alone may share the cells with the frame's helper threads.
    fn prepare_on(&mut self, input: &Input<'_>, helpers: bool) -> (bool, Uniform) {
        let (key, uniform) = input.state();
        if self.key.as_ref() == Some(&key) {
            return (false, uniform);
        }
        if self.mask.as_ref().is_none_or(|m| !m.matches(input.texture)) {
            self.mask = Some(CloudMask::build(input.texture));
        }
        let mask = self.mask.as_ref().expect("cloud mask built");
        self.quads.clear();
        self.uv = input.uv;
        if mask.filled_count == 0 {
            self.quads.shrink_to_fit();
            self.rebuild_tiles(key.radius);
            self.key = Some(key);
            return (true, uniform);
        }

        if self.cached_radius != Some(key.radius) {
            let r = key.radius.max(0);
            let approx =
                (std::f64::consts::PI * f64::from(r) * f64::from(r)) as usize + 4 * r as usize + 16;
            self.cells.clear();
            self.cells.reserve(approx);
            self.cells
                .extend(self::cells(key.radius).map(|(x, z)| (x as i16, z as i16)));
            if self.cells.capacity() > (self.cells.len() + self.cells.len() / 2).max(1024) {
                self.cells.shrink_to_fit();
            }
            self.cached_radius = Some(key.radius);
        }

        // Pre-size on cold builds using the texture's actual cloud fill ratio so
        // `quads` avoids repeated doubling reallocations and 2x capacity overshoot.
        if self.quads.capacity() == 0 {
            let total = (mask.w as usize).saturating_mul(mask.h as usize).max(1);
            let est_filled =
                (self.cells.len() as u64 * u64::from(mask.filled_count) / total as u64) as usize;
            let per_cell = if !input.fast && key.top && key.bottom {
                3
            } else {
                2
            };
            self.quads
                .reserve((est_filled * per_cell + est_filled / 2).max(64));
        }

        let (w, h) = (mask.w, mask.h);
        let mask_bits = &mask.bits;
        let (cell_x, cell_z) = (key.cell_x, key.cell_z);
        let vert_mask = u8::from(key.bottom) | (u8::from(key.top) << 1);
        let (sub_x, sub_z) = (key.sub_x, key.sub_z);
        // Each cell's quads come from its own texel alone: a large range's cells are shared with
        // the frame's helper threads, their quads appended in the cells' order either way.
        let share = helpers && self.cells.len() >= SHARED_CELLS;

        if w.is_power_of_two() && h.is_power_of_two() {
            let w_mask = (w - 1) as usize;
            let h_mask = (h - 1) as usize;
            let w_shift = w.trailing_zeros();
            let base_x = cell_x.rem_euclid(i64::from(w)) as usize;
            let base_z = cell_z.rem_euclid(i64::from(h)) as usize;
            if input.fast {
                crate::par::extend_frame(&self.cells, share, &mut self.quads, |cells, out| {
                    for &(dx, dz) in cells {
                        let (dx, dz) = (i32::from(dx), i32::from(dz));
                        let tx = base_x.wrapping_add(dx as isize as usize) & w_mask;
                        let tz = base_z.wrapping_add(dz as isize as usize) & h_mask;
                        if mask_bits[(tz << w_shift) | tx] == 0 {
                            continue;
                        }
                        emit_flat_cell(out, (dx as i16, dz as i16));
                    }
                });
            } else {
                crate::par::extend_frame(&self.cells, share, &mut self.quads, |cells, out| {
                    for &(dx, dz) in cells {
                        let (dx, dz) = (i32::from(dx), i32::from(dz));
                        let tx = base_x.wrapping_add(dx as isize as usize) & w_mask;
                        let tz = base_z.wrapping_add(dz as isize as usize) & h_mask;
                        let bits = mask_bits[(tz << w_shift) | tx];
                        if bits == 0 {
                            continue;
                        }
                        let rel = [dx - sub_x, dz - sub_z];
                        emit_fancy_cell(out, vert_mask, bits, rel, (dx as i16, dz as i16));
                    }
                });
            }
        } else {
            let r = key.radius.max(0);
            let span = (2 * r + 1) as usize;
            let (w_usize, h_usize) = (w as usize, h as usize);
            let mut tx = (cell_x - i64::from(r)).rem_euclid(i64::from(w)) as usize;
            self.wrap_x.clear();
            self.wrap_x.reserve(span);
            for _ in 0..span {
                self.wrap_x.push(tx);
                tx += 1;
                if tx == w_usize {
                    tx = 0;
                }
            }
            let mut tz = (cell_z - i64::from(r)).rem_euclid(i64::from(h)) as usize;
            self.wrap_z.clear();
            self.wrap_z.reserve(span);
            for _ in 0..span {
                self.wrap_z.push(tz * w_usize);
                tz += 1;
                if tz == h_usize {
                    tz = 0;
                }
            }
            let (wrap_x, wrap_z) = (&self.wrap_x, &self.wrap_z);
            if input.fast {
                crate::par::extend_frame(&self.cells, share, &mut self.quads, |cells, out| {
                    for &(dx, dz) in cells {
                        let (dx, dz) = (i32::from(dx), i32::from(dz));
                        let idx = wrap_z[(dz + r) as usize] + wrap_x[(dx + r) as usize];
                        if mask_bits[idx] == 0 {
                            continue;
                        }
                        emit_flat_cell(out, (dx as i16, dz as i16));
                    }
                });
            } else {
                crate::par::extend_frame(&self.cells, share, &mut self.quads, |cells, out| {
                    for &(dx, dz) in cells {
                        let (dx, dz) = (i32::from(dx), i32::from(dz));
                        let idx = wrap_z[(dz + r) as usize] + wrap_x[(dx + r) as usize];
                        let bits = mask_bits[idx];
                        if bits == 0 {
                            continue;
                        }
                        let rel = [dx - sub_x, dz - sub_z];
                        emit_fancy_cell(out, vert_mask, bits, rel, (dx as i16, dz as i16));
                    }
                });
            }
        }

        if self.quads.is_empty() {
            self.quads.shrink_to_fit();
        } else {
            let len = self.quads.len();
            // Release excess capacity if cloud distance shrank or growth overshot,
            // leaving 25% headroom so normal snap-to-snap density shifts don't reallocate.
            if self.quads.capacity() > (len + len / 2).max(1024) {
                self.quads.shrink_to(len + len / 4);
            }
        }

        self.rebuild_tiles(key.radius);
        self.key = Some(key);
        (true, uniform)
    }
}

/// What the GPU holds of a [`Mesh`], and what drawing it needs.
struct Drawn {
    key: MeshKey,
    quads: u32,
    tiles: Vec<CloudTile>,
    top: f32,
}

impl Drawn {
    /// How many cells `key`'s mesh stands from this one, if this one may still be drawn in its
    /// place: the same shape moved by at most one snap step, and not one with inward faces,
    /// which surround the camera's own cell. `size`: the texture's, which the cells wrap
    /// around.
    fn stands_for(&self, key: &MeshKey, size: (u32, u32)) -> Option<[i64; 2]> {
        let same = MeshKey {
            cell_x: self.key.cell_x,
            cell_z: self.key.cell_z,
            ..*key
        };
        let moved = [
            (key.cell_x - self.key.cell_x, i64::from(size.0)),
            (key.cell_z - self.key.cell_z, i64::from(size.1)),
        ]
        .map(|(d, len)| (d + len / 2).rem_euclid(len.max(1)) - len / 2);
        let inside = key.top && key.bottom && moved != [0, 0];
        (same == self.key && !inside && moved.iter().all(|d| d.abs() <= SNAP_CELLS))
            .then_some(moved)
    }
}

/// A mesh built and handed to the GPU.
struct Built {
    mesh: Mesh,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    drawn: Drawn,
}

/// The parts of an [`Input`] a build keeps.
struct Job {
    texture: Arc<Texture>,
    uv: [f32; 2],
    camera: glam::DVec3,
    height: f32,
    time: i64,
    partial_tick: f64,
    range: i32,
    fast: bool,
    color: [f32; 4],
}

impl Job {
    fn input(&self) -> Input<'_> {
        Input {
            texture: &self.texture,
            uv: self.uv,
            camera: self.camera,
            height: self.height,
            time: self.time,
            partial_tick: self.partial_tick,
            range: self.range,
            fast: self.fast,
            color: self.color,
        }
    }

    /// Builds `mesh` for these inputs and writes it into buffers of its size; `None` where
    /// there was no video memory for them. `helpers`: as [`Mesh::prepare_on`].
    fn build(
        &self,
        mut mesh: Mesh,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        helpers: bool,
    ) -> Option<Built> {
        mesh.forget();
        mesh.prepare_on(&self.input(), helpers);
        // A buffer of `len` bytes, filled by `fill`. Creation and write share one set of error
        // scopes, which wgpu keeps per thread: on the mesh's own thread the frame's scopes don't
        // see a write that found no staging memory, and uncaptured it would end the game.
        let buffer = |label,
                      len: usize,
                      usage: wgpu::BufferUsages,
                      fill: &dyn Fn(&mut wgpu::QueueWriteBufferView)| {
            // Room for one quad where there is none, as a buffer has to hold something to bind.
            let size = len.max(4 * std::mem::size_of::<Vertex>()) as u64;
            frame_targets::made(device, frame_targets::Kind::Buffers, || {
                let made = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some(label),
                    size,
                    usage: usage | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                if let Some(len) = std::num::NonZeroU64::new(len as u64) {
                    fill(&mut queue.write_buffer_with(&made, 0, len)?);
                }
                Some(made)
            })?
        };
        let vertices = buffer(
            "Cloud vertices",
            mesh.vertex_count() * std::mem::size_of::<Vertex>(),
            wgpu::BufferUsages::VERTEX,
            &|view| {
                let mut at = 0;
                mesh.write_vertices(|quad| {
                    let quad: &[u8] = bytemuck::cast_slice(quad);
                    view.slice(at..at + quad.len()).copy_from_slice(quad);
                    at += quad.len();
                });
            },
        )?;
        let indices: &[u8] = bytemuck::cast_slice(&mesh.tile_indices);
        let indices = buffer(
            "Cloud tile indices",
            indices.len(),
            wgpu::BufferUsages::INDEX,
            &|view| view.slice(..).copy_from_slice(indices),
        )?;
        let drawn = Drawn {
            key: mesh.key?,
            quads: (mesh.vertex_count() / 4) as u32,
            tiles: mesh.tiles().to_vec(),
            top: mesh.tile_top(),
        };
        Some(Built {
            mesh,
            vertices,
            indices,
            drawn,
        })
    }
}

/// Where the renderer keeps the mesh it draws: its builder and the GPU buffers, with their
/// sizes in vertices and indices.
pub(crate) struct Target<'a> {
    pub mesh: &'a mut Mesh,
    pub vertices: &'a mut wgpu::Buffer,
    pub capacity: &'a mut u64,
    pub indices: &'a mut wgpu::Buffer,
    pub index_capacity: &'a mut u64,
}

impl Target<'_> {
    fn take(&mut self, built: Built) -> Drawn {
        *self.mesh = built.mesh;
        *self.vertices = built.vertices;
        *self.capacity = built.drawn.quads.max(1) as u64 * 4;
        *self.indices = built.indices;
        *self.index_capacity = built.drawn.quads.max(1) as u64 * 6;
        built.drawn
    }
}

/// When the clouds get a new mesh. A flight needs one every [`SNAP_CELLS`] cells, milliseconds
/// of building and copying: that one is built on a thread of its own while the mesh before it,
/// which covers the same clouds, stays drawn. Every other change (the first mesh, the camera
/// entering or leaving the layer, a jump) is built by the frame that needs it.
#[derive(Default)]
pub(crate) struct Rebuild {
    drawn: Option<Drawn>,
    pending: Option<std::thread::JoinHandle<Option<Built>>>,
    /// The texture's copy a build on another thread reads, and which texture it copied.
    texture: Option<(usize, Arc<Texture>)>,
}

impl Rebuild {
    /// Builds the mesh again on the next `prepare`.
    pub fn forget(&mut self) {
        self.drawn = None;
        self.pending = None;
    }

    /// [`Self::forget`], and drops the texture's copy, for a world that left.
    pub fn release(&mut self) {
        self.forget();
        self.texture = None;
    }

    /// Of the mesh drawn.
    pub fn tiles(&self) -> &[CloudTile] {
        self.drawn.as_ref().map_or(&[], |d| &d.tiles)
    }

    /// Of the mesh drawn.
    pub fn tile_top(&self) -> f32 {
        self.drawn.as_ref().map_or(0.0, |d| d.top)
    }

    /// This frame's quads and uniform; `None` where there was no video memory for the mesh.
    pub fn prepare(
        &mut self,
        mut target: Target<'_>,
        device: &wgpu::Device,
        queue: &submit::Queue,
        input: &Input<'_>,
    ) -> Option<(u32, Uniform)> {
        if self.pending.as_ref().is_some_and(|p| p.is_finished()) {
            let built = self.pending.take().expect("checked above").join();
            match built.unwrap_or_else(|e| std::panic::resume_unwind(e)) {
                Some(built) => self.drawn = Some(target.take(built)),
                // No room: build it here, which says so.
                None => self.drawn = None,
            }
        }
        let (key, uniform) = input.state();
        let size = (input.texture.0, input.texture.1);
        if let Some(drawn) = &self.drawn {
            if drawn.key == key {
                return Some((drawn.quads, uniform));
            }
            if let Some([x, z]) = drawn.stands_for(&key, size) {
                let mut stood = uniform;
                stood.offset[0] -= (x * 12) as f32;
                stood.offset[2] -= (z * 12) as f32;
                let quads = drawn.quads;
                // The cells it lacks are past the fog only this far from its origin
                // (`MARGIN_CELLS`). The offset is the camera's position from it, negated.
                let reach = -(SNAP_CELLS as f32 * 12.0 + STAND_IN_SLACK)..=STAND_IN_SLACK;
                let near = [0, 2].iter().all(|&a| reach.contains(&stood.offset[a]));
                if near && (self.pending.is_some() || self.start(target.mesh, device, queue, input))
                {
                    return Some((quads, stood));
                }
            }
        }
        self.pending = None;
        let job = self.job(input);
        let mesh = std::mem::take(target.mesh);
        let built = job.build(mesh, device, &queue.unordered(), true)?;
        let drawn = target.take(built);
        let quads = drawn.quads;
        self.drawn = Some(drawn);
        Some((quads, uniform))
    }

    /// Starts the next mesh on a thread of its own; `false` where there was none to be had.
    fn start(
        &mut self,
        mesh: &mut Mesh,
        device: &wgpu::Device,
        queue: &submit::Queue,
        input: &Input<'_>,
    ) -> bool {
        let job = self.job(input);
        let mesh = std::mem::take(mesh);
        let (device, queue) = (device.clone(), queue.unordered());
        let spawned = std::thread::Builder::new()
            .name("cloud mesh".to_owned())
            .spawn(move || job.build(mesh, &device, &queue, false));
        self.pending = spawned.ok();
        self.pending.is_some()
    }

    fn job(&mut self, input: &Input<'_>) -> Job {
        let of = input.texture.2.as_ptr() as usize;
        let texture = match &self.texture {
            Some((at, texture)) if *at == of => Arc::clone(texture),
            _ => {
                let texture = Arc::new(input.texture.clone());
                self.texture = Some((of, Arc::clone(&texture)));
                texture
            }
        };
        Job {
            texture,
            uv: input.uv,
            camera: input.camera,
            height: input.height,
            time: input.time,
            partial_tick: input.partial_tick,
            range: input.range,
            fast: input.fast,
            color: input.color,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_snap_step_keeps_the_mesh_before_it_drawn_where_it_stood() {
        let _gpu = crate::gfx::test_gpu::lock();
        let Some((_, device, queue)) = crate::gfx::test_gpu::optional_device() else {
            return;
        };
        let queue = submit::Queue::new(queue, false);
        let quad = || {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: 4 * std::mem::size_of::<Vertex>() as u64,
                usage: wgpu::BufferUsages::VERTEX,
                mapped_at_creation: false,
            })
        };
        let (mut mesh, mut vertices, mut indices) = (Mesh::default(), quad(), quad());
        let (mut capacity, mut index_capacity) = (4, 4);
        let mut rebuild = Rebuild::default();
        // Every cell filled, on a texture 256 cells wide: the camera starts in cell 0.
        let texture = (256, 256, vec![true; 256 * 256]);
        let mut input = Input {
            texture: &texture,
            uv: [0.5; 2],
            camera: glam::DVec3::new(1.0, 100.0, 1.0),
            height: CLOUD_HEIGHT,
            time: 0,
            partial_tick: 0.0,
            range: 2,
            fast: true,
            color: [1.0; 4],
        };
        let mut prepare = |rebuild: &mut Rebuild, input: &Input<'_>| {
            let target = Target {
                mesh: &mut mesh,
                vertices: &mut vertices,
                capacity: &mut capacity,
                indices: &mut indices,
                index_capacity: &mut index_capacity,
            };
            rebuild
                .prepare(target, &device, &queue, input)
                .expect("room")
        };
        let (quads, first) = prepare(&mut rebuild, &input);
        assert!(quads > 0);
        assert_eq!(first.offset()[0], -1.0);
        // One snap step (4 cells of 12 blocks): the mesh of cell 0 stays, 49 blocks behind.
        input.camera.x += 48.0;
        let (_, stood) = prepare(&mut rebuild, &input);
        assert_eq!(stood.offset()[0], -49.0);
        // The next mesh, of cell 4, takes over: 1 block behind.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        loop {
            let (_, uniform) = prepare(&mut rebuild, &input);
            if uniform.offset()[0] == -1.0 {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the next mesh never came"
            );
            std::thread::yield_now();
        }
        // Across the texture's edge the mesh before it still stands one step back.
        input.camera.x = 1.0 - 48.0;
        prepare(&mut rebuild, &input);
        input.camera.x = 1.0;
        let (_, wrapped) = prepare(&mut rebuild, &input);
        assert_eq!(wrapped.offset()[0], -49.0);
        // The last build is done with the device before the test lets go of it.
        if let Some(pending) = rebuild.pending.take() {
            pending.join().expect("the build");
        }
    }
    #[test]
    fn cached_mesh_tracks_geometry_but_not_subcell_motion_or_color() {
        let texture = (8, 8, (0..64).map(|i| i % 3 != 0).collect());
        let mut input = Input {
            texture: &texture,
            uv: [0.5; 2],
            camera: glam::DVec3::new(1.0, 100.0, 1.0),
            height: CLOUD_HEIGHT,
            time: 0,
            partial_tick: 0.0,
            range: 2,
            fast: false,
            color: [1.0; 4],
        };
        let mut mesh = Mesh::default();
        assert!(mesh.prepare(&input).0);
        let vertices = bytemuck::cast_slice::<_, u8>(&mesh.vertices()).to_vec();
        let pointer = mesh.quads.as_ptr();
        for tick in 0..100 {
            input.time = tick;
            input.partial_tick = 0.5;
            input.camera.x = 2.0;
            input.camera.y = 101.0;
            input.color = [0.8, 0.7, 0.6, 0.5];
            let (rebuilt, uniform) = mesh.prepare(&input);
            assert!(!rebuilt);
            assert_eq!(mesh.quads.as_ptr(), pointer);
            assert_eq!(bytemuck::cast_slice::<_, u8>(&mesh.vertices()), vertices);
            assert_eq!(
                uniform.offset[1],
                (f64::from(192.33_f32) - input.camera.y) as f32
            );
            assert_eq!(
                uniform.colors[1],
                [0.8 * 0.7, 0.7 * 0.7, 0.6 * 0.7, 0.5].map(|v| (v * 255.0) as u8 as f32 / 255.0)
            );
            for color in uniform.colors {
                assert_eq!(color[3], 127.0 / 255.0);
            }
        }
        // One block into the second snap cell: every case below moves the snapped origin, or
        // another part of the key, so each one rebuilds.
        let far_cell = SNAP_CELLS as f64 * 12.0 + 1.0;
        for (x, y, z, range, fast) in [
            (far_cell, 101.0, 1.0, 2, false),
            (far_cell, 101.0, -5.0, 2, false),
            (far_cell, f64::from(CLOUD_HEIGHT), -5.0, 2, false),
            (far_cell, 196.34, -5.0, 2, false),
            (far_cell, 196.34, -5.0, 3, false),
            (far_cell, 196.34, -5.0, 3, true),
        ] {
            input.camera = glam::DVec3::new(x, y, z);
            input.range = range;
            input.fast = fast;
            assert!(mesh.prepare(&input).0);
            let mut fresh = Mesh::default();
            fresh.prepare(&input);
            assert_eq!(
                bytemuck::cast_slice::<_, u8>(&mesh.vertices()),
                bytemuck::cast_slice::<_, u8>(&fresh.vertices())
            );
            assert!(!mesh.prepare(&input).0);
        }
        // Drift alone crosses the snapped origin, even with a stationary camera.
        input.camera = glam::DVec3::new(1.0, 101.0, 1.0);
        input.time = 0;
        input.partial_tick = 0.0;
        assert!(mesh.prepare(&input).0);
        assert!(!mesh.prepare(&input).0);
        // 400 ticks of drift move the clouds 12 blocks: one whole snap cell.
        input.time = SNAP_CELLS * 400;
        assert!(mesh.prepare(&input).0);
        // Resource reload constructs a new renderer and cache, including empty packs.
        let mut reloaded = Mesh::default();
        let empty = (1, 1, vec![false]);
        input.texture = &empty;
        assert!(reloaded.prepare(&input).0);
        assert!(reloaded.quads.is_empty());
        assert!(!reloaded.prepare(&input).0);
    }

    /// A range past `SHARED_CELLS` rebuilds, its cells shared among threads, the very mesh one
    /// thread builds, for a texture whose sides are powers of two and one whose aren't, fast and
    /// fancy, from below the layer and from inside it (the inward faces).
    #[test]
    fn a_shared_rebuild_is_the_serial_one() {
        let square = (8, 8, (0..64).map(|i| i % 3 != 0).collect());
        let odd = (6, 5, (0..30).map(|i| i % 4 != 1).collect());
        for texture in [&square, &odd] {
            for fast in [false, true] {
                for y in [100.0, 194.0] {
                    let input = Input {
                        texture,
                        uv: [0.5; 2],
                        camera: glam::DVec3::new(30.0, y, -17.0),
                        height: CLOUD_HEIGHT,
                        time: 0,
                        partial_tick: 0.0,
                        range: 64,
                        fast,
                        color: [1.0; 4],
                    };
                    let mut serial = Mesh::default();
                    assert!(serial.prepare(&input).0);
                    assert!(serial.cells.len() >= SHARED_CELLS);
                    let mut shared = Mesh::default();
                    let rebuilt = crate::par::with_test_pool(crate::par::FOUR_THREADS, || {
                        shared.prepare(&input).0
                    });
                    assert!(rebuilt);
                    assert_eq!(
                        bytemuck::cast_slice::<_, u8>(&shared.vertices()),
                        bytemuck::cast_slice::<_, u8>(&serial.vertices()),
                        "{}x{} texture, fast {fast}, camera at y {y}",
                        texture.0,
                        texture.1
                    );
                }
            }
        }
    }

    #[test]
    fn a_snap_cell_of_motion_keeps_the_mesh_at_the_same_world_cells() {
        let texture = (8, 8, (0..64).map(|i| i % 3 != 0).collect());
        let mut input = Input {
            texture: &texture,
            uv: [0.5; 2],
            camera: glam::DVec3::new(1.0, 100.0, 1.0),
            height: CLOUD_HEIGHT,
            time: 0,
            partial_tick: 0.0,
            range: 2,
            fast: false,
            color: [1.0; 4],
        };
        // One snap cell, in blocks.
        let cell = SNAP_CELLS as f64 * 12.0;
        let mut mesh = Mesh::default();
        let (rebuilt, uniform) = mesh.prepare(&input);
        assert!(rebuilt);
        // The shader draws a vertex at `camera + position + offset`, so the world cells the
        // cloud covers are `camera` plus this: the same ones anywhere inside a snap cell.
        assert_eq!(input.camera.x as f32 + uniform.offset[0], 0.0);
        for x in [1.5, cell * 0.15, cell * 0.5, cell * 0.75, cell - 1.5] {
            input.camera.x = x;
            let (rebuilt, uniform) = mesh.prepare(&input);
            assert!(!rebuilt, "rebuilt at {x}");
            assert_eq!(input.camera.x as f32 + uniform.offset[0], 0.0);
            // The trailing origin still covers the whole range past the camera.
            let far = mesh
                .vertices()
                .iter()
                .map(|v| v.pos[0] + uniform.offset[0])
                .fold(f32::MIN, f32::max);
            assert!(far >= 32.0, "clouds end {far} blocks ahead at {x}");
        }
        // The next snap cell takes the origin with it.
        input.camera.x = cell;
        let (rebuilt, uniform) = mesh.prepare(&input);
        assert!(rebuilt);
        assert_eq!(input.camera.x as f32 + uniform.offset[0], cell as f32);
    }

    #[test]
    fn only_inside_the_layer_does_the_mesh_follow_the_camera_between_snap_cells() {
        let texture = (8, 8, (0..64).map(|i| i % 3 != 0).collect());
        let mut input = Input {
            texture: &texture,
            uv: [0.5; 2],
            camera: glam::DVec3::new(1.0, 101.0, 1.0),
            height: CLOUD_HEIGHT,
            time: 0,
            partial_tick: 0.0,
            range: 2,
            fast: false,
            color: [1.0; 4],
        };
        let mut mesh = Mesh::default();
        assert!(mesh.prepare(&input).0);
        // Below the layer, cells crossed inside one snap cell change nothing visible.
        for (x, z) in [(11.9, 11.9), (24.0, 12.0), (35.5, 23.9)] {
            input.camera.x = x;
            input.camera.z = z;
            assert!(
                !mesh.prepare(&input).0,
                "rebuilt at {x},{z} below the layer"
            );
        }
        // Inside it, the inward faces around the camera do move with its own cell.
        input.camera.y = 194.0;
        assert!(mesh.prepare(&input).0);
        input.camera.x = 12.0;
        assert!(mesh.prepare(&input).0);
        input.camera.y = 101.0;
        assert!(mesh.prepare(&input).0);
    }

    #[test]
    fn settings_and_packed_alpha_gate_clouds() {
        for mode in ["false", "fast", "true"] {
            assert_eq!(visible(mode, 1.0), mode != "false");
            assert!(!visible(mode, 0.0));
            assert!(!visible(mode, 0.5 / 255.0));
        }
        assert!(visible("fast", 1.0 / 255.0));
    }

    #[test]
    fn fast_cells_are_flat_at_the_bottom_and_visible_from_both_sides() {
        for bottom in [-10.0, 0.0, 10.0] {
            let [down, up] = flat_cell(-3.0, 7.0, bottom);
            assert_eq!(
                down,
                [
                    [9.0, bottom, 7.0],
                    [9.0, bottom, 19.0],
                    [-3.0, bottom, 19.0],
                    [-3.0, bottom, 7.0],
                ]
            );
            assert_eq!(up, [down[3], down[2], down[1], down[0]]);
            for (quad, sign) in [(down, -1.0), (up, 1.0)] {
                let [a, b, c] = [quad[0], quad[1], quad[2]].map(glam::Vec3::from_array);
                assert!((b - a).cross(c - a).y * sign > 0.0);
            }
        }
    }

    #[test]
    fn no_cell_short_of_the_fog_is_missing_wherever_a_drawn_mesh_leaves_the_camera() {
        let texture = (8, 8, vec![true; 64]);
        // The camera's farthest places from the origin of a mesh that is still drawn, on X
        // and on Z alike.
        let (least, most) = (
            -f64::from(STAND_IN_SLACK),
            SNAP_CELLS as f64 * 12.0 + f64::from(STAND_IN_SLACK),
        );
        // Range 69 is the one that comes closest to a gap with fewer cells.
        for range in [2, 3, 12, 69] {
            let mut mesh = Mesh::default();
            mesh.prepare(&Input {
                texture: &texture,
                uv: [0.5; 2],
                camera: glam::DVec3::new(1.0, 100.0, 1.0),
                height: CLOUD_HEIGHT,
                time: 0,
                partial_tick: 0.0,
                range,
                // Every filled cell gives flat quads over its own square.
                fast: true,
                color: [1.0; 4],
            });
            let built: std::collections::HashSet<(i32, i32)> = mesh
                .vertices()
                .as_chunks::<4>()
                .0
                .iter()
                .map(|quad| {
                    let low = |a: usize| quad.iter().map(|v| v.pos[a]).fold(f32::MAX, f32::min);
                    ((low(0) / 12.0) as i32, (low(2) / 12.0) as i32)
                })
                .collect();
            // How far a cell is, on one axis, from the nearest of those places.
            let gap = |cell: i32| {
                let low = f64::from(cell) * 12.0;
                (low - most).max(least - low - 12.0).max(0.0)
            };
            let fog = f64::from(range * 16);
            let reach = (fog / 12.0) as i32 + 8;
            for i in -reach..=reach {
                for j in -reach..=reach {
                    assert!(
                        gap(i).hypot(gap(j)) >= fog || built.contains(&(i, j)),
                        "range {range}: cell {i},{j} is inside the fog and missing"
                    );
                }
            }
        }
    }

    #[test]
    fn cells_are_nearest_first_and_unique() {
        let cells: Vec<_> = cells(2).collect();
        assert_eq!(cells[0], (0, 0));
        assert_eq!(cells.len(), 13);
        assert!(
            cells
                .windows(2)
                .all(|w| w[0].0.abs() + w[0].1.abs() <= w[1].0.abs() + w[1].1.abs())
        );
        assert_eq!(
            cells.iter().collect::<std::collections::HashSet<_>>().len(),
            cells.len()
        );
    }
    #[test]
    fn only_camera_facing_exterior_faces() {
        assert_eq!(face_mask(2, 2, 10.0, [true; 4]), 1 | 4 | 16);
        assert_eq!(face_mask(-2, -2, -5.0, [true; 4]), 2 | 8 | 32);
        assert_eq!(face_mask(2, 2, 0.0, [false; 4]), 3);
    }
    #[test]
    fn cloud_distance_sets_the_radius() {
        assert_eq!(radius_cells(2), 3);
        assert_eq!(radius_cells(12), 16);
        assert_eq!(radius_cells(128), 171);
    }
    #[test]
    fn connected_cells_have_no_exterior_walls() {
        assert_eq!(face_mask(2, 2, 10.0, [false; 4]), 1);
    }
    #[test]
    fn nearby_cells_keep_inward_faces_for_camera_inside_clouds() {
        assert_eq!(face_mask(0, 0, 0.0, [false; 4]), 3 | (63 << 6));
    }

    #[test]
    fn optimized_prepare_matches_reference_for_pow2_and_non_pow2_textures() {
        fn push_quad(
            vertices: &mut Vec<crate::mesher::Vertex>,
            p: [[f32; 3]; 4],
            shade: u32,
            normal: [i8; 4],
            uv: [f32; 2],
        ) {
            vertices.extend(p.map(|pos| crate::mesher::Vertex {
                normal,
                pos,
                uv,
                layer: 4,
                color: u32::MAX,
                light: shade,
                glint_uv: [0.0, 0.0],
            }));
        }

        fn reference_vertices(input: &Input<'_>) -> Vec<crate::mesher::Vertex> {
            let (key, uniform) = input.state();
            let (w, h, tex_cells) = input.texture;
            let (w_i64, h_i64) = (i64::from(*w), i64::from(*h));
            let filled = |cx: i64, cz: i64| {
                tex_cells[(cz.rem_euclid(h_i64) * w_i64 + cx.rem_euclid(w_i64)) as usize]
            };
            let bottom = uniform.offset[1];
            let mut out = Vec::new();
            for (dx, dz) in cells(key.radius) {
                let (cx, cz) = (key.cell_x + i64::from(dx), key.cell_z + i64::from(dz));
                if !filled(cx, cz) {
                    continue;
                }
                let (x0, z0) = (dx as f32 * 12.0, dz as f32 * 12.0);
                if input.fast {
                    let x1 = x0 + 12.0;
                    let z1 = z0 + 12.0;
                    let down = [[x1, 0.0, z0], [x1, 0.0, z1], [x0, 0.0, z1], [x0, 0.0, z0]];
                    let up = [down[3], down[2], down[1], down[0]];
                    push_quad(&mut out, down, 0, [0; 4], input.uv);
                    push_quad(&mut out, up, 0, [0; 4], input.uv);
                    continue;
                }
                let mask = face_mask(
                    dx - key.sub_x,
                    dz - key.sub_z,
                    bottom,
                    [
                        !filled(cx, cz - 1),
                        !filled(cx, cz + 1),
                        !filled(cx - 1, cz),
                        !filled(cx + 1, cz),
                    ],
                );
                for (d, inside) in faces(mask) {
                    let x1 = x0 + 12.0;
                    let z1 = z0 + 12.0;
                    let (p, shade, normal) = match d {
                        0 => (
                            [[x1, 0.0, z0], [x1, 0.0, z1], [x0, 0.0, z1], [x0, 0.0, z0]],
                            1,
                            [0, -127, 0, 0],
                        ),
                        1 => (
                            [[x0, 4.0, z0], [x0, 4.0, z1], [x1, 4.0, z1], [x1, 4.0, z0]],
                            0,
                            [0, 127, 0, 0],
                        ),
                        2 => (
                            [[x0, 0.0, z0], [x0, 4.0, z0], [x1, 4.0, z0], [x1, 0.0, z0]],
                            2,
                            [0, 0, -127, 0],
                        ),
                        3 => (
                            [[x1, 0.0, z1], [x1, 4.0, z1], [x0, 4.0, z1], [x0, 0.0, z1]],
                            2,
                            [0, 0, 127, 0],
                        ),
                        4 => (
                            [[x0, 0.0, z1], [x0, 4.0, z1], [x0, 4.0, z0], [x0, 0.0, z0]],
                            3,
                            [-127, 0, 0, 0],
                        ),
                        _ => (
                            [[x1, 0.0, z0], [x1, 4.0, z0], [x1, 4.0, z1], [x1, 0.0, z1]],
                            3,
                            [127, 0, 0, 0],
                        ),
                    };
                    if inside {
                        push_quad(
                            &mut out,
                            [p[3], p[2], p[1], p[0]],
                            shade,
                            normal.map(|c| -c),
                            input.uv,
                        );
                    } else {
                        push_quad(&mut out, p, shade, normal, input.uv);
                    }
                }
            }
            out
        }

        let pow2 = (
            16u32,
            16u32,
            (0..256).map(|i| (i * 13 + i / 16 * 7) % 5 < 3).collect(),
        );
        let non_pow2 = (
            7u32,
            11u32,
            (0..77).map(|i| (i * 5 + i / 7 * 3) % 4 != 0).collect(),
        );
        for texture in [&pow2, &non_pow2] {
            let mut mesh = Mesh::default();
            for fast in [false, true] {
                for y in [100.0, 194.0, 250.0] {
                    for (x, z) in [(-123.4, 57.8), (245.1, -310.7)] {
                        let input = Input {
                            texture,
                            uv: [0.25, 0.75],
                            camera: glam::DVec3::new(x, y, z),
                            height: CLOUD_HEIGHT,
                            time: 1234,
                            partial_tick: 0.4,
                            range: 4,
                            fast,
                            color: [1.0; 4],
                        };
                        mesh.prepare(&input);
                        let expected = reference_vertices(&input);
                        assert_eq!(
                            bytemuck::cast_slice::<_, u8>(&mesh.vertices()),
                            bytemuck::cast_slice::<_, u8>(&expected),
                            "mismatch for {}x{} fast={fast} pos=({x},{y},{z})",
                            texture.0,
                            texture.1
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn fast_clouds_skip_vertical_rebuilds_and_shrink_excess_capacity() {
        let texture = (16, 16, (0..256).map(|i| i % 2 == 0).collect());
        let mut input = Input {
            texture: &texture,
            uv: [0.5; 2],
            camera: glam::DVec3::new(1.0, 100.0, 1.0),
            height: CLOUD_HEIGHT,
            time: 0,
            partial_tick: 0.0,
            range: 32,
            fast: true,
            color: [1.0; 4],
        };
        let mut mesh = Mesh::default();
        assert!(mesh.prepare(&input).0);
        let big_cap = mesh.quads.capacity();
        assert!(big_cap > 1024);
        // The flat plane also moves with the sampled layer without changing its quads.
        input.height = -12.25;
        for y in [-13.0, -12.25, -10.0, -8.25, 250.0] {
            input.camera.y = y;
            let (rebuilt, uniform) = mesh.prepare(&input);
            assert!(!rebuilt, "fast clouds rebuilt at y={y}");
            assert_eq!(uniform.offset[1], (-12.25 - y) as f32);
        }
        // Shrinking cloud range releases excess vertex buffer capacity.
        input.range = 2;
        assert!(mesh.prepare(&input).0);
        assert!(mesh.quads.capacity() < big_cap / 2);
    }

    #[test]
    fn spatial_tiles_cover_every_quad_once_with_tight_bounds() {
        let texture = (
            16,
            16,
            (0..256).map(|i| (i * 7 + i / 16 * 3) % 4 != 0).collect(),
        );
        let input = Input {
            texture: &texture,
            uv: [0.5; 2],
            camera: glam::DVec3::new(17.5, 100.0, -42.25),
            height: CLOUD_HEIGHT,
            time: 100,
            partial_tick: 0.25,
            range: 8,
            fast: false,
            color: [1.0; 4],
        };
        let mut mesh = Mesh::default();
        assert!(mesh.prepare(&input).0);
        let vertices = mesh.vertices();
        let quads = vertices.len() / 4;
        assert!(quads > 0);
        assert_eq!(mesh.tile_indices.len(), quads * 6);
        let mut seen = vec![false; quads];
        let mut total_indices = 0u32;
        for tile in mesh.tiles() {
            assert_eq!(tile.first_index, total_indices);
            assert!(tile.index_count > 0 && tile.index_count % 6 == 0);
            total_indices += tile.index_count;
            let slice = &mesh.tile_indices
                [tile.first_index as usize..(tile.first_index + tile.index_count) as usize];
            for tri in slice.as_chunks::<6>().0 {
                let b = tri[0];
                assert_eq!(b % 4, 0);
                assert_eq!(tri, &[b, b + 1, b + 2, b, b + 2, b + 3]);
                let q = (b / 4) as usize;
                assert!(!seen[q], "quad {q} emitted twice");
                seen[q] = true;
                for v in &vertices[q * 4..q * 4 + 4] {
                    assert!(v.pos[0] >= tile.min_x && v.pos[0] <= tile.max_x);
                    assert!(v.pos[2] >= tile.min_z && v.pos[2] <= tile.max_z);
                }
            }
        }
        assert_eq!(total_indices as usize, quads * 6);
        assert!(seen.into_iter().all(|s| s));
    }

    #[test]
    fn cloud_layer_follows_input_height() {
        let texture = (8, 8, (0..64).map(|i| i % 3 != 0).collect());
        let mut input = Input {
            texture: &texture,
            uv: [0.5; 2],
            camera: glam::DVec3::new(1.0, 100.0, 1.0),
            height: 120.0,
            time: 0,
            partial_tick: 0.0,
            range: 2,
            fast: false,
            color: [1.0; 4],
        };
        let mut mesh = Mesh::default();
        let (rebuilt, uniform) = mesh.prepare(&input);
        assert!(rebuilt);
        assert_eq!(uniform.offset[1], 20.0);
        // A pack can move the layer through a stationary camera. Rebuild only as the
        // visible faces change, but update the draw offset even on a cache hit.
        for (height, offset, rebuild) in [
            (100.0, 0.0, true),
            (96.0, -4.0, false),
            (95.5, -4.5, true),
            (80.0, -20.0, false),
        ] {
            input.height = height;
            let (rebuilt, uniform) = mesh.prepare(&input);
            assert_eq!(rebuilt, rebuild);
            assert_eq!(uniform.offset[1], offset);
        }
    }

    #[test]
    fn a_mod_cloud_colour_is_accepted_only_when_finite_and_in_range() {
        let original = [0.4, 0.5, 0.6, 0.7];
        assert_eq!(
            accepted_color(original, [0.0, 1.0, 0.25, 0.0]),
            [0.0, 1.0, 0.25, 0.0]
        );
        for edited in [
            [f32::NAN, 0.5, 0.5, 1.0],
            [0.5, f32::INFINITY, 0.5, 1.0],
            [0.5, 0.5, -0.1, 1.0],
            [0.5, 0.5, 0.5, 1.1],
        ] {
            assert_eq!(accepted_color(original, edited), original, "{edited:?}");
        }
    }
}
