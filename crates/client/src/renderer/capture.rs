//! Dev aid: a frame saved as a picture (native only).

use super::Renderer;

impl Renderer {
    /// Save the next rendered frame as a PNG (native only).
    pub fn capture_next_frame(&mut self, path: std::path::PathBuf) {
        self.capture = Some(path);
    }

    /// Finish `encoder` with a copy of `texture` and write it out as PNG.
    pub(super) fn save_frame(
        &self,
        mut encoder: wgpu::CommandEncoder,
        path: &std::path::Path,
    ) -> anyhow::Result<()> {
        let light: usize = self.world.sections.values().map(|s| s.light_bytes).sum();
        log::info!(
            "light of {} sections: {:.0} MB",
            self.world.sections.len(),
            light as f64 / 1e6
        );
        let texture = self
            .post
            .picture(&self.device, &mut encoder, self.targets.size);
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
        let slice = buffer.slice(..);
        slice.map_async(wgpu::MapMode::Read, |r| r.expect("map capture buffer"));
        self.device.poll(wgpu::PollType::wait_indefinitely())?;

        let data = slice.get_mapped_range()?;
        let mut pixels = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h as usize {
            for px in data[y * row as usize..][..w as usize * 4]
                .as_chunks::<4>()
                .0
            {
                let &[r, g, b, _] = px;
                pixels.extend([r, g, b, 255]);
            }
        }
        let mut enc =
            png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(path)?), w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header()?.write_image_data(&pixels)?;
        log::info!("saved {}", path.display());
        Ok(())
    }
}
