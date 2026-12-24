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
    /// The serial held for the current connection; `None` when there is none.
    fn connection_serial(&self) -> Option<String>;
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

    fn connection_serial(&self) -> Option<String> {
        AdbManager::connection_serial(self).map(str::to_string)
    }
}

/// Keeps a run on the tablet it started with. After an error the connection
/// is reopened to whatever is attached, so nothing more is sent until that
/// tablet has answered with its serial.
pub(crate) struct SameTablet<'a> {
    sh: &'a mut dyn DeviceShell,
    serial: &'a str,
    doubt: bool,
    lost: bool,
}

impl<'a> SameTablet<'a> {
    pub(crate) fn new(sh: &'a mut dyn DeviceShell, serial: &'a str) -> Self {
        Self {
            sh,
            serial,
            doubt: false,
            lost: false,
        }
    }

    /// Ask the tablet. A "no" is final.
    pub(crate) fn answers(&mut self) -> bool {
        if !self.lost {
            let same = match self.sh.shell("getprop ro.serialno") {
                // A tablet may not know its own serial; then it is the one the
                // connection was opened as.
                Ok(reply) if reply.trim().is_empty() => {
                    self.sh.connection_serial().as_deref() == Some(self.serial)
                }
                Ok(reply) => reply.trim() == self.serial,
                Err(_) => false,
            };
            self.lost = !same;
            self.doubt = false;
        }
        !self.lost
    }

    pub(crate) fn lost(&self) -> bool {
        self.lost
    }

    fn check_before_sending(&mut self) -> Result<(), AdbError> {
        if self.lost || (self.doubt && !self.answers()) {
            return Err(AdbError::Gone(ltbox_core::i18n::tr(
                "err_tools_tablet_gone",
            )));
        }
        Ok(())
    }

    fn note<T>(&mut self, result: Result<T, AdbError>) -> Result<T, AdbError> {
        self.doubt |= result.is_err();
        result
    }
}

impl DeviceShell for SameTablet<'_> {
    fn shell(&mut self, cmd: &str) -> Result<String, AdbError> {
        self.check_before_sending()?;
        let result = self.sh.shell(cmd);
        self.note(result)
    }

    fn push_file(&mut self, local: &Path, remote: &str) -> Result<(), AdbError> {
        self.check_before_sending()?;
        let result = self.sh.push_file(local, remote);
        self.note(result)
    }

    fn pause(&mut self, d: Duration) {
        self.sh.pause(d);
    }

    fn connection_serial(&self) -> Option<String> {
        self.sh.connection_serial()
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
    pub(crate) serial: Option<String>,
    pub(crate) zui: Option<ZuiRates>,
    pub(crate) log: Vec<Event>,
}

/// ZUI's own reaction to `key_all_rates`: some time after that write, its
/// system app puts `peak_refresh_rate` back to the panel's highest.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct ZuiRates {
    pub(crate) peak: String,
    /// The reset lands during this many pauses after the write, and again
    /// after that many more when `again` is set.
    delay: u32,
    again: bool,
    pending: Option<u32>,
}

#[cfg(test)]
impl ZuiRates {
    pub(crate) fn new(delay: u32, again: bool) -> Self {
        Self {
            delay,
            again,
            ..Self::default()
        }
    }

    /// The reply, for the commands on the two settings this models.
    fn shell(&mut self, cmd: &str) -> Option<String> {
        if cmd == "settings get system peak_refresh_rate" {
            return Some(self.peak.clone());
        }
        if let Some(value) = cmd.strip_prefix("settings put system peak_refresh_rate ") {
            self.peak = value.into();
        } else if cmd.starts_with("settings put system key_all_rates ") {
            self.pending = Some(self.delay);
        } else {
            return None;
        }
        Some(String::new())
    }

    fn pause(&mut self) {
        match self.pending {
            Some(1) => {
                self.peak = "165.0".into();
                self.pending = self.again.then_some(1);
            }
            Some(n) => self.pending = Some(n - 1),
            None => {}
        }
    }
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
        if let Some(reply) = self.zui.as_mut().and_then(|zui| zui.shell(cmd)) {
            return Ok(reply);
        }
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
        if let Some(zui) = &mut self.zui {
            zui.pause();
        }
    }

    fn connection_serial(&self) -> Option<String> {
        self.serial.clone()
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
