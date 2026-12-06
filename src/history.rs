//! The conversation so far, and its size: the sum of each message's serialized JSON,
//! which is what `max_history` bounds.

use std::io;

use crate::api::Message;

#[derive(Debug, Default)]
pub struct History {
    messages: Vec<Message>,
    bytes: usize,
}

impl History {
    pub fn new() -> History {
        History::default()
    }

    /// Append `message` and add its serialized size.
    pub fn push(&mut self, message: Message) {
        self.bytes += json_len(&message);
        self.messages.push(message);
    }

    pub fn messages(&self) -> &[Message] {
        &self.messages
    }

    /// The sum of the messages' serialized sizes, in bytes.
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    pub fn len(&self) -> usize {
        self.messages.len()
    }

    pub fn is_empty(&self) -> bool {
        self.messages.is_empty()
    }
}

/// The length of `m` as JSON, counted without building the text.
fn json_len(m: &Message) -> usize {
    struct Count(usize);
    impl io::Write for Count {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0 += buf.len();
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut c = Count(0);
    // Strings and a `Vec` of plain structs only: serializing cannot fail.
    serde_json::to_writer(&mut c, m).expect("a Message always serializes");
    c.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_are_the_sum_of_each_messages_json() {
        let msgs = [
            Message::System {
                content: "you are rig".into(),
            },
            Message::User {
                content: "héllo".into(),
            },
            Message::Tool {
                tool_call_id: "c1".into(),
                content: "line\n\"quoted\"".into(),
            },
        ];
        let mut h = History::new();
        assert_eq!((h.len(), h.bytes()), (0, 0));
        let mut expected = 0;
        for m in msgs.clone() {
            expected += serde_json::to_vec(&m).unwrap().len();
            h.push(m);
            assert_eq!(h.bytes(), expected);
        }
        assert_eq!(h.messages(), &msgs);
    }
}
