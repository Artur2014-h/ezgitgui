use std::fmt;

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, SetLastError, ERROR_ALREADY_EXISTS, ERROR_SUCCESS, HANDLE,
};
use windows_sys::Win32::System::Diagnostics::Debug::OutputDebugStringW;
use windows_sys::Win32::System::Threading::CreateMutexW;

pub(crate) const PRODUCTION_MUTEX_NAME: &str = r"Local\ezgitgui_single_instance";
pub(crate) const EXIT_ACQUIRE_ERROR: u8 = 1;
pub(crate) const EXIT_CLOSE_ERROR: u8 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Win32Error(pub u32);

impl Win32Error {
    pub(crate) fn code(self) -> u32 {
        self.0
    }
}

impl fmt::Display for Win32Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Win32 error {}", self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AcquireError {
    CreateFailed(Win32Error),
    UnexpectedLastError(Win32Error),
    TemporaryHandleCloseFailed {
        last_error: Win32Error,
        close_error: Win32Error,
    },
}

impl AcquireError {
    pub(crate) fn exit_code(self) -> u8 {
        match self {
            Self::TemporaryHandleCloseFailed { .. } => EXIT_CLOSE_ERROR,
            Self::CreateFailed(_) | Self::UnexpectedLastError(_) => EXIT_ACQUIRE_ERROR,
        }
    }
}

impl fmt::Display for AcquireError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CreateFailed(error) => write!(formatter, "CreateMutexW failed: {error}"),
            Self::UnexpectedLastError(error) => write!(
                formatter,
                "CreateMutexW returned a handle with unexpected last error: {error}"
            ),
            Self::TemporaryHandleCloseFailed {
                last_error,
                close_error,
            } => write!(
                formatter,
                "closing a temporary handle failed ({close_error}) after last error {last_error}"
            ),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CloseOutcome {
    Closed,
    Failed(Win32Error),
}

pub(crate) trait Platform {
    type Handle: Copy;

    fn create_mutex(name: &str) -> (Self::Handle, Win32Error);
    fn close_handle(handle: Self::Handle) -> Result<(), Win32Error>;
    fn is_null(handle: Self::Handle) -> bool;
    fn debug_message(message: &str);
}

pub(crate) struct InstanceGuard<P: Platform> {
    handle: Option<P::Handle>,
}

pub(crate) type SingleInstanceGuard = InstanceGuard<WindowsPlatform>;

impl<P: Platform> InstanceGuard<P> {
    pub(crate) fn close(mut self) -> CloseOutcome {
        let Some(handle) = self.handle.take() else {
            return CloseOutcome::Closed;
        };

        match P::close_handle(handle) {
            Ok(()) => CloseOutcome::Closed,
            Err(error) => CloseOutcome::Failed(error),
        }
    }
}

impl<P: Platform> Drop for InstanceGuard<P> {
    fn drop(&mut self) {
        let Some(handle) = self.handle.take() else {
            return;
        };

        if let Err(error) = P::close_handle(handle) {
            P::debug_message(&format!(
                "EasyGit: single-instance guard fallback close failed: {error}; not retrying"
            ));
        }
    }
}

pub(crate) enum GenericAcquireResult<P: Platform> {
    Acquired(InstanceGuard<P>),
    AlreadyRunning,
    Failed(AcquireError),
}

pub(crate) type AcquireResult = GenericAcquireResult<WindowsPlatform>;

pub(crate) struct WindowsPlatform;

impl Platform for WindowsPlatform {
    type Handle = HANDLE;

    fn create_mutex(name: &str) -> (Self::Handle, Win32Error) {
        let wide_name = to_wide_null(name);

        // Clear any stale thread-local last error before the call so that a
        // newly created mutex leaves ERROR_SUCCESS. The result of GetLastError
        // is saved immediately, before any other Win32 API is invoked.
        unsafe {
            SetLastError(ERROR_SUCCESS);
        }
        let handle = unsafe { CreateMutexW(std::ptr::null(), 0, wide_name.as_ptr()) };
        let last_error = Win32Error(unsafe { GetLastError() });

        (handle, last_error)
    }

    fn close_handle(handle: Self::Handle) -> Result<(), Win32Error> {
        if unsafe { CloseHandle(handle) } == 0 {
            Err(Win32Error(unsafe { GetLastError() }))
        } else {
            Ok(())
        }
    }

    fn is_null(handle: Self::Handle) -> bool {
        handle.is_null()
    }

    fn debug_message(message: &str) {
        let wide_message = to_wide_null(message);
        unsafe {
            OutputDebugStringW(wide_message.as_ptr());
        }
    }
}

fn to_wide_null(message: &str) -> Vec<u16> {
    message
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect::<Vec<_>>()
}

