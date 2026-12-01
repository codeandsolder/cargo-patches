//! Compression algorithms for TLS 1.3 certificate compression.

use std::io::{self, Write};

use brotli::{CompressorWriter as BrotliEncoder, Decompressor as BrotliDecoder};
use flate2::{Compression, read::ZlibDecoder, write::ZlibEncoder};
use wreq::tls::compress::{CertificateCompressionAlgorithm, CertificateCompressor, Codec};
use zstd::stream::{Decoder as ZstdDecoder, Encoder as ZstdEncoder};

#[derive(Debug)]
pub struct BrotliCompressor;

#[derive(Debug)]
pub struct ZlibCompressor;

#[derive(Debug)]
pub struct ZstdCompressor;

impl CertificateCompressor for BrotliCompressor {
    fn compress(&self) -> Codec {
        Codec::Pointer(|input, output| {
            let mut writer = BrotliEncoder::new(output, input.len(), 11, 32);
            writer.write_all(input)?;
            writer.flush()?;
            Ok(())
        })
    }

    fn decompress(&self) -> Codec {
        Codec::Pointer(|input, output| {
            let mut reader = BrotliDecoder::new(input, 4096);
            io::copy(&mut reader, output)?;
            Ok(())
        })
    }

    fn algorithm(&self) -> CertificateCompressionAlgorithm {
        CertificateCompressionAlgorithm::BROTLI
    }
}

impl CertificateCompressor for ZlibCompressor {
    fn compress(&self) -> Codec {
        Codec::Pointer(|input, output| {
            let mut encoder = ZlibEncoder::new(output, Compression::default());
            encoder.write_all(input)?;
            encoder.finish()?;
            Ok(())
        })
    }

    fn decompress(&self) -> Codec {
        Codec::Pointer(|input, output| {
            let mut reader = ZlibDecoder::new(input);
            io::copy(&mut reader, output)?;
            Ok(())
        })
    }

    fn algorithm(&self) -> CertificateCompressionAlgorithm {
        CertificateCompressionAlgorithm::ZLIB
    }
}

impl CertificateCompressor for ZstdCompressor {
    fn compress(&self) -> Codec {
        Codec::Pointer(|input, output| {
            let mut encoder = ZstdEncoder::new(output, 0)?;
            encoder.write_all(input)?;
            encoder.finish()?;
            Ok(())
        })
    }

    fn decompress(&self) -> Codec {
        Codec::Pointer(|input, output| {
            let mut reader = ZstdDecoder::new(input)?;
            io::copy(&mut reader, output)?;
            Ok(())
        })
    }

    fn algorithm(&self) -> CertificateCompressionAlgorithm {
        CertificateCompressionAlgorithm::ZSTD
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zlib_certificate_codec_round_trip() -> io::Result<()> {
        let compressor = ZlibCompressor;
        let Codec::Pointer(encode) = compressor.compress() else {
            return Err(io::Error::other("expected zlib encode function"));
        };
        let Codec::Pointer(decode) = compressor.decompress() else {
            return Err(io::Error::other("expected zlib decode function"));
        };
        assert_eq!(compressor.algorithm(), CertificateCompressionAlgorithm::ZLIB);
        // Exercise both the encoder's output and an independent precomputed
        // zlib stream, so agreement is not just a shared round-trip defect.
        let mut output = Vec::new();
        encode(b"certificate chain sample", &mut output)?;
        let mut decoded = Vec::new();
        decode(&output, &mut decoded)?;
        assert_eq!(decoded, b"certificate chain sample");
        let known = [0x78, 0x9c, 0xcb, 0x48, 0xcd, 0xc9, 0xc9, 0x07, 0x00, 0x06, 0x2c, 0x02, 0x15];
        decoded.clear();
        decode(&known, &mut decoded)?;
        assert_eq!(decoded, b"hello");
        Ok(())
    }
}
