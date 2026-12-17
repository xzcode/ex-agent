//! Minimal SSE decoder for the Responses API. The payload is JSON in data: fields.
//! This is an HTTP stream, not a browser EventSource with reconnect/Last-Event-ID.
use std::str;

#[derive(Default)]
pub struct SseDecoder {
    line: Vec<u8>,
    data: Vec<String>,
    after_cr: bool,
    first_line: bool,
}

impl SseDecoder {
    pub fn new() -> Self {
        Self { first_line: true, ..Self::default() }
    }

    // Network chunk boundaries are arbitrary, even inside UTF-8 characters.
    // Keep bytes until a whole line arrives. Blank lines dispatch SSE events.
    pub fn feed(&mut self, chunk: &[u8]) -> Result<Vec<String>, str::Utf8Error> {
        let mut events = Vec::new();
        for &byte in chunk {
            if self.after_cr {
                self.after_cr = false;
                if byte == b'\n' {
                    continue; // Treat CRLF as one line ending.
                }
            }
            match byte {
                b'\r' | b'\n' => {
                    self.after_cr = byte == b'\r';
                    self.end_line(&mut events)?;
                }
                _ => self.line.push(byte),
            }
        }
        Ok(events)
    }

    fn end_line(&mut self, events: &mut Vec<String>) -> Result<(), str::Utf8Error> {
        let mut line = str::from_utf8(&self.line)?;
        if self.first_line {
            self.first_line = false;
            line = line.strip_prefix('\u{feff}').unwrap_or(line);
        }
        if line.is_empty() {
            if !self.data.is_empty() {
                events.push(self.data.join("\n"));
                self.data.clear();
            }
        } else if !line.starts_with(':') {
            let (field, value) = line.split_once(':').unwrap_or((line, ""));
            // SSE strips at most one space immediately after the colon.
            if field == "data" {
                self.data.push(value.strip_prefix(' ').unwrap_or(value).to_owned());
            }
        }
        self.line.clear();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arbitrary_chunk_boundaries_preserve_utf8_and_event_boundaries() {
        let bytes = "event: demo\r\ndata: 你好\r\n\r\n: ping\r\ndata: first\rdata: second\r\r".as_bytes();
        for split in 0..=bytes.len() {
            let mut decoder = SseDecoder::new();
            let mut events = decoder.feed(&bytes[..split]).unwrap();
            events.extend(decoder.feed(&bytes[split..]).unwrap());
            assert_eq!(events, vec!["你好", "first\nsecond"], "split={split}");
        }
    }

    #[test]
    fn one_byte_chunks_and_multiple_events_per_chunk() {
        let bytes = "data: A\n\ndata: B\n\n".as_bytes();
        let mut decoder = SseDecoder::new();
        let mut events = Vec::new();
        for byte in bytes.chunks(1) {
            events.extend(decoder.feed(byte).unwrap());
        }
        assert_eq!(events, vec!["A", "B"]);
        assert_eq!(SseDecoder::new().feed(bytes).unwrap(), vec!["A", "B"]);
    }

    #[test]
    fn unfinished_event_is_not_dispatched() {
        let mut decoder = SseDecoder::new();
        assert!(decoder.feed(b"data: partial\n").unwrap().is_empty());
        assert_eq!(decoder.feed(b"\n").unwrap(), vec!["partial"]);
    }

    #[test]
    fn comments_bom_and_one_optional_space() {
        let mut decoder = SseDecoder::new();
        let bytes = "\u{feff}: comment\n\nid: 123\nretry: 100\ndata:  two spaces\n\n".as_bytes();
        assert_eq!(decoder.feed(bytes).unwrap(), vec![" two spaces"]);
    }
}
