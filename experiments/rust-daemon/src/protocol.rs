//! Control protocol messages, mirroring `internal/protocol/protocol.go`.
//! JSON tags, defaults and `omitempty` behaviour match the Go struct.

use crate::json::{self, Encodable};
use std::io::{self, Read};

pub const VERSION: i32 = 1;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Message {
    pub msg_type: String,
    pub version: i32,
    pub id: String,
    pub name: String,
    pub token: String,
    pub code: String,
    pub client: String,
    pub rate: i32,
    pub channels: i32,
    pub format: String,
    pub frame_ms: i32,
    pub pairing: bool,
    pub rtt_ms: i64,
    pub dropped: u64,
    pub clients: i32,
    pub gain: f64,
    pub mute: bool,
    pub level: f64,
    pub frames: u64,
    pub bytes: u64,
    pub error: String,
    pub retry_after: i64,
    pub t: i64,
    pub cert_sha256: String,
}

pub fn encode(m: &Message) -> Result<String, String> {
    let fields = [
        ("type", Encodable::AlwaysStr(&m.msg_type)),
        ("version", Encodable::Int(m.version as i64)),
        ("id", Encodable::Str(&m.id)),
        ("name", Encodable::Str(&m.name)),
        ("token", Encodable::Str(&m.token)),
        ("code", Encodable::Str(&m.code)),
        ("client", Encodable::Str(&m.client)),
        ("rate", Encodable::Int(m.rate as i64)),
        ("channels", Encodable::Int(m.channels as i64)),
        ("format", Encodable::Str(&m.format)),
        ("frame_ms", Encodable::Int(m.frame_ms as i64)),
        ("pairing", Encodable::Bool(m.pairing)),
        ("rtt_ms", Encodable::Int64(m.rtt_ms)),
        ("dropped", Encodable::U64(m.dropped)),
        ("clients", Encodable::Int(m.clients as i64)),
        ("gain", Encodable::Float(m.gain)),
        ("mute", Encodable::Bool(m.mute)),
        ("level", Encodable::Float(m.level)),
        ("frames", Encodable::U64(m.frames)),
        ("bytes", Encodable::U64(m.bytes)),
        ("error", Encodable::Str(&m.error)),
        ("retry_after", Encodable::Int64(m.retry_after)),
        ("t", Encodable::Int64(m.t)),
        ("cert_sha256", Encodable::Str(&m.cert_sha256)),
    ];
    Ok(json::encode_object(&fields))
}

pub fn decode(bytes: &[u8]) -> Result<Message, String> {
    let text = std::str::from_utf8(bytes)
        .map_err(|e| format!("decode control message: invalid UTF-8: {e}"))?;
    let value = json::parse(text).map_err(|e| format!("decode control message: {e}"))?;
    if !matches!(value, json::Value::Object(_)) {
        return Err("decode control message: expected JSON object".to_string());
    }
    let mut m = Message::default();
    let get_str = |key: &str| -> Result<String, String> {
        match value.get(key) {
            None | Some(json::Value::Null) => Ok(String::new()),
            Some(v) => v
                .as_str()
                .map(|s| s.to_string())
                .ok_or_else(|| format!("decode control message: field {key} is not a string")),
        }
    };
    let get_i32 = |key: &str| -> Result<i32, String> {
        match value.get(key) {
            None | Some(json::Value::Null) => Ok(0),
            Some(v) => v
                .as_i64()
                .and_then(|n| i32::try_from(n).ok())
                .ok_or_else(|| format!("decode control message: field {key} is not an integer")),
        }
    };
    let get_i64 = |key: &str| -> Result<i64, String> {
        match value.get(key) {
            None | Some(json::Value::Null) => Ok(0),
            Some(v) => v
                .as_i64()
                .ok_or_else(|| format!("decode control message: field {key} is not an integer")),
        }
    };
    let get_u64 = |key: &str| -> Result<u64, String> {
        match value.get(key) {
            None | Some(json::Value::Null) => Ok(0),
            Some(v) => v
                .as_u64()
                .ok_or_else(|| format!("decode control message: field {key} is not an integer")),
        }
    };
    let get_f64 = |key: &str| -> Result<f64, String> {
        match value.get(key) {
            None | Some(json::Value::Null) => Ok(0.0),
            Some(v) => v
                .as_f64()
                .ok_or_else(|| format!("decode control message: field {key} is not a number")),
        }
    };
    let get_bool = |key: &str| -> Result<bool, String> {
        match value.get(key) {
            None | Some(json::Value::Null) => Ok(false),
            Some(v) => v
                .as_bool()
                .ok_or_else(|| format!("decode control message: field {key} is not a bool")),
        }
    };
    m.msg_type = get_str("type")?;
    m.version = get_i32("version")?;
    m.id = get_str("id")?;
    m.name = get_str("name")?;
    m.token = get_str("token")?;
    m.code = get_str("code")?;
    m.client = get_str("client")?;
    m.rate = get_i32("rate")?;
    m.channels = get_i32("channels")?;
    m.format = get_str("format")?;
    m.frame_ms = get_i32("frame_ms")?;
    m.pairing = get_bool("pairing")?;
    m.rtt_ms = get_i64("rtt_ms")?;
    m.dropped = get_u64("dropped")?;
    m.clients = get_i32("clients")?;
    m.gain = get_f64("gain")?;
    m.mute = get_bool("mute")?;
    m.level = get_f64("level")?;
    m.frames = get_u64("frames")?;
    m.bytes = get_u64("bytes")?;
    m.error = get_str("error")?;
    m.retry_after = get_i64("retry_after")?;
    m.t = get_i64("t")?;
    m.cert_sha256 = get_str("cert_sha256")?;
    Ok(m)
}

