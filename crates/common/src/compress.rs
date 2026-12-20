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
