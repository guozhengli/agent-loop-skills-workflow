#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::json;
use workbench_api::agent::process::{
    CancelStatus, ProcessSpec, ProcessStream, ProcessSupervisor, ProcessTermination,
};

#[test]
fn timeout_terminates_the_entire_process_group() {
    let fixture = ProcessFixture::new();
    let supervisor = ProcessSupervisor::new();
    let output = supervisor
        .run(
            "run_timeout",
            "execution",
            ProcessSpec::new(&fixture.executable, fixture.root.path())
                .with_timeout(Duration::from_secs(2))
                .with_lease_dir(fixture.root.path().join("leases")),
        )
        .unwrap();

    assert_eq!(output.termination, ProcessTermination::TimedOut);
    let child_pid_file = fixture.root.path().join("child.pid");
    wait_for_file(&child_pid_file);
    let child_pid = read_pid(&child_pid_file);
    wait_until_dead(child_pid);
}

#[test]
fn cancellation_handle_terminates_a_running_process_group() {
    let fixture = ProcessFixture::new();
    let supervisor = ProcessSupervisor::new();
    let runner = supervisor.clone();
    let executable = fixture.executable.clone();
    let cwd = fixture.root.path().to_path_buf();
    let lease_dir = cwd.join("leases");
    let thread = thread::spawn(move || {
        runner
            .run(
                "run_cancel",
                "execution",
                ProcessSpec::new(executable, &cwd)
                    .with_timeout(Duration::from_secs(30))
                    .with_lease_dir(lease_dir),
            )
            .unwrap()
    });
    wait_for_file(&fixture.root.path().join("child.pid"));

    let cancelled = supervisor.cancel("run_cancel").unwrap();
    let output = thread.join().unwrap();

    assert_eq!(cancelled, CancelStatus::CancellationRequested);
    assert_eq!(output.termination, ProcessTermination::Cancelled);
    wait_until_dead(read_pid(&fixture.root.path().join("child.pid")));
}

#[test]
fn cancellation_requested_before_process_registration_prevents_spawn() {
    let root = tempfile::tempdir().unwrap();
    let marker = root.path().join("spawned");
    let supervisor = ProcessSupervisor::new();

    assert_eq!(
        supervisor.cancel("run_before_spawn").unwrap(),
        CancelStatus::CancellationRequested
    );
    let output = supervisor
        .run(
            "run_before_spawn",
            "execution",
            ProcessSpec::new("/usr/bin/touch", root.path())
                .with_args([marker.as_os_str()])
                .with_timeout(Duration::from_secs(1)),
        )
        .unwrap();

    assert_eq!(output.termination, ProcessTermination::Cancelled);
    assert!(!marker.exists());
}

#[test]
fn output_limit_does_not_emit_a_truncated_partial_line_to_the_callback() {
    let root = tempfile::tempdir().unwrap();
    let supervisor = ProcessSupervisor::new();
    let lines = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let captured = lines.clone();

    let output = supervisor
        .run_streaming(
            "run_output_limit",
            "execution",
            ProcessSpec::new("/bin/sh", root.path())
                .with_args(["-c", "printf '{\"type\":\"ok\"}\\n'; printf '%02048d' 0"])
                .with_max_output_bytes(64),
            move |stream, line| {
                if stream == ProcessStream::Stdout {
                    captured.lock().unwrap().push(line.to_vec());
                }
                Ok(())
            },
        )
        .unwrap();

    assert!(output.output_truncated);
    assert_eq!(
        lines.lock().unwrap().as_slice(),
        &[b"{\"type\":\"ok\"}".to_vec()]
    );
}