pub fn hello(token: &str, client: &str) -> Message {
    Message {
        msg_type: "hello".into(),
        version: VERSION,
        token: token.to_string(),
        client: client.to_string(),
        ..Default::default()
    }
}

pub fn pair(code: &str, client: &str) -> Message {
    Message {
        msg_type: "pair".into(),
        version: VERSION,
        code: code.to_string(),
        client: client.to_string(),
        ..Default::default()
    }
}

pub fn ping(t: i64) -> Message {
    Message {
        msg_type: "ping".into(),
        t,
        ..Default::default()
    }
}

pub fn pong(t: i64) -> Message {
    Message {
        msg_type: "pong".into(),
        t,
        ..Default::default()
    }
}

pub const SAMPLE_RATE: u32 = 48_000;
pub const CHANNELS: u32 = 1;
pub const FRAME_MS: u32 = 20;
pub const FRAME_SAMPLES: usize = 960;
pub const FRAME_BYTES: usize = 1920;
pub const FRAMES_PER_SEC: u32 = 50;

/// Returns the host-side ADB authentication line. An absent token yields an
/// empty string; otherwise the ADB protocol expects `TOKEN <token>\n`.
pub fn adb_auth_line(token: Option<&str>) -> String {
    match token {
        Some(token) if !token.is_empty() => format!("TOKEN {token}\n"),
        _ => String::new(),
    }
}

/// Reads exact fixed-size PCM frames from a raw byte stream, mirroring Go's
/// `io.ReadFull` over ADB. Clean EOF between frames is `Ok(None)`; EOF in the
/// middle of a frame is `UnexpectedEof`.
pub struct FrameReader<R> {
    inner: R,
    frame_bytes: usize,
}

impl<R: Read> FrameReader<R> {
    pub fn new(inner: R) -> Self {
        Self {
            inner,
            frame_bytes: FRAME_BYTES,
        }
    }

    pub fn with_frame_bytes(inner: R, frame_bytes: usize) -> Self {
        Self { inner, frame_bytes }
    }

