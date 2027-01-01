//! Room on the GPU that many meshes share, in pages: of a buffer for their
//! lists, and of a texture for their light. What wgpu does for a pass goes
//! with how many buffers and textures it uses, so a few big ones are far
//! cheaper than one of each for every mesh (docs/tech-design.md §11.3).

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::{Arc, Mutex, PoisonError};

use crate::light::DIM;

/// Bytes a page for lists has, if nothing bigger has to go in it.
const LISTS: u64 = 16 << 20;
/// What lists' room is given out in: whole numbers of whatever's in them
/// (`Quad`, `Stud`, `FreeQuad`, `CableVertex`).
pub(super) const UNIT: u64 = 120;

/// Texels a page for light has each way (25 MB in all): 4 by 4 by 2 of the
/// biggest there are fit it with none left over.
const LIGHT: [u32; 3] = [4 * DIM as u32, 4 * DIM as u32, 2 * 5 * DIM as u32];
/// What its room is given out in: the finer, the less is left unused, and the
/// longer it takes to find some.
const BLOCK: [u32; 3] = [2, 2, 5];
/// How many of those there are down and deep. (Across it's the bits of a
/// `u128`.)
const DOWN: usize = (LIGHT[1] / BLOCK[1]) as usize;
const DEEP: usize = (LIGHT[2] / BLOCK[2]) as usize;
const ACROSS: usize = (LIGHT[0] / BLOCK[0]) as usize;
const _: () = assert!(ACROSS < u128::BITS as usize);

/// How a page's room is given out.
trait Room {
    /// A place in it.
    type Place: Clone;
    /// How big one's asked for.
    type Size: Copy;
    fn take(&mut self, size: Self::Size) -> Option<Self::Place>;
    fn give_back(&mut self, place: Self::Place);
    fn is_empty(&self) -> bool;
}

/// A stretch of room: what's free, by where it starts, and how much there is.
struct Stretch {
    free: BTreeMap<u64, u64>,
    len: u64,
}

impl Stretch {
    fn new(len: u64) -> Self {
        Self {
            free: BTreeMap::from([(0, len)]),
            len,
        }
    }
}

impl Room for Stretch {
    type Place = Range<u64>;
    type Size = u64;

    fn take(&mut self, size: u64) -> Option<Range<u64>> {
        let (&at, &len) = self.free.iter().find(|(_, len)| **len >= size)?;
        self.free.remove(&at);
        if len > size {
            self.free.insert(at + size, len - size);
        }
        Some(at..at + size)
    }

    fn give_back(&mut self, Range { mut start, mut end }: Range<u64>) {
        if let Some((&at, &len)) = self.free.range(..start).next_back()
            && at + len == start
        {
            self.free.remove(&at);
            start = at;
        }
        if let Some(len) = self.free.remove(&end) {
            end += len;
        }
        self.free.insert(start, end - start);
    }

    fn is_empty(&self) -> bool {
        self.free.get(&0) == Some(&self.len)
    }
}

/// A box of blocks: where it starts and how big it is.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Blocks {
    at: [usize; 3],
    size: [usize; 3],
}

/// A box of room.
struct Cube {
    /// Which blocks are taken, a bit each.
    taken: Vec<[u128; DOWN]>,
    /// What there was no room for, since something was last given back.
    full: Vec<[usize; 3]>,
}

impl Cube {
    fn new() -> Self {
        Self {
            taken: vec![[0; DOWN]; DEEP],
            full: Vec::new(),
        }
    }

    fn rows(&mut self, b: &Blocks) -> impl Iterator<Item = &mut u128> {
        let (y, z) = (b.at[1]..b.at[1] + b.size[1], b.at[2]..b.at[2] + b.size[2]);
        self.taken[z]
            .iter_mut()
            .flat_map(move |r| &mut r[y.clone()])
    }
}

/// The bits of a box `across` from block `x`.
fn bits(x: usize, across: usize) -> u128 {
    ((1 << across) - 1) << x
}

/// The first of `n` clear bits in a row in `taken`.
fn gap(taken: u128, n: usize) -> Option<usize> {
    let mut free = !taken & bits(0, ACROSS);
    for _ in 1..n {
        free &= free >> 1;
    }
    (free != 0).then(|| free.trailing_zeros() as usize)
}

impl Room for Cube {
    type Place = Blocks;
    type Size = [usize; 3];

