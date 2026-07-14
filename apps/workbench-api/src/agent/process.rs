use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::OsString;
use std::fs;
use std::io::Read;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessUsage {
    pub exit_code: Option<i32>,
    pub output_bytes: i64,
    pub agent_turns: i64,
}

#[derive(Debug, Clone)]
pub struct ProcessSpec {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    pub cwd: PathBuf,
    pub stdin: Vec<u8>,
    pub environment: BTreeMap<String, String>,
    pub timeout: Duration,
    pub max_output_bytes: usize,
    pub lease_dir: Option<PathBuf>,
}

impl ProcessSpec {
    pub fn new(program: impl Into<PathBuf>, cwd: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            args: Vec::new(),
            cwd: cwd.into(),
            stdin: Vec::new(),
            environment: BTreeMap::new(),
            timeout: Duration::from_secs(300),
            max_output_bytes: 1024 * 1024,
            lease_dir: None,
        }
    }

    pub fn with_args(mut self, args: impl IntoIterator<Item = impl Into<OsString>>) -> Self {
        self.args = args.into_iter().map(Into::into).collect();
        self
    }

    pub fn with_stdin(mut self, stdin: impl Into<Vec<u8>>) -> Self {
        self.stdin = stdin.into();
        self
    }

    pub fn with_environment(mut self, environment: BTreeMap<String, String>) -> Self {
        self.environment = environment;
        self
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    pub fn with_max_output_bytes(mut self, max_output_bytes: usize) -> Self {
        self.max_output_bytes = max_output_bytes;
        self
    }

    pub fn with_lease_dir(mut self, lease_dir: impl Into<PathBuf>) -> Self {
        self.lease_dir = Some(lease_dir.into());
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProcessTermination {
    Exited,
    TimedOut,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessStream {
    Stdout,
    Stderr,
}

type ProcessOutputCallback =
    dyn Fn(ProcessStream, &[u8]) -> Result<(), String> + Send + Sync + 'static;
type ProcessReaderOutput = (Vec<u8>, bool);
type ProcessReaderHandle = thread::JoinHandle<Result<ProcessReaderOutput, ProcessError>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessOutput {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub output_truncated: bool,
    pub exit_code: Option<i32>,
    pub termination: ProcessTermination,
    pub duration: Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CancelStatus {
    CancellationRequested,
    NotRunning,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OrphanReconciliationReport {
    pub terminated: Vec<String>,
    pub already_exited: Vec<String>,
    pub skipped: Vec<String>,
}

#[derive(Clone, Default)]
pub struct ProcessSupervisor {
    active: Arc<Mutex<HashMap<String, ActiveProcess>>>,
    cancellation_requests: Arc<Mutex<HashSet<String>>>,
}

impl ProcessSupervisor {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn run(
        &self,
        run_id: &str,
        phase: &str,
        spec: ProcessSpec,
    ) -> Result<ProcessOutput, ProcessError> {
        self.run_streaming(run_id, phase, spec, |_, _| Ok(()))
    }

    pub fn run_streaming(
        &self,
        run_id: &str,
        phase: &str,
        spec: ProcessSpec,
        on_output: impl Fn(ProcessStream, &[u8]) -> Result<(), String> + Send + Sync + 'static,
    ) -> Result<ProcessOutput, ProcessError> {
        let started = Instant::now();
        if self
            .cancellation_requests
            .lock()
            .map_err(|_| ProcessError::LockPoisoned)?
            .contains(run_id)
        {
            return Ok(ProcessOutput {
                stdout: Vec::new(),
                stderr: Vec::new(),
                output_truncated: false,
                exit_code: None,
                termination: ProcessTermination::Cancelled,
                duration: started.elapsed(),
            });
        }
        let mut command = Command::new(&spec.program);
        command
            .args(&spec.args)
            .current_dir(&spec.cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .env_clear()
            .envs(&spec.environment);
        unsafe {
            command.pre_exec(|| {
                if libc::setpgid(0, 0) == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let child = command.spawn()?;
        let process_group_id = child.id() as i32;
        let mut child = ChildProcessGuard::new(child, process_group_id);
        let cancelled = Arc::new(AtomicBool::new(false));
        {
            let mut active = self.active.lock().map_err(|_| ProcessError::LockPoisoned)?;
            if active.contains_key(run_id) {
                return Err(ProcessError::AlreadyRunning(run_id.to_string()));
            }
            active.insert(
                run_id.to_string(),
                ActiveProcess {
                    process_group_id,
                    cancelled: cancelled.clone(),
                },
            );
        }
        if self
            .cancellation_requests
            .lock()
            .map_err(|_| ProcessError::LockPoisoned)?
            .contains(run_id)
        {
            cancelled.store(true, Ordering::SeqCst);
            send_signal_to_group(process_group_id, libc::SIGTERM);
        }

        let mut lease_path = None;
        let outcome = (|| {
            if let Some(directory) = &spec.lease_dir {
                fs::create_dir_all(directory)?;
                let path = directory.join(format!(
                    "{}-{}-{}.json",
                    safe_name(run_id),
                    safe_name(phase),
                    process_group_id
                ));
                lease_path = Some(path.clone());
                fs::write(
                    &path,
                    serde_json::to_vec(&ProcessLease {
                        run_id: run_id.to_string(),
                        phase: phase.to_string(),
                        pid: process_group_id,
                        process_group_id,
                        program: spec.program.clone(),
                    })?,
                )?;
            }

            let stdin = child.stdin.take().ok_or(ProcessError::MissingPipe)?;
            let stdout = child.stdout.take().ok_or(ProcessError::MissingPipe)?;
            let stderr = child.stderr.take().ok_or(ProcessError::MissingPipe)?;
            let output_count = Arc::new(AtomicUsize::new(0));
            let on_output = Arc::new(on_output);
            let mut stdin_writer = Some(write_stdin(stdin, spec.stdin));
            let mut stdout_reader = Some(read_bounded(
                stdout,
                ProcessStream::Stdout,
                spec.max_output_bytes,
                output_count.clone(),
                on_output.clone(),
            ));
            let mut stderr_reader = Some(read_bounded(
                stderr,
                ProcessStream::Stderr,
                spec.max_output_bytes,
                output_count,
                on_output,
            ));
            let mut stdout_completed = None;
            let mut stderr_completed = None;

            let (termination, exit_code) = loop {
                if stdin_writer
                    .as_ref()
                    .is_some_and(thread::JoinHandle::is_finished)
                {
                    let result = stdin_writer
                        .take()
                        .expect("finished stdin writer exists")
                        .join()
                        .map_err(|_| ProcessError::WriterPanicked)?;
                    if let Err(error) = result {
                        child.terminate();
                        let _ = child.wait();
                        return Err(ProcessError::Io(error));
                    }
                }
                if cancelled.load(Ordering::SeqCst) {
                    child.terminate();
                    let status = child.wait()?;
                    break (ProcessTermination::Cancelled, status.code());
                }
                if started.elapsed() >= spec.timeout {
                    child.terminate();
                    let status = child.wait()?;
                    break (ProcessTermination::TimedOut, status.code());
                }
                if let Some(status) = child.try_wait()? {
                    // A CLI leader may exit after detaching helpers. The adapter owns the
                    // whole process group, so those helpers must not outlive the invocation.
                    child.terminate();
                    break (ProcessTermination::Exited, status.code());
                }
                poll_reader(&mut stdout_reader, &mut stdout_completed)?;
                poll_reader(&mut stderr_reader, &mut stderr_completed)?;
                thread::sleep(Duration::from_millis(20));
            };

            let stdout = finish_reader(stdout_reader, stdout_completed)?;
            let stderr = finish_reader(stderr_reader, stderr_completed)?;
            if let Some(stdin_writer) = stdin_writer {
                stdin_writer
                    .join()
                    .map_err(|_| ProcessError::WriterPanicked)??;
            }

            Ok(ProcessOutput {
                output_truncated: stdout.1 || stderr.1,
                stdout: stdout.0,
                stderr: stderr.0,
                exit_code,
                termination,
                duration: started.elapsed(),
            })
        })();

        child.terminate();
        let _ = child.wait();
        let cleanup = self
            .active
            .lock()
            .map_err(|_| ProcessError::LockPoisoned)
            .map(|mut active| {
                active.remove(run_id);
            });
        if let Some(path) = lease_path {
            let _ = fs::remove_file(path);
        }
        cleanup?;
        outcome
    }

    pub fn cancel(&self, run_id: &str) -> Result<CancelStatus, ProcessError> {
        self.cancellation_requests
            .lock()
            .map_err(|_| ProcessError::LockPoisoned)?
            .insert(run_id.to_string());
        let active = self.active.lock().map_err(|_| ProcessError::LockPoisoned)?;
        let Some(process) = active.get(run_id) else {
            return Ok(CancelStatus::CancellationRequested);
        };
        process.cancelled.store(true, Ordering::SeqCst);
        send_signal_to_group(process.process_group_id, libc::SIGTERM);
        Ok(CancelStatus::CancellationRequested)
    }

    pub fn clear_cancellation(&self, run_id: &str) -> Result<(), ProcessError> {
        self.cancellation_requests
            .lock()
            .map_err(|_| ProcessError::LockPoisoned)?
            .remove(run_id);
        Ok(())
    }

    pub fn reconcile_orphans(
        &self,
        lease_dir: &Path,
    ) -> Result<OrphanReconciliationReport, ProcessError> {
        let mut report = OrphanReconciliationReport::default();
        if !lease_dir.exists() {
            return Ok(report);
        }
        for entry in fs::read_dir(lease_dir)? {
            let path = entry?.path();
            if path.extension().and_then(|value| value.to_str()) != Some("json") {
                continue;
            }
            let lease: ProcessLease = match serde_json::from_slice(&fs::read(&path)?) {
                Ok(lease) => lease,
                Err(_) => {
                    report.skipped.push(path.display().to_string());
                    continue;
                }
            };
            let members = process_group_members(lease.process_group_id);
            if members.is_empty() {
                report.already_exited.push(lease.run_id);
                let _ = fs::remove_file(path);
                continue;
            }
            if !members
                .iter()
                .any(|member| process_command_matches(*member, &lease.program))
            {
                report.skipped.push(lease.run_id);
                continue;
            }
            terminate_process_group(lease.process_group_id);
            report.terminated.push(lease.run_id);
            let _ = fs::remove_file(path);
        }
        Ok(report)
    }
}

#[derive(Clone)]
struct ActiveProcess {
    process_group_id: i32,
    cancelled: Arc<AtomicBool>,
}

struct ChildProcessGuard {
    child: Child,
    process_group_id: i32,
}

impl ChildProcessGuard {
    fn new(child: Child, process_group_id: i32) -> Self {
        Self {
            child,
            process_group_id,
        }
    }

    fn terminate(&mut self) {
        terminate_process_group(self.process_group_id);
    }
}

impl std::ops::Deref for ChildProcessGuard {
    type Target = Child;

    fn deref(&self) -> &Self::Target {
        &self.child
    }
}

impl std::ops::DerefMut for ChildProcessGuard {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.child
    }
}

impl Drop for ChildProcessGuard {
    fn drop(&mut self) {
        self.terminate();
        let _ = self.child.wait();
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct ProcessLease {
    run_id: String,
    phase: String,
    pid: i32,
    process_group_id: i32,
    program: PathBuf,
}

fn read_bounded(
    mut reader: impl Read + Send + 'static,
    stream: ProcessStream,
    max_output_bytes: usize,
    output_count: Arc<AtomicUsize>,
    on_output: Arc<ProcessOutputCallback>,
) -> ProcessReaderHandle {
    thread::spawn(move || {
        let mut output = Vec::new();
        let mut pending_line = Vec::new();
        let mut buffer = [0_u8; 8192];
        let mut truncated = false;
        loop {
            let read = reader.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            let prior = output_count.fetch_add(read, Ordering::SeqCst);
            let remaining = max_output_bytes.saturating_sub(prior);
            let keep = remaining.min(read);
            output.extend_from_slice(&buffer[..keep]);
            pending_line.extend_from_slice(&buffer[..keep]);
            while let Some(newline) = pending_line.iter().position(|byte| *byte == b'\n') {
                let mut line = pending_line.drain(..=newline).collect::<Vec<_>>();
                line.pop();
                if line.last() == Some(&b'\r') {
                    line.pop();
                }
                on_output(stream, &line).map_err(ProcessError::OutputCallback)?;
            }
            truncated |= keep < read;
        }
        if !pending_line.is_empty() && !truncated {
            on_output(stream, &pending_line).map_err(ProcessError::OutputCallback)?;
        }
        Ok((output, truncated))
    })
}

fn write_stdin(
    mut stdin: impl std::io::Write + Send + 'static,
    input: Vec<u8>,
) -> thread::JoinHandle<Result<(), std::io::Error>> {
    thread::spawn(move || {
        stdin.write_all(&input)?;
        Ok(())
    })
}

fn poll_reader(
    reader: &mut Option<ProcessReaderHandle>,
    completed: &mut Option<ProcessReaderOutput>,
) -> Result<(), ProcessError> {
    if !reader.as_ref().is_some_and(thread::JoinHandle::is_finished) {
        return Ok(());
    }
    *completed = Some(
        reader
            .take()
            .ok_or(ProcessError::MissingPipe)?
            .join()
            .map_err(|_| ProcessError::ReaderPanicked)??,
    );
    Ok(())
}

fn finish_reader(
    reader: Option<ProcessReaderHandle>,
    completed: Option<ProcessReaderOutput>,
) -> Result<ProcessReaderOutput, ProcessError> {
    if let Some(completed) = completed {
        return Ok(completed);
    }
    reader
        .ok_or(ProcessError::MissingPipe)?
        .join()
        .map_err(|_| ProcessError::ReaderPanicked)?
}

fn terminate_process_group(process_group_id: i32) {
    if !process_group_exists(process_group_id) {
        return;
    }
    send_signal_to_group(process_group_id, libc::SIGTERM);
    let deadline = Instant::now() + Duration::from_millis(100);
    while process_group_exists(process_group_id) && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(10));
    }
    if process_group_exists(process_group_id) {
        send_signal_to_group(process_group_id, libc::SIGKILL);
    }
}

fn send_signal_to_group(process_group_id: i32, signal: i32) {
    unsafe {
        libc::kill(-process_group_id, signal);
    }
}

fn process_group_exists(process_group_id: i32) -> bool {
    unsafe { libc::kill(-process_group_id, 0) == 0 }
}

fn process_group_members(process_group_id: i32) -> Vec<i32> {
    let output = Command::new("/bin/ps")
        .args(["-axo", "pid=,pgid="])
        .output();
    let Ok(output) = output else {
        return Vec::new();
    };
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let pid = fields.next()?.parse::<i32>().ok()?;
            let pgid = fields.next()?.parse::<i32>().ok()?;
            (pgid == process_group_id).then_some(pid)
        })
        .collect()
}

fn process_command_matches(pid: i32, program: &Path) -> bool {
    let output = Command::new("/bin/ps")
        .args(["-p", &pid.to_string(), "-o", "command="])
        .output();
    let Ok(output) = output else {
        return false;
    };
    let command = String::from_utf8_lossy(&output.stdout);
    let expected = program
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or_default();
    !expected.is_empty() && command.contains(expected)
}

fn safe_name(value: &str) -> String {
    value
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '-' | '_') {
                character
            } else {
                '_'
            }
        })
        .collect()
}

#[derive(Debug, thiserror::Error)]
pub enum ProcessError {
    #[error("process I/O failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("process lease JSON failed: {0}")]
    Json(#[from] serde_json::Error),
    #[error("process supervisor lock poisoned")]
    LockPoisoned,
    #[error("process run '{0}' is already active")]
    AlreadyRunning(String),
    #[error("process output pipe was not available")]
    MissingPipe,
    #[error("process output reader panicked")]
    ReaderPanicked,
    #[error("process input writer panicked")]
    WriterPanicked,
    #[error("process output callback failed: {0}")]
    OutputCallback(String),
}