    pub fn read_frame(&mut self) -> io::Result<Option<Vec<u8>>> {
        let mut frame = vec![0u8; self.frame_bytes];
        let mut read = 0;
        while read < self.frame_bytes {
            match self.inner.read(&mut frame[read..]) {
                Ok(0) => {
                    if read == 0 {
                        return Ok(None);
                    }
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        format!("partial frame: got {read} of {} bytes", self.frame_bytes),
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
    }

    #[test]
    fn encode_omits_defaults_like_go() {
        assert_eq!(
            encode(&hello("tok", "sawt/2.3.2")).unwrap(),
            r#"{"type":"hello","version":1,"token":"tok","client":"sawt/2.3.2"}"#
        );
        assert_eq!(encode(&ping(1234)).unwrap(), r#"{"type":"ping","t":1234}"#);
        assert_eq!(
            encode(&pair("123456", "sawt/2.3.2")).unwrap(),
            r#"{"type":"pair","version":1,"code":"123456","client":"sawt/2.3.2"}"#
        );
        let ready = Message {
            msg_type: "ready".into(),
            version: 1,
            rate: 48000,
            channels: 1,
            format: "s16le".into(),
            frame_ms: 20,
            clients: 1,
            name: "Phone".into(),
            cert_sha256: "a".repeat(64),
            ..Default::default()
        };
        let encoded = encode(&ready).unwrap();
        assert!(encoded.contains("\"type\":\"ready\""));
        assert!(encoded.contains("\"rate\":48000"));
        assert!(!encoded.contains("\"token\""));
        assert!(!encoded.contains("\"pairing\""));
        let decoded = decode(encoded.as_bytes()).unwrap();
        assert_eq!(decoded, ready);
    }

    #[test]
    fn decode_handles_all_fields_and_ignores_nested() {
        let raw = br#"{"type":"stats","rtt_ms":42,"dropped":3,"clients":2,"gain":0.5,"mute":true,"frames":10,"bytes":19200,"retry_after":5,"cert_sha256":"abc","extra":{"nested":[1,2]}}"#;
        let m = decode(raw).unwrap();
        assert_eq!(m.msg_type, "stats");
        assert_eq!(m.rtt_ms, 42);
        assert_eq!(m.dropped, 3);
        assert_eq!(m.clients, 2);
        assert_eq!(m.gain, 0.5);
        assert!(m.mute);
        assert_eq!(m.frames, 10);
        assert_eq!(m.bytes, 19_200);
        assert_eq!(m.retry_after, 5);
        assert_eq!(m.cert_sha256, "abc");
    }

    #[test]
    fn decode_rejects_bad_types_and_malformed() {
        assert!(decode(b"not json").is_err());
        assert!(decode(br#"{"type":123}"#).is_err());
        assert!(decode(br#"{"rate":"48000"}"#).is_err());
    }

    #[test]
    fn decode_treats_null_scalars_as_absent_like_go() {
        let m = decode(
            br#"{"type":"ready","version":null,"id":null,"name":null,"rate":null,"channels":null,"mute":null,"pairing":null,"gain":null,"t":null,"cert_sha256":null,"clients":null}"#,
        )
        .unwrap();
        assert_eq!(m.msg_type, "ready");
        assert_eq!(m.version, 0);
        assert!(m.id.is_empty());
        assert!(m.name.is_empty());
        assert_eq!(m.rate, 0);
        assert_eq!(m.channels, 0);
        assert!(!m.mute);
        assert!(!m.pairing);
        assert_eq!(m.gain, 0.0);
        assert_eq!(m.t, 0);
        assert!(m.cert_sha256.is_empty());
        assert_eq!(m.clients, 0);
    }

    #[test]
    fn decode_rejects_non_finite_and_non_integer_numbers() {
        assert!(decode(br#"{"type":"ready","gain":1e999}"#).is_err());
        assert!(decode(br#"{"type":"ready","level":-1e999}"#).is_err());
        assert!(decode(br#"{"type":"ready","rate":48000.0}"#).is_err());
        assert!(decode(br#"{"type":"ready","rate":4.8e4}"#).is_err());
        assert!(decode(br#"{"type":"ready","t":999999999999999999999999}"#).is_err());
    }

    #[test]
    fn exact_chunking_preserves_frame_bytes_and_order() {
        let first: Vec<u8> = (0..FRAME_BYTES).map(|i| (i % 251) as u8).collect();
        let second: Vec<u8> = (0..FRAME_BYTES).map(|i| ((i + 7) % 251) as u8).collect();
        let mut data = first.clone();
        data.extend_from_slice(&second);
        let mut reader = FrameReader::new(ChunkedReader {
            data,
            pos: 0,
            chunk: 137,
        });
        assert_eq!(reader.read_frame().unwrap().unwrap(), first);
        assert_eq!(reader.read_frame().unwrap().unwrap(), second);
        assert!(reader.read_frame().unwrap().is_none());
    }

    #[test]
    fn partial_frame_eof_is_an_error() {
        let mut reader = FrameReader::new(Cursor::new(vec![1u8; FRAME_BYTES - 1]));
        let err = reader.read_frame().unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::UnexpectedEof);
        let mut reader = FrameReader::new(Cursor::new(Vec::<u8>::new()));
        assert!(reader.read_frame().unwrap().is_none());
    }

    #[test]
    fn auth_line_matches_adb_shape() {
        assert_eq!(adb_auth_line(None), "");
        assert_eq!(adb_auth_line(Some("")), "");
        assert_eq!(adb_auth_line(Some("deadbeef")), "TOKEN deadbeef\n");
    }
}
