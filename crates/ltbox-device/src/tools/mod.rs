//! Device tools that work over a booted tablet's ADB shell.

pub mod install;
pub mod package_rules;
pub mod packages;
pub mod play;
pub mod setup;

use std::path::Path;
use std::time::Duration;

use crate::adb::{AdbError, AdbManager};

/// The parts of an ADB connection the tools need, so they can run against a
/// scripted fake. A shell `Err` means the connection dropped; a push `Err` can
/// also be a local file or a refused write on a live one.
pub trait DeviceShell {
    fn shell(&mut self, cmd: &str) -> Result<String, AdbError>;
    fn push_file(&mut self, local: &Path, remote: &str) -> Result<(), AdbError>;
    fn pause(&mut self, d: Duration);
}

impl DeviceShell for AdbManager {
    fn shell(&mut self, cmd: &str) -> Result<String, AdbError> {
        AdbManager::shell(self, cmd)
    }

    fn push_file(&mut self, local: &Path, remote: &str) -> Result<(), AdbError> {
        AdbManager::push_file(self, local, remote)
    }

    fn pause(&mut self, d: Duration) {
        std::thread::sleep(d);
    }
}

/// Whether `s` is safe to place in a shell command as a package name.
pub fn is_package_name(s: &str) -> bool {
    let is_segment = |part: &str| {
        part.starts_with(|c: char| c.is_ascii_alphabetic())
            && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    };
    s == "android" || (s.contains('.') && s.split('.').all(is_segment))
}

#[cfg(test)]
#[derive(Debug, PartialEq)]
pub(crate) enum Event {
    Shell(String),
    Push(std::path::PathBuf, String),
    Pause(Duration),
}

/// Replies to each command from its own queue and panics on any other.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct FakeShell {
    replies:
        std::collections::HashMap<String, std::collections::VecDeque<Result<String, AdbError>>>,
    push_failures: Vec<String>,
    pub(crate) log: Vec<Event>,
}

#[cfg(test)]
impl FakeShell {
    pub(crate) fn reply(&mut self, cmd: &str, output: &str) {
        self.queue(cmd, Ok(output.to_string()));
    }

    /// Queue a lost connection.
    pub(crate) fn fail(&mut self, cmd: &str) {
        self.queue(cmd, Err(AdbError::CommandFailed("device gone".into())));
    }

    /// Fail the next push to `remote`.
    pub(crate) fn fail_push(&mut self, remote: &str) {
        self.push_failures.push(remote.into());
    }

    fn queue(&mut self, cmd: &str, reply: Result<String, AdbError>) {
        self.replies.entry(cmd.into()).or_default().push_back(reply);
    }
}

#[cfg(test)]
impl DeviceShell for FakeShell {
    fn shell(&mut self, cmd: &str) -> Result<String, AdbError> {
        self.log.push(Event::Shell(cmd.into()));
        self.replies
            .get_mut(cmd)
            .and_then(std::collections::VecDeque::pop_front)
            .unwrap_or_else(|| panic!("unexpected command: {cmd}"))
    }

    fn push_file(&mut self, local: &Path, remote: &str) -> Result<(), AdbError> {
        self.log.push(Event::Push(local.into(), remote.into()));
        if let Some(n) = self.push_failures.iter().position(|r| r == remote) {
            self.push_failures.remove(n);
            return Err(AdbError::CommandFailed("push failed".into()));
        }
        Ok(())
    }

    fn pause(&mut self, d: Duration) {
        self.log.push(Event::Pause(d));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_names_are_validated() {
        for good in ["android", "com.foo", "com.Foo_2.bar"] {
            assert!(is_package_name(good), "{good}");
        }
        for bad in [
            "",
            "foo",
            "Android",
            ".",
            "..",
            "com.",
            ".foo",
            "com..foo",
            "com.1foo",
            "com._foo",
            "com.foo bar",
            "com.foo;reboot",
            "com.foo-b",
            "com.$(id)",
            "com.fóo",
            "com.foo\n",
        ] {
            assert!(!is_package_name(bad), "{bad:?}");
        }
    }

    #[test]
    fn fake_records_commands_pushes_and_pauses_in_order() {
        let mut sh = FakeShell::default();
        sh.reply("a", "1");
        sh.fail("b");
        assert_eq!(sh.shell("a").unwrap(), "1");
        sh.push_file(Path::new("x.apk"), "/data/local/tmp/x.apk")
            .unwrap();
        sh.pause(Duration::from_secs(1));
        assert!(sh.shell("b").is_err());
        assert_eq!(
            sh.log,
            [
                Event::Shell("a".into()),
                Event::Push("x.apk".into(), "/data/local/tmp/x.apk".into()),
                Event::Pause(Duration::from_secs(1)),
                Event::Shell("b".into()),
            ]
        );
    }

    #[test]
    #[should_panic(expected = "unexpected command")]
    fn fake_rejects_an_unexpected_command() {
        let _ = FakeShell::default().shell("reboot");
    }
}
