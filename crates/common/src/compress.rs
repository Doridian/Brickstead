//! zstd compression for world data: the `zstd` crate natively, pure-Rust
//! `ruzstd` in wasm. Both produce and read standard zstd frames.

use thiserror::Error;

#[derive(Debug, Error)]
#[error("decompression failed: {0}")]
pub struct DecompressError(String);

#[cfg(not(target_arch = "wasm32"))]
pub fn compress(data: &[u8]) -> Vec<u8> {
    zstd::bulk::compress(data, 3).expect("compressing to memory cannot fail")
}

#[cfg(not(target_arch = "wasm32"))]
pub fn decompress(data: &[u8]) -> Result<Vec<u8>, DecompressError> {
    zstd::decode_all(data).map_err(|e| DecompressError(e.to_string()))
}

/// How far back what comes from a stranger may look, as a power of two: 8 MB,
/// which whoever unpacks it needs room for.
const WINDOW_LOG: u32 = 23;

/// The same for what may come from a stranger: refused if it comes to more
/// than `max` bytes, before there's room made for more than that.
#[cfg(not(target_arch = "wasm32"))]
pub fn decompress_upto(data: &[u8], max: usize) -> Result<Vec<u8>, DecompressError> {
    let new = || {
        let mut d = zstd::Decoder::with_buffer(data)?;
        d.window_log_max(WINDOW_LOG)?;
        Ok::<_, std::io::Error>(d)
    };
    read_upto(new().map_err(|e| DecompressError(e.to_string()))?, max)
}

#[cfg(target_arch = "wasm32")]
pub fn decompress_upto(data: &[u8], max: usize) -> Result<Vec<u8>, DecompressError> {
    read_upto(ruzstd_bounded(data)?, max)
}

/// (Without being told it takes windows of up to 100 MB, and a browser never
/// gives memory back.)
#[cfg(any(test, target_arch = "wasm32"))]
fn ruzstd_bounded(data: &[u8]) -> Result<impl std::io::Read, DecompressError> {
    let mut d = ruzstd::decoding::FrameDecoder::new();
    d.set_max_window_size(1 << WINDOW_LOG);
    ruzstd::decoding::StreamingDecoder::new_with_decoder(data, d)
        .map_err(|e| DecompressError(e.to_string()))
}

fn read_upto(from: impl std::io::Read, max: usize) -> Result<Vec<u8>, DecompressError> {
    use std::io::Read;
    let mut out = Vec::new();
    (from.take(max as u64 + 1).read_to_end(&mut out))
        .map_err(|e| DecompressError(e.to_string()))?;
    if out.len() > max {
        return Err(DecompressError("too much of it".into()));
    }
    Ok(out)
}

#[cfg(target_arch = "wasm32")]
pub fn compress(data: &[u8]) -> Vec<u8> {
    ruzstd::encoding::compress_to_vec(data, ruzstd::encoding::CompressionLevel::Fastest)
}

#[cfg(target_arch = "wasm32")]
pub fn decompress(data: &[u8]) -> Result<Vec<u8>, DecompressError> {
    use std::io::Read;
    let mut out = Vec::new();
    ruzstd::decoding::StreamingDecoder::new(data)
        .map_err(|e| DecompressError(e.to_string()))?
        .read_to_end(&mut out)
        .map_err(|e| DecompressError(e.to_string()))?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use super::*;

    fn sample() -> Vec<u8> {
        (0..100_000u32)
            .flat_map(|i| (i % 251).to_le_bytes())
            .collect()
    }

    #[test]
    fn round_trip() {
        let data = sample();
        assert_eq!(decompress(&compress(&data)).unwrap(), data);
    }

    #[test]
    fn no_more_is_unpacked_than_is_wanted() {
        let data = vec![7; 1_000_000];
        let small = compress(&data);
        assert_eq!(decompress_upto(&small, data.len()).unwrap(), data);
        assert!(decompress_upto(&small, data.len() - 1).is_err());
        assert!(decompress_upto(&small[..small.len() / 2], data.len()).is_err());
    }

    #[test]
    fn what_looks_too_far_back_is_refused_in_the_browser_too() {
        let data = vec![7; 1_000_000];
        let read = ruzstd_bounded(&compress(&data)).map(|r| read_upto(r, data.len()));
        assert_eq!(read.unwrap().unwrap(), data);
        // A frame of no size given, whose window is 16 MB: 2^(10 + 14).
        let far = [0x28, 0xb5, 0x2f, 0xfd, 0, 14 << 3, 1, 0, 0];
        assert!(ruzstd_bounded(&far).is_err());
        assert!(decompress_upto(&far, 100).is_err());
        let near = [0x28, 0xb5, 0x2f, 0xfd, 0, 13 << 3, 1, 0, 0];
        assert!(ruzstd_bounded(&near).is_ok());
        assert!(decompress_upto(&near, 100).unwrap().is_empty());
    }

    /// Native and wasm builds must read each other's output.
    #[test]
    fn zstd_and_ruzstd_interoperate() {
        let data = sample();
        let from_zstd = compress(&data);
        let mut out = Vec::new();
        ruzstd::decoding::StreamingDecoder::new(&from_zstd[..])
            .unwrap()
            .read_to_end(&mut out)
            .unwrap();
        assert_eq!(out, data);

        let from_ruzstd = ruzstd::encoding::compress_to_vec(
            &data[..],
            ruzstd::encoding::CompressionLevel::Fastest,
        );
        assert_eq!(decompress(&from_ruzstd).unwrap(), data);
    }
}
