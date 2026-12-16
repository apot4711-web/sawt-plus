use std::io::{self, Read};

pub const SAMPLE_RATE: u32 = 48_000;
pub const CHANNELS: u32 = 1;
#[allow(dead_code)]
pub const FRAME_MS: u32 = 20;
#[allow(dead_code)]
pub const FRAME_SAMPLES: usize = 960;
pub const FRAME_BYTES: usize = 1920;
#[allow(dead_code)]
pub const FRAMES_PER_SEC: u32 = 50;

/// Returns the host-side ADB authentication line. An absent token yields an
/// empty string; otherwise the ADB protocol expects `TOKEN <token>\n`.
#[allow(dead_code)]
pub fn adb_auth_line(token: Option<&str>) -> String {
    match token {
        Some(token) => format!("TOKEN {token}\n"),
        None => String::new(),
    }
}

/// Reads exact fixed-size PCM frames from a raw byte stream, mirroring Go's
/// `io.ReadFull` over ADB. Clean EOF between frames is `Ok(None)`; EOF in the
/// middle of a frame is `UnexpectedEof`.
pub struct FrameReader<R> {
    inner: R,
}

impl<R: Read> FrameReader<R> {
    pub fn new(inner: R) -> Self {
        Self { inner }
    }

    pub fn read_frame(&mut self) -> io::Result<Option<[u8; FRAME_BYTES]>> {
        let mut frame = [0u8; FRAME_BYTES];
        let mut read = 0;
        while read < FRAME_BYTES {
            match self.inner.read(&mut frame[read..]) {
                Ok(0) => {
                    if read == 0 {
                        return Ok(None);
                    }
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        format!("partial frame: got {read} of {FRAME_BYTES} bytes"),
                    ));
                }
                Ok(n) => read += n,
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(err) => return Err(err),
            }
        }
        Ok(Some(frame))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    struct ChunkedReader {
        data: Vec<u8>,
        pos: usize,
        chunk: usize,
    }

    impl Read for ChunkedReader {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if self.pos >= self.data.len() {
                return Ok(0);
            }
            let n = self.chunk.min(buf.len()).min(self.data.len() - self.pos);
            buf[..n].copy_from_slice(&self.data[self.pos..self.pos + n]);
            self.pos += n;
            Ok(n)
        }
    }

    #[test]
    fn constants_match_protocol_shape() {
        assert_eq!(SAMPLE_RATE, 48_000);
        assert_eq!(CHANNELS, 1);
        assert_eq!(FRAME_MS, 20);
        assert_eq!(FRAME_SAMPLES, 960);
        assert_eq!(FRAME_BYTES, 1_920);
        assert_eq!(FRAMES_PER_SEC, 50);
        assert_eq!(SAMPLE_RATE / 1_000 * FRAME_MS, FRAME_SAMPLES as u32);
        assert_eq!(FRAME_SAMPLES * 2, FRAME_BYTES);
        assert_eq!(1_000 / FRAME_MS, FRAMES_PER_SEC);
    }

    #[test]
    fn exact_chunking_preserves_frame_bytes_and_order() {
        let mut first = vec![0u8; FRAME_BYTES];
        let mut second = vec![0u8; FRAME_BYTES];
        for i in 0..FRAME_BYTES {
            first[i] = (i % 251) as u8;
            second[i] = ((i + 7) % 251) as u8;
        }
        let mut data = first.clone();
        data.extend_from_slice(&second);
        let mut reader = FrameReader::new(ChunkedReader {
            data,
            pos: 0,
            chunk: 137,
        });
        assert_eq!(reader.read_frame().unwrap().unwrap().as_slice(), first);
        assert_eq!(reader.read_frame().unwrap().unwrap().as_slice(), second);
        assert!(reader.read_frame().unwrap().is_none());
    }

    #[test]
    fn partial_frame_eof_is_an_error() {
        let mut reader = FrameReader::new(Cursor::new(vec![1u8; FRAME_BYTES - 1]));
        let err = reader.read_frame().unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::UnexpectedEof);
    }

    #[test]
    fn empty_stream_eof_is_clean() {
        let mut reader = FrameReader::new(Cursor::new(Vec::<u8>::new()));
        assert!(reader.read_frame().unwrap().is_none());
    }

    #[test]
    fn auth_line_matches_adb_shape() {
        assert_eq!(adb_auth_line(None), "");
        assert_eq!(adb_auth_line(Some("deadbeef")), "TOKEN deadbeef\n");
    }
}
