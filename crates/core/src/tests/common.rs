use super::*;

/// Test double that returns canned stdout per command.
#[derive(Default)]
pub(crate) struct Stub {
    pub(crate) systemctl: Option<&'static str>,
    pub(crate) pgrep: Option<&'static str>,
    pub(crate) version: Option<&'static str>,
    pub(crate) date: Option<&'static str>,
}

impl CommandRunner for Stub {
    fn stdout(&self, program: &str, args: &[&str]) -> Option<String> {
        let value = match (program, args) {
            ("systemctl", ["is-active", "zapret2"]) => self.systemctl,
            ("pgrep", ["-x", "nfqws2"]) => self.pgrep,
            ("/opt/zapret2/nfq2/nfqws2", ["--version"]) => self.version,
            ("date", ["+%H:%M:%S"]) => self.date,
            _ => None,
        };
        value.map(str::to_string)
    }
}

/// Test double that records commands and returns a fixed outcome.
#[derive(Default)]
pub(crate) struct RecordingRunner {
    pub(crate) calls: RefCell<Vec<(String, Vec<String>)>>,
    pub(crate) outcome: CommandOutcome,
}

impl CommandRunner for RecordingRunner {
    fn stdout(&self, _: &str, _: &[&str]) -> Option<String> {
        Some(String::new())
    }

    fn run(&self, program: &str, args: &[&str]) -> CommandOutcome {
        self.calls.borrow_mut().push((
            program.to_string(),
            args.iter().map(|arg| arg.to_string()).collect(),
        ));
        self.outcome.clone()
    }
}

pub(crate) fn successful_runner() -> RecordingRunner {
    RecordingRunner {
        outcome: CommandOutcome {
            success: true,
            ..Default::default()
        },
        ..Default::default()
    }
}

pub(crate) fn failing_runner(stderr: &str) -> RecordingRunner {
    RecordingRunner {
        outcome: CommandOutcome {
            success: false,
            stderr: stderr.to_string(),
            ..Default::default()
        },
        ..Default::default()
    }
}

pub(crate) fn custom_engine() -> Engine {
    Engine::from_manifest(
        "id = custom\nservice = custom-service\nprocess = customd\nbinary = bin/customd\n",
        Path::new("/bundle/engines/custom"),
    )
    .unwrap()
}

pub(crate) fn strategy(id: &str) -> Strategy {
    Strategy {
        id: id.to_string(),
        name: id.to_string(),
        description: String::new(),
        args: format!("--filter-tcp=443 --lua-desync=fake --new --id={id}"),
    }
}
