//! The conversation so far, and its size: the sum of each message's serialized JSON,
//! which is what `max_history` bounds. Old tool results can be trimmed to a stub to keep
//! it near `history_target` (D25).

use std::io;

use crate::api::Message;

/// How a trimmed tool result begins. A result that begins so is never trimmed again.
pub const TRIMMED_PREFIX: &str = "[trimmed to save space:";

/// What a tool result of `n` bytes becomes when trimmed.
fn stub(n: usize) -> String {
    format!("{TRIMMED_PREFIX} this result was {n} bytes; call the tool again if you still need it]")
}

/// What one `History::trim` did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Trim {
    /// Tool results replaced by a stub.
    pub results: u32,
    /// The history's size before and after, in bytes.
    pub before: usize,
    pub after: usize,
}

#[derive(Debug, Default)]
pub struct History {
    messages: Vec<Message>,
    bytes: usize,
}

impl History {
    pub fn new() -> History {
        History::default()
    }

    /// A history of `messages`, as loaded from a session; their size is counted afresh.
    pub fn from_messages(messages: Vec<Message>) -> History {
        let bytes = messages.iter().map(json_len).sum();
        History { messages, bytes }
    }

    /// Make `content` the system prompt: it replaces the first message if that is a
    /// system message, else it is inserted before the others.
    pub fn replace_system(&mut self, content: String) {
        let system = Message::System { content };
        self.bytes += json_len(&system);
        match self.messages.first_mut() {
            Some(first @ Message::System { .. }) => {
                self.bytes -= json_len(first);
                *first = system;
            }
            _ => self.messages.insert(0, system),
        }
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

    /// While the history is over `target` bytes, replaces the oldest tool result by a stub
    /// naming its size (D25). The last `keep` tool results, results already trimmed and
    /// every other kind of message stay as they are, and every tool call keeps a result.
    /// Stops at the target or when nothing is left to trim; `None` if nothing was trimmed.
    pub fn trim(&mut self, target: usize, keep: usize) -> Option<Trim> {
        let before = self.bytes;
        let tools = self
            .messages
            .iter()
            .filter(|m| matches!(m, Message::Tool { .. }))
            .count();
        let mut trimmable = tools.saturating_sub(keep);
        let mut results = 0;
        for m in &mut self.messages {
            if self.bytes <= target || trimmable == 0 {
                break;
            }
            let Message::Tool { content, .. } = m else {
                continue;
            };
            trimmable -= 1;
            let replacement = stub(content.len());
            // A stub is never trimmed again, and a result no longer than its stub is kept:
            // the stub has nothing to escape, so a longer result is never shorter as JSON.
            if content.starts_with(TRIMMED_PREFIX) || content.len() <= replacement.len() {
                continue;
            }
            let old = json_len(m);
            if let Message::Tool { content, .. } = m {
                *content = replacement;
            }
            self.bytes = self.bytes - old + json_len(m);
            results += 1;
        }
        (results > 0).then_some(Trim {
            results,
            before,
            after: self.bytes,
        })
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

    #[test]
    fn from_messages_counts_the_bytes_afresh() {
        let msgs = vec![
            Message::System {
                content: "you are rig".into(),
            },
            Message::User {
                content: "héllo".into(),
            },
        ];
        let mut pushed = History::new();
        for m in msgs.clone() {
            pushed.push(m);
        }
        let h = History::from_messages(msgs.clone());
        assert_eq!(h.messages(), &msgs[..]);
        assert_eq!(h.bytes(), pushed.bytes());
        assert_eq!(History::from_messages(Vec::new()).bytes(), 0);
    }

    #[test]
    fn replace_system_replaces_the_first_or_inserts_one() {
        let user = Message::User {
            content: "task".into(),
        };
        let system = |c: &str| Message::System { content: c.into() };
        let recount = |h: &History| -> usize { h.messages().iter().map(json_len).sum() };

        let mut h = History::from_messages(vec![system("old, and long"), user.clone()]);
        h.replace_system("new".into());
        assert_eq!(h.messages(), [system("new"), user.clone()]);
        assert_eq!(h.bytes(), recount(&h));

        let mut h = History::from_messages(vec![user.clone()]);
        h.replace_system("new".into());
        assert_eq!(h.messages(), [system("new"), user.clone()]);
        assert_eq!(h.bytes(), recount(&h));

        let mut h = History::new();
        h.replace_system("new".into());
        assert_eq!(h.messages(), [system("new")]);
        assert_eq!(h.bytes(), recount(&h));
    }

    fn tool(id: &str, len: usize) -> Message {
        Message::Tool {
            tool_call_id: id.into(),
            content: "x".repeat(len),
        }
    }

    fn content(h: &History, i: usize) -> &str {
        match &h.messages()[i] {
            Message::System { content }
            | Message::User { content }
            | Message::Tool { content, .. } => content,
            Message::Assistant { content, .. } => content.as_deref().unwrap_or(""),
        }
    }

    fn recounted(h: &History) -> usize {
        h.messages()
            .iter()
            .map(|m| serde_json::to_vec(m).unwrap().len())
            .sum()
    }

    /// system, user, then `n` pairs of an assistant message and a 1000-byte tool result:
    /// the results are at 3, 5, 7, …
    fn long(n: usize) -> History {
        let mut h = History::new();
        h.push(Message::System {
            content: "s".repeat(1000),
        });
        h.push(Message::User {
            content: "u".repeat(1000),
        });
        for i in 0..n {
            h.push(Message::Assistant {
                content: Some("a".repeat(1000)),
                tool_calls: Vec::new(),
            });
            h.push(tool(&format!("c{i}"), 1000));
        }
        h
    }

    #[test]
    fn trims_oldest_first_and_stops_at_the_target() {
        let mut h = long(6);
        let before = h.bytes();
        let t = h.trim(before - 1500, 0).unwrap();
        assert_eq!(
            t.results, 2,
            "one stub saves under 1000 bytes, so two are needed"
        );
        assert_eq!((t.before, t.after), (before, h.bytes()));
        assert!(h.bytes() <= before - 1500);
        assert!(
            content(&h, 3).starts_with(TRIMMED_PREFIX),
            "{}",
            content(&h, 3)
        );
        assert!(content(&h, 3).contains("1000 bytes"));
        assert!(content(&h, 5).starts_with(TRIMMED_PREFIX));
        assert_eq!(content(&h, 7), "x".repeat(1000));
        assert_eq!(h.bytes(), recounted(&h));
    }

    #[test]
    fn keeps_the_last_results_and_every_other_message() {
        let mut h = long(5);
        let t = h.trim(0, 2).unwrap();
        assert_eq!(t.results, 3);
        for i in [3, 5, 7] {
            assert!(content(&h, i).starts_with(TRIMMED_PREFIX));
        }
        for i in [9, 11] {
            assert_eq!(content(&h, i), "x".repeat(1000));
        }
        assert_eq!(content(&h, 0), "s".repeat(1000));
        assert_eq!(content(&h, 1), "u".repeat(1000));
        for i in [2, 4, 6, 8, 10] {
            assert_eq!(content(&h, i), "a".repeat(1000));
        }
        assert_eq!(h.bytes(), recounted(&h));
        assert_eq!(h.len(), 12, "no message is removed");
    }

    #[test]
    fn a_stub_is_never_trimmed_again() {
        let mut h = long(3);
        h.trim(0, 1).unwrap();
        let stubbed = content(&h, 3).to_owned();
        assert_eq!(h.trim(0, 1), None);
        assert_eq!(
            content(&h, 3),
            stubbed,
            "still names the original 1000 bytes"
        );
        // A stub counts among the kept results, so keeping fewer trims only the whole one.
        assert_eq!(h.trim(0, 0).unwrap().results, 1);
        assert_eq!(h.bytes(), recounted(&h));
    }

    #[test]
    fn nothing_to_trim_is_none() {
        let mut h = long(3);
        let bytes = h.bytes();
        assert_eq!(h.trim(bytes, 0), None, "already at the target");
        assert_eq!(h.trim(0, 3), None, "every result kept");
        let mut short = History::new();
        short.push(Message::System {
            content: "s".into(),
        });
        short.push(tool("c0", 10));
        short.push(tool("c1", 10));
        assert_eq!(
            short.trim(0, 0),
            None,
            "results shorter than a stub are kept"
        );
        assert_eq!(h.bytes(), bytes);
    }
}