    fn take(&mut self, size: [usize; 3]) -> Option<Blocks> {
        let more = |full: &[usize; 3]| (0..3).all(|k| size[k] >= full[k]);
        if self.full.iter().any(more) {
            return None;
        }
        let [across, down, deep] = size;
        for z in 0..(DEEP + 1).saturating_sub(deep) {
            // What's taken anywhere along the depth it would have.
            let mut flat = [0; DOWN];
            for layer in &self.taken[z..z + deep] {
                flat.iter_mut().zip(layer).for_each(|(f, l)| *f |= l);
            }
            let mut y = 0;
            while y + down <= DOWN {
                let mut taken = 0;
                let shut = (y..y + down).rfind(|&row| {
                    taken |= flat[row];
                    gap(taken, across).is_none()
                });
                if let Some(row) = shut {
                    // (Nor is there room anywhere that has those rows.)
                    y = row + 1;
                    continue;
                }
                let x = gap(taken, across)?;
                let found = Blocks {
                    at: [x, y, z],
                    size,
                };
                self.rows(&found).for_each(|r| *r |= bits(x, across));
                return Some(found);
            }
        }
        self.full.retain(|f| (0..3).any(|k| f[k] < size[k]));
        self.full.push(size);
        None
    }

    fn give_back(&mut self, b: Blocks) {
        self.rows(&b).for_each(|r| *r &= !bits(b.at[0], b.size[0]));
        self.full.clear();
    }

    fn is_empty(&self) -> bool {
        self.taken.iter().flatten().all(|r| *r == 0)
    }
}

struct Page<R, T> {
    /// Which it is, of all there have been.
    id: u32,
    room: R,
    on: T,
}

/// What's been given back: whose page, and where.
type Back<P> = Arc<Mutex<Vec<(u32, P)>>>;

struct Pages<R: Room, T> {
    pages: Vec<Page<R, T>>,
    made: u32,
    back: Back<R::Place>,
}

/// Something's place in a page, free again once it's dropped.
struct Spot<P: Clone> {
    page: u32,
    place: P,
    back: Back<P>,
}

impl<P: Clone> Drop for Spot<P> {
    fn drop(&mut self) {
        let mut back = self.back.lock().unwrap_or_else(PoisonError::into_inner);
        back.push((self.page, self.place.clone()));
    }
}

impl<R: Room, T> Pages<R, T> {
    fn new() -> Self {
        Self {
            pages: Vec::new(),
            made: 0,
            back: Back::default(),
        }
    }

    /// Room for `size`, in a new page that `make` makes if there's none left.
    /// What's been given back is only used again here, so whatever a frame
    /// draws is still there till the next one's meshes come.
    fn take(&mut self, size: R::Size, make: impl FnOnce() -> (R, T)) -> Option<Spot<R::Place>> {
        let back = std::mem::take(&mut *self.back.lock().unwrap_or_else(PoisonError::into_inner));
        let any = !back.is_empty();
        for (id, place) in back {
            if let Some(p) = self.pages.iter_mut().find(|p| p.id == id) {
                p.room.give_back(place);
            }
        }
        if any {
            // (One empty page is kept, for what comes and goes.)
            let mut kept = false;
            (self.pages).retain(|p| !p.room.is_empty() || !std::mem::replace(&mut kept, true));
        }
        let found = self
            .pages
            .iter_mut()
            .find_map(|p| Some((p.id, p.room.take(size)?)));
        let (page, place) = match found {
            Some(found) => found,
            None => {
                let (mut room, on) = make();
                let place = room.take(size)?;
                let id = self.made;
                self.made += 1;
                self.pages.push(Page { id, room, on });
                (id, place)
            }
        };
        let back = self.back.clone();
        Some(Spot { page, place, back })
    }

    fn on(&self, page: u32) -> Option<&T> {
        self.pages.iter().find(|p| p.id == page).map(|p| &p.on)
    }
}

/// Where a mesh's lists are.
pub(super) struct Lists(Spot<Range<u64>>);

impl Lists {
    /// Bytes into its page.
    pub(super) fn at(&self) -> u64 {
        self.0.place.start
    }
}

/// Where a mesh's light is.
pub(super) struct Lit {
    spot: Spot<Blocks>,
    pub(super) size: wgpu::Extent3d,
}

impl Lit {
    fn from(&self) -> [u32; 3] {
        let at = self.spot.place.at;
        [0, 1, 2].map(|k| at[k] as u32 * BLOCK[k])
    }

    /// For the shaders (`Draw::part` in parts/globals.wgsl): its first texel,
    /// 10 bits an axis, and how many there are, 8 across and down and the
    /// rest deep.
    pub(super) fn packed(&self) -> [u32; 2] {
        let [x, y, z] = self.from();
        let s = self.size;
        let size = s.width | s.height << 8 | s.depth_or_array_layers << 16;
        [x | y << 10 | z << 20, size]
    }
}

