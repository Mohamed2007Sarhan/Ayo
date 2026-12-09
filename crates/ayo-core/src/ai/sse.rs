//! Incremental Server-Sent-Events parser.
//!
//! Network chunks can split an event anywhere (even inside a UTF-8 character),
//! so we buffer raw bytes and only decode complete lines.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SseEvent {
    pub event: Option<String>,
    pub data: String,
}

#[derive(Default)]
pub struct SseParser {
    buf: Vec<u8>,
    event: Option<String>,
    data: Vec<String>,
}

impl SseParser {
    pub fn new() -> Self { Self::default() }

    /// Feed bytes; returns every event completed by this chunk.
    pub fn feed(&mut self, chunk: &[u8]) -> Vec<SseEvent> {
        self.buf.extend_from_slice(chunk);
        let mut out = Vec::new();
        loop {
            let Some(pos) = self.buf.iter().position(|&b| b == b'\n' || b == b'\r') else { break };
            // A trailing \r might be the first half of \r\n; wait for more bytes.
            if self.buf[pos] == b'\r' && pos + 1 == self.buf.len() {
                break;
            }
            let mut line: Vec<u8> = self.buf.drain(..=pos).collect();
            let term = line.pop().unwrap();
            if term == b'\r' && self.buf.first() == Some(&b'\n') {
                self.buf.remove(0);
            }
            let line = String::from_utf8_lossy(&line).into_owned();
            self.handle_line(&line, &mut out);
        }
        out
    }

    /// Call when the connection closes: a final event without trailing blank line is still delivered.
    pub fn finish(&mut self) -> Vec<SseEvent> {
        let mut out = Vec::new();
        if !self.buf.is_empty() {
            let raw = std::mem::take(&mut self.buf);
            let line = String::from_utf8_lossy(&raw).trim_end_matches(['\r', '\n']).to_string();
            self.handle_line(&line, &mut out);
        }
        self.dispatch(&mut out);
        out
    }

    fn handle_line(&mut self, line: &str, out: &mut Vec<SseEvent>) {
        if line.is_empty() {
            self.dispatch(out);
        } else if line.starts_with(':') {
            // comment / keep-alive
        } else {
            let (field, value) = match line.split_once(':') {
                Some((f, v)) => (f, v.strip_prefix(' ').unwrap_or(v)),
                None => (line, ""),
            };
            match field {
                "data" => self.data.push(value.to_string()),
                "event" => self.event = Some(value.to_string()),
                _ => {} // id / retry / unknown ignored
            }
        }
    }

    fn dispatch(&mut self, out: &mut Vec<SseEvent>) {
        if self.data.is_empty() {
            self.event = None;
            return;
        }
        out.push(SseEvent { event: self.event.take(), data: self.data.join("\n") });
        self.data.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(evs: &[SseEvent]) -> Vec<&str> { evs.iter().map(|e| e.data.as_str()).collect() }

    #[test]
    fn parses_basic_events() {
        let mut p = SseParser::new();
        let evs = p.feed(b"data: one\n\ndata: two\n\n");
        assert_eq!(data(&evs), ["one", "two"]);
    }

    #[test]
    fn handles_chunk_split_anywhere() {
        let input = b"data: {\"a\":1}\n\ndata: [DONE]\n\n";
        for split in 0..input.len() {
            let mut p = SseParser::new();
            let mut evs = p.feed(&input[..split]);
            evs.extend(p.feed(&input[split..]));
            assert_eq!(data(&evs), ["{\"a\":1}", "[DONE]"], "split at {split}");
        }
    }

    #[test]
    fn handles_split_inside_utf8_char() {
        let input = "data: héllo 日本\n\n".as_bytes();
        for split in 0..input.len() {
            let mut p = SseParser::new();
            let mut evs = p.feed(&input[..split]);
            evs.extend(p.feed(&input[split..]));
            assert_eq!(data(&evs), ["héllo 日本"], "split at {split}");
        }
    }

    #[test]
    fn crlf_and_cr_line_endings() {
        let mut p = SseParser::new();
        // A trailing lone CR is ambiguous (could be half of CRLF), so it is held back...
        assert_eq!(data(&p.feed(b"data: a\r\n\r\ndata: b\r\r")), ["a"]);
        // ...and resolved by the next byte or by end-of-stream.
        assert_eq!(data(&p.finish()), ["b"]);
        let mut p = SseParser::new();
        assert_eq!(data(&p.feed(b"data: c\r\rdata: d\r\rx")), ["c", "d"]);
    }

    #[test]
    fn crlf_split_between_cr_and_lf() {
        let mut p = SseParser::new();
        let mut evs = p.feed(b"data: a\r\n\r");
        evs.extend(p.feed(b"\n"));
        assert_eq!(data(&evs), ["a"]);
    }

    #[test]
    fn multiline_data_comments_and_named_events() {
        let mut p = SseParser::new();
        let evs = p.feed(b": keep-alive\nevent: msg\ndata: l1\ndata: l2\n\n");
        assert_eq!(evs.len(), 1);
        assert_eq!(evs[0].event.as_deref(), Some("msg"));
        assert_eq!(evs[0].data, "l1\nl2");
    }

    #[test]
    fn finish_flushes_unterminated_event() {
        let mut p = SseParser::new();
        assert!(p.feed(b"data: tail").is_empty());
        assert_eq!(data(&p.finish()), ["tail"]);
    }

    #[test]
    fn empty_data_field_value_without_space() {
        let mut p = SseParser::new();
        assert_eq!(data(&p.feed(b"data:x\n\n")), ["x"]);
    }
}