#[test]
fn orphan_reconciliation_terminates_a_matching_leased_process_group() {
    let root = tempfile::tempdir().unwrap();
    let leases = root.path().join("leases");
    fs::create_dir(&leases).unwrap();
    let mut command = Command::new("/bin/sleep");
    command.arg("30");
    unsafe {
        command.pre_exec(|| {
            if libc::setpgid(0, 0) == -1 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut child = command.spawn().unwrap();
    let pid = child.id() as i32;
    fs::write(
        leases.join("orphan.json"),
        serde_json::to_vec(&json!({
            "run_id": "run_orphan",
            "phase": "execution",
            "pid": pid,
            "process_group_id": pid,
            "program": "/bin/sleep"
        }))
        .unwrap(),
    )
    .unwrap();

    let report = ProcessSupervisor::new().reconcile_orphans(&leases).unwrap();

    assert_eq!(report.terminated, vec!["run_orphan"]);
    let _ = child.wait();
    wait_until_dead(pid);
    assert!(!leases.join("orphan.json").exists());
}

#[test]
fn orphan_reconciliation_handles_an_exited_group_leader() {
    let root = tempfile::tempdir().unwrap();
    let leases = root.path().join("leases");
    fs::create_dir(&leases).unwrap();
    let child_pid_file = root.path().join("child.pid");
    let mut command = Command::new("/bin/sh");
    command.arg("-c").arg(format!(
        "sleep 30 </dev/null >/dev/null 2>&1 & echo $! > {}",
        child_pid_file.display()
    ));
    unsafe {
        command.pre_exec(|| {
            if libc::setpgid(0, 0) == -1 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut leader = command.spawn().unwrap();
    let process_group_id = leader.id() as i32;
    leader.wait().unwrap();
    wait_for_file(&child_pid_file);
    let child_pid = read_pid(&child_pid_file);
    assert!(process_exists(child_pid));
    fs::write(
        leases.join("orphan-without-leader.json"),
        serde_json::to_vec(&json!({
            "run_id": "run_orphan_without_leader",
            "phase": "execution",
            "pid": process_group_id,
            "process_group_id": process_group_id,
            "program": "/bin/sleep"
        }))
        .unwrap(),
    )
    .unwrap();

    let report = ProcessSupervisor::new().reconcile_orphans(&leases).unwrap();

    assert_eq!(report.terminated, vec!["run_orphan_without_leader"]);
    wait_until_dead(child_pid);
}

#[test]
fn setup_failure_after_spawn_terminates_the_process_group() {
    let fixture = tempfile::tempdir().unwrap();
    let pid_file = fixture.path().join("pid");
    let supervisor = ProcessSupervisor::new();

    let error = supervisor
        .run(
            "setup-failure",
            "execution",
            ProcessSpec::new("/bin/sh", fixture.path())
                .with_args([
                    "-c",
                    &format!(
                        "echo $$ > {}; sleep 0.1; exec 0<&-; sleep 30",
                        pid_file.display()
                    ),
                ])
                .with_stdin(vec![b'x'; 1024 * 1024])
                .with_timeout(Duration::from_secs(2))
                .with_lease_dir(fixture.path().join("leases")),
        )
        .unwrap_err();

    assert!(error.to_string().contains("process I/O failed"));
    wait_for_file(&pid_file);
    wait_until_dead(read_pid(&pid_file));
}

#[test]
fn successful_leader_exit_does_not_leave_background_processes() {
    let fixture = tempfile::tempdir().unwrap();
    let child_pid_file = fixture.path().join("child-pid");
    let supervisor = ProcessSupervisor::new();

    let output = supervisor
        .run(
            "background-child",
            "execution",
            ProcessSpec::new("/bin/sh", fixture.path()).with_args([
                "-c",
                &format!(
                    "sleep 30 </dev/null >/dev/null 2>&1 & echo $! > {}",
                    child_pid_file.display()
                ),
            ]),
        )
        .unwrap();

    assert_eq!(output.termination, ProcessTermination::Exited);
    wait_for_file(&child_pid_file);
    wait_until_dead(read_pid(&child_pid_file));
}

#[test]
fn output_callback_receives_stdout_before_the_process_finishes() {
    let fixture = tempfile::tempdir().unwrap();
    let supervisor = ProcessSupervisor::new();
    let started = Instant::now();
    let first_stdout_at = std::sync::Arc::new(std::sync::Mutex::new(None));
    let observed = first_stdout_at.clone();

    let output = supervisor
        .run_streaming(
            "streaming-output",
            "execution",
            ProcessSpec::new("/bin/sh", fixture.path())
                .with_args(["-c", "printf 'first\\n'; sleep 0.4; printf 'second\\n'"]),
            move |stream, chunk| {
                if stream == ProcessStream::Stdout
                    && chunk
                        .windows(b"first".len())
                        .any(|window| window == b"first")
                {
                    let mut first = observed.lock().unwrap();
                    if first.is_none() {
                        *first = Some(started.elapsed());
                    }
                }
                Ok(())
            },
        )
        .unwrap();

    assert_eq!(output.termination, ProcessTermination::Exited);
    assert!(first_stdout_at.lock().unwrap().unwrap() < Duration::from_millis(250));
    assert!(output.duration >= Duration::from_millis(350));
}

#[test]
fn large_stdin_and_early_stdout_do_not_deadlock_the_supervisor() {
    let fixture = tempfile::tempdir().unwrap();
    let supervisor = ProcessSupervisor::new();

    let output = supervisor
        .run(
            "duplex-io",
            "execution",
            ProcessSpec::new("/bin/sh", fixture.path())
                .with_args([
                    "-c",
                    "dd if=/dev/zero bs=1024 count=256 2>/dev/null; cat >/dev/null",
                ])
                .with_stdin(vec![b'x'; 1024 * 1024])
                .with_timeout(Duration::from_secs(2))
                .with_max_output_bytes(512 * 1024),
        )
        .unwrap();

    assert_eq!(output.termination, ProcessTermination::Exited);
    assert_eq!(output.stdout.len(), 256 * 1024);
}

#[test]
fn output_callback_failure_stops_the_process_immediately() {
    let fixture = tempfile::tempdir().unwrap();
    let supervisor = ProcessSupervisor::new();
    let started = Instant::now();

    let error = supervisor
        .run_streaming(
            "callback-failure",
            "execution",
            ProcessSpec::new("/bin/sh", fixture.path())
                .with_args(["-c", "printf 'event\\n'; sleep 30"])
                .with_timeout(Duration::from_secs(2)),
            |_, _| Err("event store unavailable".to_string()),
        )
        .unwrap_err();

    assert!(error.to_string().contains("event store unavailable"));
    assert!(started.elapsed() < Duration::from_secs(1));
}

struct ProcessFixture {
    root: tempfile::TempDir,
    executable: std::path::PathBuf,
}

impl ProcessFixture {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let executable = root.path().join("hang.sh");
        fs::write(
            &executable,
            "#!/bin/sh\nsleep 30 &\necho $! > child.pid\nwait\n",
        )
        .unwrap();
        let mut permissions = fs::metadata(&executable).unwrap().permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&executable, permissions).unwrap();
        Self { root, executable }
    }
}

fn read_pid(path: &Path) -> i32 {
    fs::read_to_string(path).unwrap().trim().parse().unwrap()
}

fn wait_for_file(path: &Path) {
    let deadline = Instant::now() + Duration::from_secs(3);
    while !path.exists() {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {}",
            path.display()
        );
        thread::sleep(Duration::from_millis(20));
    }
}

fn wait_until_dead(pid: i32) {
    let deadline = Instant::now() + Duration::from_secs(3);
    while process_exists(pid) {
        assert!(Instant::now() < deadline, "process {pid} remained alive");
        thread::sleep(Duration::from_millis(20));
    }
}

fn process_exists(pid: i32) -> bool {
    unsafe { libc::kill(pid, 0) == 0 }
}
