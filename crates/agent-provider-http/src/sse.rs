use agent_protocol::{ErrorKind, ModelError};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SseEvent {
    pub event: Option<String>,
    pub data: String,
    pub id: Option<String>,
    pub retry: Option<u64>,
}

/// Byte-oriented WHATWG event-stream framing, independent of model JSON.
pub struct SseDecoder {
    line: Vec<u8>,
    data: Vec<String>,
    event: Option<String>,
    id: Option<String>,
    retry: Option<u64>,
    after_cr: bool,
    first_line: bool,
    event_bytes: usize,
    limit: usize,
}
impl SseDecoder {
    pub fn new(max_event_bytes: usize) -> Self {
        Self {
            line: Vec::new(),
            data: Vec::new(),
            event: None,
            id: None,
            retry: None,
            after_cr: false,
            first_line: true,
            event_bytes: 0,
            limit: max_event_bytes,
        }
    }
    pub fn push(&mut self, bytes: &[u8]) -> Result<Vec<SseEvent>, ModelError> {
        let mut events = Vec::new();
        for &b in bytes {
            if self.after_cr {
                self.after_cr = false;
                if b == b'\n' {
                    continue;
                }
            }
            self.event_bytes = self
                .event_bytes
                .checked_add(1)
                .ok_or_else(|| protocol("SSE event too large"))?;
            if self.event_bytes > self.limit {
                return Err(protocol("SSE event exceeds configured byte limit"));
            }
            if b == b'\r' || b == b'\n' {
                self.process_line(&mut events)?;
                self.after_cr = b == b'\r';
            } else {
                self.line.push(b);
            }
        }
        Ok(events)
    }
    fn process_line(&mut self, out: &mut Vec<SseEvent>) -> Result<(), ModelError> {
        let bytes = std::mem::take(&mut self.line);
        let raw =
            std::str::from_utf8(&bytes).map_err(|_| protocol("SSE contains invalid UTF-8"))?;
        let line = if self.first_line {
            self.first_line = false;
            raw.strip_prefix('\u{feff}').unwrap_or(raw)
        } else {
            raw
        };
        if line.is_empty() {
            if !self.data.is_empty() {
                out.push(SseEvent {
                    event: self.event.take(),
                    data: self.data.join("\n"),
                    id: self.id.clone(),
                    retry: self.retry,
                });
            }
            self.event = None;
            self.data.clear();
            self.event_bytes = 0;
            return Ok(());
        }
        if line.starts_with(':') {
            return Ok(());
        }
        let (field, value) = line.split_once(':').unwrap_or((line, ""));
        let value = value.strip_prefix(' ').unwrap_or(value);
        match field {
            "data" => self.data.push(value.to_owned()),
            "event" => self.event = (!value.is_empty()).then(|| value.to_owned()),
            "id" if !value.contains('\0') => self.id = Some(value.to_owned()),
            "retry" if !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()) => {
                self.retry = value.parse().ok()
            }
            _ => {}
        }
        Ok(())
    }
    pub fn finish(&self) -> Result<(), ModelError> {
        if !self.line.is_empty() || !self.data.is_empty() {
            Err(protocol("SSE ended inside an event"))
        } else {
            Ok(())
        }
    }
}
fn protocol(message: &str) -> ModelError {
    ModelError::new(ErrorKind::Protocol, message)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_split_utf8_bom_crlf_multiline_and_persistent_id() {
        let source = "\u{feff}: comment\r\nid: 7\r\nevent: chunk\r\nretry: 120\r\ndata: 你好\r\ndata: world\r\n\r\ndata: again\r\n\r\n".as_bytes();
        for split in 0..=source.len() {
            let mut decoder = SseDecoder::new(4096);
            let mut events = decoder.push(&source[..split]).unwrap();
            events.extend(decoder.push(&source[split..]).unwrap());
            decoder.finish().unwrap();
            assert_eq!(events.len(), 2);
            assert_eq!(events[0].data, "你好\nworld");
            assert_eq!(events[0].event.as_deref(), Some("chunk"));
            assert_eq!(events[1].id.as_deref(), Some("7"));
            assert_eq!(events[1].retry, Some(120));
        }
    }
    #[test]
    fn empty_data_is_an_event_but_comments_are_not() {
        let mut decoder = SseDecoder::new(100);
        assert_eq!(decoder.push(b":keepalive\n\ndata:\n\n").unwrap().len(), 1);
    }
    #[test]
    fn incomplete_invalid_utf8_and_limits_fail() {
        let mut decoder = SseDecoder::new(100);
        decoder.push(b"data: incomplete").unwrap();
        assert!(decoder.finish().is_err());
        assert!(SseDecoder::new(100).push(b"data: \xff\n\n").is_err());
        assert!(SseDecoder::new(5).push(b"data: long\n\n").is_err());
    }
}
