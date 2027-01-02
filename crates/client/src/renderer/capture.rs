//! A frame taken as a picture: for reports, and as a dev aid.

use super::Renderer;

/// A picture, four bytes a pixel.
pub struct Picture {
    pub size: (u32, u32),
    pub rgba: Vec<u8>,
}

/// What to do with one once it's taken.
#[cfg(not(target_arch = "wasm32"))]
pub type Taken = Box<dyn FnOnce(Picture) + Send>;
#[cfg(target_arch = "wasm32")]
pub type Taken = Box<dyn FnOnce(Picture)>;

impl Picture {
    /// At most `most` pixels wide: each the mean of those it stands for.
    pub fn no_wider(self, most: u32) -> Self {
        let by = self.size.0.div_ceil(most) as usize;
        if by <= 1 {
            return self;
        }
        let row = self.size.0 as usize * 4;
        let (w, h) = (
            self.size.0 as usize / by,
            (self.size.1 as usize / by).max(1),
        );
        let mut rgba = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            for x in 0..w {
                for c in 0..4 {
                    let mut sum = 0;
                    let mut of = 0;
                    for line in self.rgba.chunks(row).skip(y * by).take(by) {
                        for i in 0..by {
                            sum += line[(x * by + i) * 4 + c] as usize;
                            of += 1;
                        }
                    }
                    rgba.push((sum / of) as u8);
                }
            }
        }
        Self {
            size: (w as u32, h as u32),
            rgba,
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn save(&self, path: &std::path::Path) {
        let saved =
            (self.png().map_err(std::io::Error::other)).and_then(|png| std::fs::write(path, png));
        match saved {
            Ok(()) => log::info!("saved {}", path.display()),
            Err(err) => log::error!("saving {}: {err}", path.display()),
        }
    }

    pub fn png(&self) -> Result<Vec<u8>, png::EncodingError> {
        let mut out = Vec::new();
        let mut enc = png::Encoder::new(&mut out, self.size.0, self.size.1);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header()?.write_image_data(&self.rgba)?;
        Ok(out)
    }
}

impl Renderer {
    /// Hand `then` the next rendered frame: natively before that's shown, in
    /// the browser some frames later.
    pub fn capture_next_frame(&mut self, then: Taken) {
        self.capture = Some(then);
    }

    /// Dev aid: save the next rendered frame as a PNG.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn save_next_frame(&mut self, path: std::path::PathBuf) {
        let light: usize = self.world.sections.values().map(|s| s.light_bytes()).sum();
        log::info!(
            "light of {} sections: {:.0} MB; pages of lists and of light: {:?}",
            self.world.sections.len(),
            light as f64 / 1e6,
            self.meshes.pages()
        );
        self.capture_next_frame(Box::new(move |picture| picture.save(&path)));
    }

    /// Dev aid: the same, but without the frame after it having to wait.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn save_in_passing(&mut self, path: std::path::PathBuf) {
        self.capture_next_frame(Box::new(move |picture| {
            std::thread::spawn(move || picture.save(&path));
        }));
    }

    /// Finish `encoder` with a copy of the picture, and hand that to `then`.
    pub(super) fn take_picture(&self, mut encoder: wgpu::CommandEncoder, then: Taken) {
        let texture = self
            .post
            .picture(&self.device, &mut encoder, self.targets.shown.size());
        let (w, h) = (texture.width(), texture.height());
        let row = (w * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("capture"),
            size: row as u64 * h as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: None,
                },
            },
            texture.size(),
        );
        self.queue.submit([encoder.finish()]);
        let from = buffer.clone();
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |mapped| {
                let data = match mapped {
                    Ok(()) => from.slice(..).get_mapped_range(),
                    Err(err) => return log::error!("reading the picture: {err}"),
                };
                let data = match data {
                    Ok(data) => data,
                    Err(err) => return log::error!("reading the picture: {err}"),
                };
                let mut rgba = Vec::with_capacity((w * h * 4) as usize);
                for y in 0..h as usize {
                    rgba.extend_from_slice(&data[y * row as usize..][..w as usize * 4]);
                }
                for px in rgba.as_chunks_mut::<4>().0 {
                    px[3] = 255;
                }
                then(Picture { size: (w, h), rgba });
            });
        #[cfg(not(target_arch = "wasm32"))]
        if let Err(err) = self.device.poll(wgpu::PollType::wait_indefinitely()) {
            log::error!("taking a picture: {err}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_shrink_to_the_mean_of_their_pixels() {
        let rgba = [0u8, 100, 200, 50]
            .into_iter()
            .cycle()
            .take(5 * 4)
            .flat_map(|v| [v, v, v, 255])
            .collect();
        let p = Picture { size: (5, 4), rgba }.no_wider(3);
        assert_eq!(p.size, (2, 2));
        assert_eq!(p.rgba.len(), 16);
        assert!(p.rgba.chunks(4).all(|px| px[0] > 0 && px[3] == 255));
        assert_eq!(p.no_wider(2).size, (2, 2));
    }
}