fn acquire_with<P: Platform>(name: &str) -> GenericAcquireResult<P> {
    let (handle, last_error) = P::create_mutex(name);

    if P::is_null(handle) {
        return GenericAcquireResult::Failed(AcquireError::CreateFailed(last_error));
    }

    if last_error.code() == ERROR_ALREADY_EXISTS {
        return match P::close_handle(handle) {
            Ok(()) => GenericAcquireResult::AlreadyRunning,
            Err(close_error) => {
                GenericAcquireResult::Failed(AcquireError::TemporaryHandleCloseFailed {
                    last_error,
                    close_error,
                })
            }
        };
    }

    if last_error.code() == ERROR_SUCCESS {
        return GenericAcquireResult::Acquired(InstanceGuard {
            handle: Some(handle),
        });
    }

    match P::close_handle(handle) {
        Ok(()) => GenericAcquireResult::Failed(AcquireError::UnexpectedLastError(last_error)),
        Err(close_error) => {
            GenericAcquireResult::Failed(AcquireError::TemporaryHandleCloseFailed {
                last_error,
                close_error,
            })
        }
    }
}

pub(crate) fn acquire() -> AcquireResult {
    acquire_with::<WindowsPlatform>(PRODUCTION_MUTEX_NAME)
}

#[cfg(feature = "test-support")]
pub(crate) fn acquire_named(name: &str) -> AcquireResult {
    acquire_with::<WindowsPlatform>(name)
}

