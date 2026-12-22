//! The command line.

use std::time::Duration;

use bh_driver::Login;

pub(crate) const USAGE: &str =
    "bh-sim-device --login <user>:<password> [--port <0 to 65535>] [--motion-every <seconds>]";

pub struct Options {
    /// 0: any free one.
    pub port: u16,
    pub login: Login,
    /// The picture stands still for so long, then moves for so long, and so on. `None`: it
    /// always moves.
    pub motion_every: Option<Duration>,
}

impl Options {
    /// The error is a sentence that does not repeat what was given: it may be the password.
    pub fn read(arguments: impl IntoIterator<Item = String>) -> Result<Self, String> {
        let (mut port, mut login, mut motion_every) = (0, None, None);
        let mut arguments = arguments.into_iter();
        while let Some(name) = arguments.next() {
            let value = arguments.next().unwrap_or_default();
            match name.as_str() {
                "--port" => {
                    let given = value.parse::<u16>();
                    port = given.map_err(|_| "--port needs a number from 0 to 65535.")?;
                }
                "--login" => {
                    let parts = value.split_once(':').filter(|(user, _)| !user.is_empty());
                    let (user, password) = parts.ok_or("--login needs <user>:<password>.")?;
                    login = Some(Login {
                        user: user.to_owned(),
                        password: password.to_owned(),
                    });
                }
                "--motion-every" => {
                    let seconds = value.parse::<u32>().ok().filter(|seconds| *seconds > 0);
                    let seconds = seconds.ok_or("--motion-every needs whole seconds from 1 on.")?;
                    motion_every = Some(Duration::from_secs(seconds.into()));
                }
                _ => return Err("There is an argument this program does not know.".to_owned()),
            }
        }
        Ok(Self {
            port,
            login: login.ok_or("--login is missing.")?,
            motion_every,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(line: &str) -> Result<Options, String> {
        Options::read(line.split(' ').map(str::to_owned))
    }

    #[test]
    fn a_whole_command_line() {
        let options = read("--port 5540 --motion-every 3 --login vms:a:b").unwrap();
        assert_eq!(options.port, 5_540);
        assert_eq!(options.motion_every, Some(Duration::from_secs(3)));
        assert_eq!(options.login.user, "vms");
        assert_eq!(options.login.password, "a:b");
        let least = read("--login vms:").unwrap();
        assert_eq!((least.port, least.motion_every), (0, None));
    }

    #[test]
    fn a_wrong_one_is_refused_without_repeating_it() {
        for line in [
            "--port 1",
            "--login",
            "--login hunter2",
            "--login :hunter2",
            "--login a:b --port 70000",
            "--login a:b --motion-every 0",
            "--login a:b hunter2",
        ] {
            let why = read(line).err().unwrap();
            assert!(!why.contains("hunter2"), "{line}: {why}");
        }
    }
}
