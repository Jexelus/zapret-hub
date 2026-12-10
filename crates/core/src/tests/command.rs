use super::common::*;
use super::*;

#[test]
fn service_actions_have_stable_verbs_and_labels() {
    assert_eq!(
        ServiceAction::ALL.map(ServiceAction::verb),
        ["start", "stop", "restart"]
    );
    assert_eq!(
        ServiceAction::ALL.map(ServiceAction::past_tense),
        ["Started", "Stopped", "Restarted"]
    );
    assert_eq!(ServiceAction::Start.label(), "Start");
    assert_eq!(ServiceAction::Stop.id(), "service-stop");
    assert_eq!(ServiceAction::Restart.id(), "service-restart");
}

#[test]
fn control_service_runs_systemctl_on_the_engine_unit() {
    let runner = successful_runner();
    let outcome = control_service(&runner, &Engine::default(), ServiceAction::Restart);

    assert!(outcome.success);
    assert_eq!(outcome.service, "zapret2");
    assert_eq!(outcome.summary(), "Restarted zapret2");
    assert_eq!(
        runner.calls.borrow().as_slice(),
        &[(
            "systemctl".to_string(),
            vec!["restart".to_string(), "zapret2".to_string()],
        )]
    );
}

#[test]
fn control_service_uses_the_selected_engine_unit() {
    let runner = successful_runner();
    let outcome = control_service(&runner, &custom_engine(), ServiceAction::Start);

    assert_eq!(outcome.service, "custom-service");
    assert_eq!(outcome.summary(), "Started custom-service");
    assert_eq!(
        runner.calls.borrow().as_slice(),
        &[(
            "systemctl".to_string(),
            vec!["start".to_string(), "custom-service".to_string()],
        )]
    );
}

#[test]
fn control_service_reports_failures_with_a_hint() {
    let runner = failing_runner("Failed to stop zapret2: Access denied\n");
    let outcome = control_service(&runner, &Engine::default(), ServiceAction::Stop);

    assert!(!outcome.success);
    assert_eq!(
        outcome.summary(),
        "Cannot stop zapret2: permission denied — authenticate with polkit"
    );
}

#[test]
fn privileged_control_uses_sudo_then_pkexec() {
    let runner = successful_runner();
    let outcome = control_service_privileged(&runner, &Engine::default(), ServiceAction::Stop);
    assert!(outcome.success);
    assert_eq!(
        runner.calls.borrow().as_slice(),
        &[(
            "sudo".to_string(),
            vec![
                "-n".to_string(),
                "systemctl".to_string(),
                "stop".to_string(),
                "zapret2".to_string(),
            ],
        )]
    );

    struct SudoFallbackRunner {
        calls: RefCell<Vec<(String, Vec<String>)>>,
    }
    impl CommandRunner for SudoFallbackRunner {
        fn stdout(&self, _: &str, _: &[&str]) -> Option<String> {
            Some(String::new())
        }

        fn run(&self, program: &str, args: &[&str]) -> CommandOutcome {
            self.calls.borrow_mut().push((
                program.to_string(),
                args.iter().map(|arg| arg.to_string()).collect(),
            ));
            if program == "sudo" {
                CommandOutcome {
                    success: false,
                    stderr: "a password is required".to_string(),
                    ..Default::default()
                }
            } else {
                CommandOutcome {
                    success: true,
                    ..Default::default()
                }
            }
        }
    }

    let fallback = SudoFallbackRunner {
        calls: RefCell::new(Vec::new()),
    };
    let outcome = control_service_privileged(&fallback, &Engine::default(), ServiceAction::Restart);
    assert!(outcome.success);
    let calls = fallback.calls.borrow();
    assert_eq!(calls[0].0, "sudo");
    assert_eq!(
        calls[1],
        (
            "pkexec".to_string(),
            vec![
                "systemctl".to_string(),
                "restart".to_string(),
                "zapret2".to_string(),
            ],
        )
    );
}

#[test]
fn explain_failure_maps_permission_and_empty_errors() {
    assert_eq!(
        explain_failure("Interactive authentication required"),
        "permission denied — authenticate with polkit"
    );
    assert_eq!(
        explain_failure(""),
        "the command failed without an error message"
    );
    assert_eq!(explain_failure("Unit not found"), "Unit not found");
}

#[test]
fn default_run_reports_success_from_stdout() {
    let present = |_: &str, _: &[&str]| Some("ok".to_string());
    let absent = |_: &str, _: &[&str]| None;

    assert!(present.run("tool", &[]).success);
    assert!(!absent.run("tool", &[]).success);
}