pub(crate) fn debug_message(message: &str) {
    WindowsPlatform::debug_message(message);
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::VecDeque;

    use windows_sys::Win32::Foundation::ERROR_ALREADY_EXISTS;

    use super::{
        acquire_with, AcquireError, CloseOutcome, GenericAcquireResult, InstanceGuard, Platform,
        Win32Error, EXIT_ACQUIRE_ERROR, EXIT_CLOSE_ERROR, PRODUCTION_MUTEX_NAME,
    };

    #[derive(Default)]
    struct TestState {
        handle: usize,
        create_last_error: u32,
        close_results: VecDeque<Result<(), Win32Error>>,
        close_calls: usize,
        debug_messages: Vec<String>,
        created_names: Vec<String>,
    }

    thread_local! {
        static TEST_STATE: RefCell<TestState> = RefCell::new(TestState::default());
    }

    struct TestPlatform;

    impl Platform for TestPlatform {
        type Handle = usize;

        fn create_mutex(name: &str) -> (Self::Handle, Win32Error) {
            TEST_STATE.with(|state| {
                let mut state = state.borrow_mut();
                state.created_names.push(name.to_owned());
                (state.handle, Win32Error(state.create_last_error))
            })
        }

        fn close_handle(_handle: Self::Handle) -> Result<(), Win32Error> {
            TEST_STATE.with(|state| {
                let mut state = state.borrow_mut();
                state.close_calls += 1;
                state.close_results.pop_front().unwrap_or(Ok(()))
            })
        }

        fn is_null(handle: Self::Handle) -> bool {
            handle == 0
        }

        fn debug_message(message: &str) {
            TEST_STATE.with(|state| {
                state.borrow_mut().debug_messages.push(message.to_owned());
            });
        }
    }

    fn reset_test_state(
        handle: usize,
        create_last_error: u32,
        close_results: Vec<Result<(), Win32Error>>,
    ) {
        TEST_STATE.with(|state| {
            *state.borrow_mut() = TestState {
                handle,
                create_last_error,
                close_results: close_results.into(),
                close_calls: 0,
                debug_messages: Vec::new(),
                created_names: Vec::new(),
            };
        });
    }

    fn close_calls() -> usize {
        TEST_STATE.with(|state| state.borrow().close_calls)
    }

    fn debug_messages() -> Vec<String> {
        TEST_STATE.with(|state| state.borrow().debug_messages.clone())
    }

    #[test]
    fn production_name_is_local_and_stable() {
        assert_eq!(PRODUCTION_MUTEX_NAME, r"Local\ezgitgui_single_instance");
    }

    #[test]
    fn acquires_new_mutex_and_drop_closes_once() {
        reset_test_state(0x100, 0, Vec::new());

        let result = acquire_with::<TestPlatform>(r"Local\ezgitgui_test_unit");

        match result {
            GenericAcquireResult::Acquired(guard) => {
                assert_eq!(close_calls(), 0);
                drop(guard);
                assert_eq!(close_calls(), 1);
            }
            GenericAcquireResult::AlreadyRunning => panic!("expected Acquired"),
            GenericAcquireResult::Failed(error) => panic!("expected Acquired, got {error}"),
        }
    }

    #[test]
    fn create_failure_maps_to_exit_code_1() {
        reset_test_state(0, 5, Vec::new());

        let result = acquire_with::<TestPlatform>(r"Local\ezgitgui_test_unit");

        match result {
            GenericAcquireResult::Failed(error) => {
                assert_eq!(error, AcquireError::CreateFailed(Win32Error(5)));
                assert_eq!(error.exit_code(), EXIT_ACQUIRE_ERROR);
                assert_eq!(close_calls(), 0);
            }
            _ => panic!("expected Failed(CreateFailed)"),
        }
    }

    #[test]
    fn already_running_closes_temporary_handle_once() {
        reset_test_state(0x100, ERROR_ALREADY_EXISTS, vec![Ok(())]);

        let result = acquire_with::<TestPlatform>(r"Local\ezgitgui_test_unit");

        assert!(matches!(result, GenericAcquireResult::AlreadyRunning));
        assert_eq!(close_calls(), 1);
    }

    #[test]
    fn already_running_close_failure_maps_to_exit_code_2() {
        reset_test_state(0x100, ERROR_ALREADY_EXISTS, vec![Err(Win32Error(6))]);

        let result = acquire_with::<TestPlatform>(r"Local\ezgitgui_test_unit");

        match result {
            GenericAcquireResult::Failed(error) => {
                assert_eq!(
                    error,
                    AcquireError::TemporaryHandleCloseFailed {
                        last_error: Win32Error(ERROR_ALREADY_EXISTS),
                        close_error: Win32Error(6),
                    }
                );
                assert_eq!(error.exit_code(), EXIT_CLOSE_ERROR);
                assert_eq!(close_calls(), 1);
            }
            _ => panic!("expected Failed(TemporaryHandleCloseFailed)"),
        }
    }

    #[test]
    fn unexpected_last_error_fails_closed_and_closes_once() {
        reset_test_state(0x100, 999, vec![Ok(())]);

        let result = acquire_with::<TestPlatform>(r"Local\ezgitgui_test_unit");

        match result {
            GenericAcquireResult::Failed(error) => {
                assert_eq!(error, AcquireError::UnexpectedLastError(Win32Error(999)));
                assert_eq!(error.exit_code(), EXIT_ACQUIRE_ERROR);
                assert_eq!(close_calls(), 1);
            }
            _ => panic!("expected Failed(UnexpectedLastError)"),
        }
    }

    #[test]
    fn unexpected_last_error_close_failure_maps_to_exit_code_2() {
        reset_test_state(0x100, 999, vec![Err(Win32Error(6))]);

        let result = acquire_with::<TestPlatform>(r"Local\ezgitgui_test_unit");

        match result {
            GenericAcquireResult::Failed(error) => {
                assert_eq!(
                    error,
                    AcquireError::TemporaryHandleCloseFailed {
                        last_error: Win32Error(999),
                        close_error: Win32Error(6),
                    }
                );
                assert_eq!(error.exit_code(), EXIT_CLOSE_ERROR);
                assert_eq!(close_calls(), 1);
            }
            _ => panic!("expected Failed(TemporaryHandleCloseFailed)"),
        }
    }

    #[test]
    fn explicit_close_takes_handle_and_does_not_close_again_on_drop() {
        reset_test_state(0x100, 0, vec![Ok(())]);
        let guard = match acquire_with::<TestPlatform>(r"Local\ezgitgui_test_unit") {
            GenericAcquireResult::Acquired(guard) => guard,
            _ => panic!("expected Acquired"),
        };

        assert_eq!(guard.close(), CloseOutcome::Closed);
        assert_eq!(close_calls(), 1);
    }

    #[test]
    fn explicit_close_failure_is_not_retried_on_drop() {
        reset_test_state(0x100, 0, vec![Err(Win32Error(9))]);
        let guard = match acquire_with::<TestPlatform>(r"Local\ezgitgui_test_unit") {
            GenericAcquireResult::Acquired(guard) => guard,
            _ => panic!("expected Acquired"),
        };

        assert_eq!(guard.close(), CloseOutcome::Failed(Win32Error(9)));
        assert_eq!(close_calls(), 1);
    }

    #[test]
    fn early_return_drop_closes_once_and_reports_fallback_failure() {
        reset_test_state(0x100, 0, vec![Err(Win32Error(9))]);

        fn early_return() {
            let _guard = match acquire_with::<TestPlatform>(r"Local\ezgitgui_test_unit") {
                GenericAcquireResult::Acquired(guard) => guard,
                _ => panic!("expected Acquired"),
            };
        }

        early_return();

        assert_eq!(close_calls(), 1);
        assert_eq!(debug_messages().len(), 1);
    }

    #[test]
    fn guard_type_accepts_handle_state() {
        let guard = InstanceGuard::<TestPlatform> {
            handle: Some(0x200),
        };
        reset_test_state(0, 0, vec![Ok(())]);
        assert_eq!(guard.close(), CloseOutcome::Closed);
        assert_eq!(close_calls(), 1);
    }

    #[test]
    fn production_source_does_not_use_wait_or_release_mutex() {
        let source = include_str!("single_instance.rs");
        let production = source
            .split("#[cfg(test)]")
            .next()
            .expect("production section exists");
        assert!(!production.contains("WaitForSingleObject"));
        assert!(!production.contains("ReleaseMutex"));
    }
}