/// All the pages there are, and what binds them.
pub(super) struct Pool {
    device: wgpu::Device,
    queue: wgpu::Queue,
    layout: wgpu::BindGroupLayout,
    /// Samples light.
    sampler: wgpu::Sampler,
    lists: Pages<Stretch, wgpu::Buffer>,
    light: Pages<Cube, (wgpu::Texture, wgpu::TextureView)>,
    /// Bound in place of lists or light that a mesh has none of.
    no_lists: wgpu::Buffer,
    no_light: wgpu::TextureView,
    /// A page of each, and what binds the two.
    binds: Vec<([Option<u32>; 2], wgpu::BindGroup)>,
}

impl Pool {
    pub(super) fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("light"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self {
            device: device.clone(),
            queue: queue.clone(),
            layout: layout.clone(),
            sampler,
            lists: Pages::new(),
            light: Pages::new(),
            no_lists: lists_page(device, UNIT),
            no_light: light_page(device, [1; 3]).create_view(&Default::default()),
            binds: Vec::new(),
        }
    }

    /// Put `lists` on the GPU, each at the next multiple of so many bytes
    /// after the one before; and say where each starts.
    pub(super) fn put<const N: usize>(
        &mut self,
        lists: [(&[u8], u64); N],
    ) -> (Option<Lists>, [u64; N]) {
        let mut end = 0;
        let places = lists.map(|(list, of)| {
            let at = u64::next_multiple_of(end, of);
            end = at + list.len() as u64;
            at
        });
        let Some(size) = wgpu::BufferSize::new(end.next_multiple_of(UNIT)) else {
            return (None, places);
        };
        let spot = self.lists.take(size.get(), || {
            let len = size.get().max(LISTS / UNIT * UNIT);
            (Stretch::new(len), lists_page(&self.device, len))
        });
        let Some(spot) = spot else {
            return (None, places);
        };
        if let Some(buffer) = self.lists.on(spot.page)
            && let Some(mut to) = (self.queue).write_buffer_with(buffer, spot.place.start, size)
        {
            for ((list, _), at) in lists.iter().zip(places).filter(|(l, _)| !l.0.is_empty()) {
                let at = at as usize;
                to.slice(at..at + list.len()).copy_from_slice(list);
            }
        }
        (Some(Lists(spot)), places)
    }

    /// Put light on the GPU, `size` texels of it.
    pub(super) fn light(&mut self, texels: &[u8], size: wgpu::Extent3d) -> Option<Lit> {
        let sides = [size.width, size.height, size.depth_or_array_layers];
        let blocks = [0, 1, 2].map(|k| sides[k].div_ceil(BLOCK[k]) as usize);
        let spot = self.light.take(blocks, || {
            let texture = light_page(&self.device, LIGHT);
            let view = texture.create_view(&Default::default());
            (Cube::new(), (texture, view))
        })?;
        let lit = Lit { spot, size };
        self.light_over(&lit, texels);
        Some(lit)
    }

    /// Put other light, just as big, in place of `lit`.
    pub(super) fn light_over(&self, lit: &Lit, texels: &[u8]) {
        let Some((texture, _)) = self.light.on(lit.spot.page) else {
            return;
        };
        let [x, y, z] = lit.from();
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                origin: wgpu::Origin3d { x, y, z },
                ..texture.as_image_copy()
            },
            texels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(lit.size.width * 4),
                rows_per_image: Some(lit.size.height),
            },
            lit.size,
        );
    }

    /// What binds the pages that a mesh's lists and light are in.
    pub(super) fn bind(&mut self, lists: Option<&Lists>, lit: Option<&Lit>) -> wgpu::BindGroup {
        let pages = [lists.map(|l| l.0.page), lit.map(|l| l.spot.page)];
        if let Some((_, bind)) = self.binds.iter().find(|(p, _)| *p == pages) {
            return bind.clone();
        }
        // (Those of pages that are gone would keep them.)
        let (l, t) = (&self.lists, &self.light);
        self.binds.retain(|([a, b], _)| {
            a.is_none_or(|a| l.on(a).is_some()) && b.is_none_or(|b| t.on(b).is_some())
        });
        let buffer = pages[0].and_then(|p| l.on(p)).unwrap_or(&self.no_lists);
        let light = pages[1].and_then(|p| t.on(p));
        let light = light.map_or(&self.no_light, |(_, view)| view);
        let list = |binding| wgpu::BindGroupEntry {
            binding,
            resource: buffer.as_entire_binding(),
        };
        let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("meshes"),
            layout: &self.layout,
            entries: &[
                list(0),
                list(1),
                list(2),
                list(5),
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(light),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        self.binds.push((pages, bind.clone()));
        bind
    }

    /// How many pages there are for lists, and for light.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn pages(&self) -> [usize; 2] {
        [self.lists.pages.len(), self.light.pages.len()]
    }
}

