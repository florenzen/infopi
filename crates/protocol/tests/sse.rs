// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

use infokiosk_protocol::{SseMessage, SseParser};

fn message(event: &str, data: &str) -> SseMessage {
    SseMessage {
        event: event.into(),
        data: data.into(),
    }
}

#[test]
fn parses_events_and_skips_comments() {
    let mut parser = SseParser::default();
    let messages = parser.feed(
        b": keep-alive\n\nevent: pane-updated\ndata: {\"a\":1}\n\nevent:settings-changed\ndata:x\n\n",
    );
    assert_eq!(
        messages,
        [
            message("pane-updated", "{\"a\":1}"),
            message("settings-changed", "x")
        ]
    );
}

#[test]
fn handles_chunks_split_anywhere() {
    let stream = "event: layout-changed\r\ndata: Grüße\r\n\r\nevent: pane-updated\ndata: 2\n\n";
    for split in 0..stream.len() {
        let (a, b) = stream.as_bytes().split_at(split);
        let mut parser = SseParser::default();
        let mut messages = parser.feed(a);
        messages.extend(parser.feed(b));
        assert_eq!(
            messages,
            [
                message("layout-changed", "Grüße"),
                message("pane-updated", "2")
            ],
            "split at {split}"
        );
    }
}

#[test]
fn follows_the_field_rules() {
    let mut parser = SseParser::default();
    let messages = parser.feed(b"data: one\ndata:  two\nid: 7\nretry: 10\n\nevent: empty\n\n");
    // several data lines join with newlines, only one leading space is removed,
    // a block without data is not dispatched
    assert_eq!(messages, [message("message", "one\n two")]);

    assert!(parser.feed(b"event: unfinished\ndata: x\n").is_empty());
    assert_eq!(parser.feed(b"\n"), [message("unfinished", "x")]);
}
