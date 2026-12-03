//! Incremental Server-Sent Events decoding.
//!
//! Providers hand us arbitrary TCP chunks. This decoder turns them into whole
//! `data:` payloads and is deliberately testable without a network.

#[derive(Default)]
pub struct SseDecoder {
    buffer: String,
}

impl SseDecoder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Feed a chunk, returning complete event data blocks.
    pub fn push(&mut self, chunk: &str) -> Vec<String> {
        self.buffer.push_str(chunk);
        let mut events = Vec::new();
        while let Some(idx) = self.buffer.find("\n\n") {
            let block: String = self.buffer.drain(..idx + 2).collect();
            if let Some(data) = parse_block(&block) {
                events.push(data);
            }
        }
        // Tolerate CRLF separators.
        if self.buffer.contains("\r\n\r\n") {
            while let Some(idx) = self.buffer.find("\r\n\r\n") {
                let block: String = self.buffer.drain(..idx + 4).collect();
                if let Some(data) = parse_block(&block) {
                    events.push(data);
                }
            }
        }
        events
    }

    /// Flush any trailing unterminated block (some servers omit the final blank line).
    pub fn finish(&mut self) -> Option<String> {
        if self.buffer.trim().is_empty() {
            self.buffer.clear();
            return None;
        }
        let block = std::mem::take(&mut self.buffer);
        parse_block(&block)
    }
}

fn parse_block(block: &str) -> Option<String> {
    let mut data: Vec<&str> = Vec::new();
    for line in block.lines() {
        let line = line.trim_end_matches('\r');
        if let Some(rest) = line.strip_prefix("data:") {
            data.push(rest.strip_prefix(' ').unwrap_or(rest));
        }
    }
    if data.is_empty() {
        None
    } else {
        Some(data.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_multiline_and_multiple_events() {
        let mut d = SseDecoder::new();
        let out = d.push("data: {\"a\":1}\n\ndata: hello\ndata: world\n\n");
        assert_eq!(out, vec!["{\"a\":1}".to_string(), "hello\nworld".to_string()]);
    }

    #[test]
    fn handles_split_chunks_and_done() {
        let mut d = SseDecoder::new();
        assert!(d.push("data: {\"x\"").is_empty());
        assert_eq!(d.push(": 2}\n\ndata: [DONE]\n\n"), vec!["{\"x\": 2}", "[DONE]"]);
    }
}