fn lists_page(device: &wgpu::Device, size: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("meshes"),
        size,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn light_page(device: &wgpu::Device, [width, height, deep]: [u32; 3]) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("light"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: deep,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D3,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Numbers that look random.
    fn any() -> impl FnMut(u64) -> u64 {
        let mut n = 0x9e37_79b9_7f4a_7c15u64;
        move |below| {
            n ^= n << 13;
            n ^= n >> 7;
            n ^= n << 17;
            (n >> 20) % below
        }
    }

    #[test]
    fn lists_never_share_room_and_all_of_it_comes_back() {
        let mut any = any();
        let mut room = Stretch::new(10_000);
        let mut held: Vec<Range<u64>> = Vec::new();
        for _ in 0..5000 {
            if any(2) == 0 && !held.is_empty() {
                room.give_back(held.swap_remove(any(held.len() as u64) as usize));
            } else if let Some(new) = room.take(1 + any(900)) {
                assert!(new.end <= 10_000);
                assert!(
                    held.iter()
                        .all(|h| h.end <= new.start || new.end <= h.start)
                );
                held.push(new);
            }
        }
        held.into_iter().for_each(|h| room.give_back(h));
        assert!(room.is_empty());
    }

    #[test]
    fn light_never_shares_room_and_all_of_it_comes_back() {
        let mut any = any();
        let mut room = Cube::new();
        let mut held: Vec<Blocks> = Vec::new();
        let apart = |a: &Blocks, b: &Blocks| {
            (0..3).any(|k| a.at[k] + a.size[k] <= b.at[k] || b.at[k] + b.size[k] <= a.at[k])
        };
        let most = [ACROSS, DOWN, DEEP];
        for _ in 0..5000 {
            if any(2) == 0 && !held.is_empty() {
                room.give_back(held.swap_remove(any(held.len() as u64) as usize));
            } else if let Some(new) = room.take([17, 17, 34].map(|n| 1 + any(n) as usize)) {
                assert!((0..3).all(|k| new.at[k] + new.size[k] <= most[k]));
                assert!(held.iter().all(|h| apart(h, &new)), "{new:?}");
                held.push(new);
            }
        }
        held.into_iter().for_each(|h| room.give_back(h));
        assert!(room.is_empty());
        assert!(room.take(most).is_some(), "all of it at once");
    }

    /// Run with `cargo test --release -p brickstead-client -- --ignored
    /// --nocapture what_finding_room_takes`.
    #[test]
    #[ignore]
    fn what_finding_room_takes() {
        let mut any = any();
        let mut pages: Pages<Cube, ()> = Pages::new();
        let mut held = Vec::new();
        let (mut longest, mut all) = (0.0f64, 0.0);
        const N: usize = 20_000;
        for _ in 0..N {
            if held.len() > 400 {
                held.swap_remove(any(held.len() as u64) as usize);
            }
            // (Land is mostly as wide as its section, and not as high.)
            let side = |n: u64| (4 + n).min(17) as usize;
            let deep = (side(any(50)) * 2 * [1, 3, 5][any(3) as usize]).div_ceil(5);
            let size = [side(any(50)), side(any(14)), deep];
            let start = web_time::Instant::now();
            let spot = pages.take(size, || (Cube::new(), ())).expect("room");
            let took = start.elapsed().as_secs_f64() * 1e6;
            (longest, all) = (longest.max(took), all + took);
            held.push((spot, size.iter().product::<usize>()));
        }
        let used: usize = held.iter().map(|h| h.1).sum();
        let of = pages.pages.len() * ACROSS * DOWN * DEEP;
        let part = 100.0 * used as f64 / of as f64;
        println!(
            "{:.1} us each, {longest:.0} at most; {part:.0}% used",
            all / N as f64
        );
    }

    #[test]
    fn a_page_goes_once_nothings_in_it_but_one() {
        let mut pages: Pages<Stretch, ()> = Pages::new();
        let mut take = |size| pages.take(size, || (Stretch::new(100), ()));
        let held: Vec<_> = (0..4).map(|_| take(80).expect("room")).collect();
        assert!(take(101).is_none(), "bigger than a page");
        drop(held);
        drop(take(10));
        assert_eq!(pages.pages.len(), 1);
    }
}
