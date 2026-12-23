#![cfg(all(windows, feature = "test-support"))]

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tempfile::tempdir;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::Threading::{CreateEventW, SetEvent, WaitForSingleObject};

const HELPER: &str = env!("CARGO_BIN_EXE_single_instance_test_helper");
const LINE_TIMEOUT: Duration = Duration::from_secs(10);
const PROCESS_TIMEOUT: Duration = Duration::from_secs(10);
const EVENT_TIMEOUT_MS: u32 = 10_000;

fn unique_name(kind: &str, label: &str) -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);

    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system time is after unix epoch")
        .as_nanos();
    let sequence = COUNTER.fetch_add(1, Ordering::Relaxed);
    format!(
        r"Local\ezgitgui_test_{kind}_{label}_{}_{timestamp}_{sequence}",
        std::process::id()
    )
}

fn helper_command(mode: &str, mutex_name: &str) -> Command {
    let mut command = Command::new(HELPER);
    command
        .env("SI_TEST_MODE", mode)
        .env("SI_TEST_MUTEX", mutex_name)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());
    command
}

struct Helper {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
}

impl Helper {
    fn spawn(mut command: Command) -> Self {
        let mut child = command.spawn().expect("spawn helper process");
        let stdin = child.stdin.take();
        let stdout = child.stdout.take().expect("helper stdout is piped");
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || {
            let reader = BufReader::new(stdout);
            for line in reader.lines() {
                match line {
                    Ok(line) => {
                        if sender.send(line).is_err() {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            child,
            stdin,
            lines: receiver,
        }
    }

    fn read_line(&self, timeout: Duration) -> String {
        match self.lines.recv_timeout(timeout) {
            Ok(line) => line,
            Err(error) => panic!("helper did not produce expected output: {error}"),
        }
    }

    fn send_line(&mut self, line: &str) {
        let stdin = self.stdin.as_mut().expect("helper stdin is available");
        writeln!(stdin, "{line}").expect("write helper stdin");
        stdin.flush().expect("flush helper stdin");
    }

    fn wait_timeout(&mut self, timeout: Duration) -> ExitStatus {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(status) = self.child.try_wait().expect("poll helper process") {
                return status;
            }
            if Instant::now() >= deadline {
                let _ = self.child.kill();
                let _ = self.child.wait();
                panic!("helper process timed out");
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn kill_and_wait(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct TestEvent(HANDLE);

impl TestEvent {
    fn new(name: &str, manual_reset: bool) -> Self {
        let wide_name = to_wide_null(name);
        let handle = unsafe {
            CreateEventW(
                std::ptr::null(),
                if manual_reset { 1 } else { 0 },
                0,
                wide_name.as_ptr(),
            )
        };
        assert!(!handle.is_null(), "CreateEventW failed for {name}");
        Self(handle)
    }

    fn signal(&self) {
        assert_ne!(unsafe { SetEvent(self.0) }, 0, "SetEvent failed");
    }

    fn wait(&self, timeout_ms: u32) -> bool {
        unsafe { WaitForSingleObject(self.0, timeout_ms) == 0 }
    }
}

impl Drop for TestEvent {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

fn to_wide_null(value: &str) -> Vec<u16> {
    value
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect::<Vec<_>>()
}

fn spawn_hold_helper(mutex_name: &str) -> Helper {
    let helper = Helper::spawn(helper_command("hold", mutex_name));
    assert_eq!(helper.read_line(LINE_TIMEOUT), "ACQUIRED");
    helper
}

#[test]
fn test_names_are_isolated_from_production_name() {
    let name = unique_name("name", "isolation");
    assert!(name.starts_with(r"Local\ezgitgui_test_"));
    assert_ne!(name, easygit_lib::test_support::PRODUCTION_MUTEX_NAME);
}

#[test]
fn concurrent_processes_allow_only_one_acquired() {
    const CONTENDERS: usize = 4;

    let mutex_name = unique_name("mutex", "race");
    let start_name = unique_name("event", "race_start");
    let finish_name = unique_name("event", "race_finish");
    let start_event = TestEvent::new(&start_name, true);
    let finish_event = TestEvent::new(&finish_name, true);

    let mut ready_events = Vec::new();
    let mut helpers = Vec::new();

    for index in 0..CONTENDERS {
        let ready_name = unique_name("event", &format!("race_ready_{index}"));
        let ready_event = TestEvent::new(&ready_name, true);
        let mut command = helper_command("contend", &mutex_name);
        command
            .env("SI_TEST_READY_EVENT", &ready_name)
            .env("SI_TEST_START_EVENT", &start_name)
            .env("SI_TEST_FINISH_EVENT", &finish_name);
        helpers.push(Helper::spawn(command));
        ready_events.push(ready_event);
    }

    for event in &ready_events {
        assert!(event.wait(EVENT_TIMEOUT_MS), "helper did not become ready");
    }

    start_event.signal();

    let lines: Vec<String> = helpers
        .iter()
        .map(|helper| helper.read_line(LINE_TIMEOUT))
        .collect();

    finish_event.signal();

    for helper in &mut helpers {
        let status = helper.wait_timeout(PROCESS_TIMEOUT);
        assert_eq!(status.code(), Some(0));
    }

    assert_eq!(
        lines
            .iter()
            .filter(|line| line.as_str() == "ACQUIRED")
            .count(),
        1,
        "unexpected helper results: {lines:?}"
    );
    assert_eq!(
        lines
            .iter()
            .filter(|line| line.as_str() == "ALREADY_RUNNING")
            .count(),
        CONTENDERS - 1,
        "unexpected helper results: {lines:?}"
    );
}

#[test]
fn guard_is_released_after_normal_owner_exit() {
    let mutex_name = unique_name("mutex", "normal_release");

    let mut owner = spawn_hold_helper(&mutex_name);
    owner.send_line("stop");
    assert_eq!(owner.read_line(LINE_TIMEOUT), "CLOSED:0");
    assert_eq!(owner.wait_timeout(PROCESS_TIMEOUT).code(), Some(0));

    let mut second = spawn_hold_helper(&mutex_name);
    second.send_line("stop");
    assert_eq!(second.read_line(LINE_TIMEOUT), "CLOSED:0");
    assert_eq!(second.wait_timeout(PROCESS_TIMEOUT).code(), Some(0));
}

#[test]
fn guard_is_released_by_os_after_forced_owner_termination() {
    let mutex_name = unique_name("mutex", "forced_termination");

    let mut owner = spawn_hold_helper(&mutex_name);
    owner.kill_and_wait();

    let mut second = spawn_hold_helper(&mutex_name);
    second.send_line("stop");
    assert_eq!(second.read_line(LINE_TIMEOUT), "CLOSED:0");
    assert_eq!(second.wait_timeout(PROCESS_TIMEOUT).code(), Some(0));
}

#[test]
fn second_startup_does_not_create_filesystem_entries() {
    let mutex_name = unique_name("mutex", "startup");
    let mut owner = spawn_hold_helper(&mutex_name);

    let temp_root = tempdir().expect("create isolated local app data root");
    let mut command = helper_command("startup", &mutex_name);
    command.env("LOCALAPPDATA", temp_root.path());
    let mut second = Helper::spawn(command);

    let status = second.wait_timeout(PROCESS_TIMEOUT);
    assert_eq!(status.code(), Some(0), "second instance did not exit 0");

    let entries = fs::read_dir(temp_root.path())
        .expect("read isolated local app data root")
        .collect::<Result<Vec<_>, _>>()
        .expect("read isolated local app data entries");
    assert!(
        entries.is_empty(),
        "second instance created filesystem entries: {entries:?}"
    );

    owner.send_line("stop");
    assert_eq!(owner.read_line(LINE_TIMEOUT), "CLOSED:0");
    assert_eq!(owner.wait_timeout(PROCESS_TIMEOUT).code(), Some(0));
}
