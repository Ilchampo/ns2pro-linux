//! Diagnostics runs once. Only a serving mode can start the daemon.

use std::ffi::OsString;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Live,
    ReplayOnly,
    ReplayUinput,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Command {
    Run(Mode),
    Diagnostics,
}

impl Command {
    pub fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Self, &'static str> {
        match (args.next(), args.next()) {
            (None, None) => Ok(Self::Run(Mode::Live)),
            (Some(arg), None) if arg == "--replay-only" => Ok(Self::Run(Mode::ReplayOnly)),
            (Some(arg), None) if arg == "--replay-uinput" => Ok(Self::Run(Mode::ReplayUinput)),
            (Some(arg), None) if arg == "--diagnostics" => Ok(Self::Diagnostics),
            _ => Err("Usage: ns2pro-daemon [--replay-only | --replay-uinput | --diagnostics]"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::ffi::OsStringExt;

    #[test]
    fn only_one_recognized_flag_is_allowed() {
        assert_eq!(
            Command::parse(std::iter::empty()),
            Ok(Command::Run(Mode::Live))
        );

        let flags = [
            ("--replay-only", Command::Run(Mode::ReplayOnly)),
            ("--replay-uinput", Command::Run(Mode::ReplayUinput)),
            ("--diagnostics", Command::Diagnostics),
        ];
        for (flag, command) in &flags {
            assert_eq!(
                &Command::parse([OsString::from(flag)].into_iter()).unwrap(),
                command
            );

            for (other, _) in &flags {
                assert!(Command::parse([flag, other].into_iter().map(OsString::from)).is_err());
            }
        }

        assert!(Command::parse(std::iter::once(OsString::from_vec(vec![0xff]))).is_err());
    }
}
