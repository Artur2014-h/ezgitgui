use std::env;
use std::io::{self, Write};
use std::process::ExitCode;

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::Threading::{CreateEventW, SetEvent, WaitForSingleObject};

const WAIT_TIMEOUT_MS: u32 = 30_000;
const CONFIG_ERROR: u8 = 125;

fn main() -> ExitCode {
    let mode = match env::var("SI_TEST_MODE") {
        Ok(value) => value,
        Err(_) => return config_error("SI_TEST_MODE is not set"),
    };
    let mutex_name = match env::var("SI_TEST_MUTEX") {
        Ok(value) => value,
        Err(_) => return config_error("SI_TEST_MUTEX is not set"),
    };

    match mode.as_str() {
        "hold" => run_hold(&mutex_name),
        "contend" => run_contend(&mutex_name),
        "startup" => easygit_lib::test_support::run_with_mutex_name(&mutex_name),
        _ => config_error("unsupported SI_TEST_MODE"),
    }
}

fn run_hold(mutex_name: &str) -> ExitCode {
    match easygit_lib::test_support::acquire(mutex_name) {
        easygit_lib::test_support::TestAcquireResult::Acquired(guard) => {
            emit("ACQUIRED");
            let mut line = String::new();
            let _ = io::stdin().read_line(&mut line);
            let code = guard.close();
            emit(&format!("CLOSED:{code}"));
            ExitCode::from(code)
        }
        easygit_lib::test_support::TestAcquireResult::AlreadyRunning => {
            emit("ALREADY_RUNNING");
            ExitCode::from(0)
        }
        easygit_lib::test_support::TestAcquireResult::Failed { exit_code } => {
            emit(&format!("FAILED:{exit_code}"));
            ExitCode::from(exit_code)
        }
    }
}

fn run_contend(mutex_name: &str) -> ExitCode {
    let ready_name = match env::var("SI_TEST_READY_EVENT") {
        Ok(value) => value,
        Err(_) => return config_error("SI_TEST_READY_EVENT is not set"),
    };
    let start_name = match env::var("SI_TEST_START_EVENT") {
        Ok(value) => value,
        Err(_) => return config_error("SI_TEST_START_EVENT is not set"),
    };
    let finish_name = match env::var("SI_TEST_FINISH_EVENT") {
        Ok(value) => value,
        Err(_) => return config_error("SI_TEST_FINISH_EVENT is not set"),
    };

    let Some(ready_event) = create_event(&ready_name, true, false) else {
        return config_error("cannot create ready event");
    };
    if unsafe { SetEvent(ready_event) } == 0 {
        unsafe { CloseHandle(ready_event) };
        return config_error("cannot signal ready event");
    }
    unsafe { CloseHandle(ready_event) };

    let Some(start_event) = create_event(&start_name, true, false) else {
        return config_error("cannot create start event");
    };
    let wait_result = unsafe { WaitForSingleObject(start_event, WAIT_TIMEOUT_MS) };
    unsafe { CloseHandle(start_event) };
    if wait_result != 0 {
        emit("EVENT_TIMEOUT");
        return ExitCode::from(CONFIG_ERROR);
    }

    match easygit_lib::test_support::acquire(mutex_name) {
        easygit_lib::test_support::TestAcquireResult::Acquired(guard) => {
            emit("ACQUIRED");
            let Some(finish_event) = create_event(&finish_name, true, false) else {
                return config_error("cannot create finish event");
            };
            let wait_result = unsafe { WaitForSingleObject(finish_event, WAIT_TIMEOUT_MS) };
            unsafe { CloseHandle(finish_event) };
            if wait_result != 0 {
                emit("EVENT_TIMEOUT");
                return ExitCode::from(CONFIG_ERROR);
            }
            let code = guard.close();
            emit(&format!("CLOSED:{code}"));
            ExitCode::from(code)
        }
        easygit_lib::test_support::TestAcquireResult::AlreadyRunning => {
            emit("ALREADY_RUNNING");
            ExitCode::from(0)
        }
        easygit_lib::test_support::TestAcquireResult::Failed { exit_code } => {
            emit(&format!("FAILED:{exit_code}"));
            ExitCode::from(exit_code)
        }
    }
}

fn emit(message: &str) {
    let mut stdout = io::stdout().lock();
    let _ = writeln!(stdout, "{message}");
    let _ = stdout.flush();
}

fn config_error(message: &str) -> ExitCode {
    eprintln!("single_instance_test_helper: {message}");
    ExitCode::from(CONFIG_ERROR)
}

fn to_wide_null(value: &str) -> Vec<u16> {
    value
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect::<Vec<_>>()
}

fn create_event(name: &str, manual_reset: bool, initial_state: bool) -> Option<HANDLE> {
    let wide_name = to_wide_null(name);
    let handle = unsafe {
        CreateEventW(
            std::ptr::null(),
            if manual_reset { 1 } else { 0 },
            if initial_state { 1 } else { 0 },
            wide_name.as_ptr(),
        )
    };
    if handle.is_null() {
        None
    } else {
        Some(handle)
    }
}
