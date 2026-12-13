//! Asking the user before a tool acts (D16, D21): a `Request` says what would happen, a
//! `Confirm` answers it with a `Decision`. The tools turn a decision other than `Yes` into
//! one of the result texts here, so the model can tell a refusal from no one to ask.

use std::cell::RefCell;

/// The shell's result when the user says no.
pub const DECLINED: &str = "error: the user declined to run this command";

/// The shell's result when there is no one to ask (stdin is not a terminal), so that the
/// model does not take it for the user's refusal, and knows no shell command will run.
pub const CANNOT_ASK: &str = "error: not run: rig cannot ask the user to confirm commands \
(stdin is not a terminal), so no shell command can run in this run";

/// The file tools' result when the user says no.
pub const DECLINED_WRITE: &str = "error: the user declined this change";

/// The file tools' result when there is no one to ask.
pub const CANNOT_ASK_WRITE: &str = "error: not changed: rig cannot ask the user to confirm \
file changes (stdin is not a terminal), so no file can be written in this run";

/// What a tool asks the user to allow. Every text in it comes from the model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request<'r> {
    /// Run a shell command line.
    Command { command: &'r str },
    /// Write a whole file. `replaces` is the old file's size, `None` for a new file.
    Write {
        path: &'r str,
        replaces: Option<u64>,
        content: &'r str,
    },
    /// Replace `old_text` with `new_text` in a file.
    Edit {
        path: &'r str,
        old_text: &'r str,
        new_text: &'r str,
    },
}

/// What the user (or the absence of one) said about a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// Go ahead.
    Yes,
    /// The user refused.
    No,
    /// The user could not be asked; nothing happens.
    CannotAsk,
    /// The user stopped the task instead of answering (D41); nothing happens.
    Interrupted,
}

impl From<bool> for Decision {
    fn from(yes: bool) -> Decision {
        if yes { Decision::Yes } else { Decision::No }
    }
}

/// Asks the user whether a request may go ahead.
pub trait Confirm {
    /// The time spent here is not counted against max_time (D16).
    fn confirm(&mut self, request: &Request) -> Decision;
}

/// Several tools asking through one `Confirm` (the terminal is one): each holds a
/// `&RefCell` of it. Asking never calls back into a tool, so the borrow cannot clash.
impl<C: Confirm + ?Sized> Confirm for &RefCell<C> {
    fn confirm(&mut self, request: &Request) -> Decision {
        self.borrow_mut().confirm(request)
    }
}

/// What `--yes` granted (D22): the kinds of request that go ahead without asking.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Grants {
    /// `write_file` and `edit_file`.
    pub write: bool,
    /// `shell`.
    pub shell: bool,
}

impl Grants {
    /// `write`, `shell` or `all`, comma-separated; anything else is an error naming it.
    pub fn parse(s: &str) -> Result<Grants, String> {
        let mut grants = Grants::default();
        for kind in s.split(',') {
            match kind {
                "write" => grants.write = true,
                "shell" => grants.shell = true,
                "all" => grants = Grants::ALL,
                "" => return Err(format!("--yes needs write, shell or all, not `{s}`")),
                other => {
                    return Err(format!(
                        "--yes: unknown kind `{other}`; use write, shell or all"
                    ));
                }
            }
        }
        Ok(grants)
    }

    /// Everything granted.
    pub const ALL: Grants = Grants {
        write: true,
        shell: true,
    };

    /// Both sets of grants together.
    pub fn and(self, other: Grants) -> Grants {
        Grants {
            write: self.write || other.write,
            shell: self.shell || other.shell,
        }
    }

    /// Whether `request` goes ahead without asking.
    pub fn covers(&self, request: &Request) -> bool {
        match request {
            Request::Command { .. } => self.shell,
            Request::Write { .. } | Request::Edit { .. } => self.write,
        }
    }
}

/// A `Confirm` that says Yes to granted requests without asking, and asks `inner` about
/// the rest.
pub struct Policy<'a> {
    pub grants: Grants,
    pub inner: &'a mut dyn Confirm,
}

impl Confirm for Policy<'_> {
    fn confirm(&mut self, request: &Request) -> Decision {
        if self.grants.covers(request) {
            Decision::Yes
        } else {
            self.inner.confirm(request)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grants_parse_each_kind_and_lists() {
        let g = |write, shell| Grants { write, shell };
        assert_eq!(Grants::parse("write"), Ok(g(true, false)));
        assert_eq!(Grants::parse("shell"), Ok(g(false, true)));
        assert_eq!(Grants::parse("all"), Ok(g(true, true)));
        assert_eq!(Grants::parse("write,shell"), Ok(g(true, true)));
        assert_eq!(Grants::parse("shell,write,shell"), Ok(g(true, true)));
    }

    #[test]
    fn grants_refuse_anything_else() {
        assert_eq!(
            Grants::parse(""),
            Err("--yes needs write, shell or all, not ``".to_owned())
        );
        assert_eq!(
            Grants::parse("read"),
            Err("--yes: unknown kind `read`; use write, shell or all".to_owned())
        );
        assert_eq!(
            Grants::parse("write,"),
            Err("--yes needs write, shell or all, not `write,`".to_owned())
        );
        assert!(Grants::parse("Write").is_err());
        assert!(Grants::parse("write, shell").is_err());
    }

    /// Answers `No` and records how often it was asked.
    struct Counting(usize);

    impl Confirm for Counting {
        fn confirm(&mut self, _: &Request) -> Decision {
            self.0 += 1;
            Decision::No
        }
    }

    const COMMAND: Request = Request::Command { command: "ls" };
    const WRITE: Request = Request::Write {
        path: "a",
        replaces: None,
        content: "x",
    };
    const EDIT: Request = Request::Edit {
        path: "a",
        old_text: "x",
        new_text: "y",
    };

    #[test]
    fn policy_answers_granted_kinds_without_asking() {
        let mut inner = Counting(0);
        let mut p = Policy {
            grants: Grants::parse("write").unwrap(),
            inner: &mut inner,
        };
        assert_eq!(p.confirm(&WRITE), Decision::Yes);
        assert_eq!(p.confirm(&EDIT), Decision::Yes);
        assert_eq!(p.confirm(&COMMAND), Decision::No);
        assert_eq!(inner.0, 1);

        let mut inner = Counting(0);
        let mut p = Policy {
            grants: Grants::parse("shell").unwrap(),
            inner: &mut inner,
        };
        assert_eq!(p.confirm(&COMMAND), Decision::Yes);
        assert_eq!(p.confirm(&WRITE), Decision::No);
        assert_eq!(p.confirm(&EDIT), Decision::No);
        assert_eq!(inner.0, 2);
    }

    #[test]
    fn policy_without_grants_asks_every_time() {
        let mut inner = Counting(0);
        let mut p = Policy {
            grants: Grants::default(),
            inner: &mut inner,
        };
        for r in [COMMAND, WRITE, EDIT] {
            assert_eq!(p.confirm(&r), Decision::No);
        }
        assert_eq!(inner.0, 3);
    }

    #[test]
    fn policy_with_all_never_asks() {
        let mut inner = Counting(0);
        let mut p = Policy {
            grants: Grants::ALL,
            inner: &mut inner,
        };
        for r in [COMMAND, WRITE, EDIT] {
            assert_eq!(p.confirm(&r), Decision::Yes);
        }
        assert_eq!(inner.0, 0);
    }
}
