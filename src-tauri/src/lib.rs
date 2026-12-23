mod app;
pub mod application;
mod commands;
pub mod domain;
mod errors;
pub mod infrastructure;
mod logging;
mod single_instance;
#[cfg(test)]
mod ts_contract;
mod util;

pub use application::app_info::IPC_PROTOCOL_VERSION;
pub use errors::AppError;

use std::process::ExitCode;

use crate::single_instance::{AcquireResult, CloseOutcome, SingleInstanceGuard};

pub fn run() -> ExitCode {
    run_guarded(single_instance::acquire())
}

fn run_guarded(acquire_result: AcquireResult) -> ExitCode {
    let guard: SingleInstanceGuard = match acquire_result {
        AcquireResult::Acquired(guard) => guard,
        AcquireResult::AlreadyRunning => return ExitCode::from(0),
        AcquireResult::Failed(error) => {
            single_instance::debug_message(&format!(
                "EasyGit: single-instance guard acquisition failed: {error}"
            ));
            return ExitCode::from(error.exit_code());
        }
    };

    let primary_code = app::lifecycle::run_inner();

    match guard.close() {
        CloseOutcome::Closed => ExitCode::from(primary_code),
        CloseOutcome::Failed(error) => {
            single_instance::debug_message(&format!(
                "EasyGit: single-instance guard close failed: {error}; not retrying"
            ));
            ExitCode::from(single_instance::EXIT_CLOSE_ERROR)
        }
    }
}

#[cfg(feature = "test-support")]
#[doc(hidden)]
pub mod test_support {
    use std::process::ExitCode;

    use crate::single_instance::{
        self, AcquireResult, CloseOutcome, SingleInstanceGuard, EXIT_CLOSE_ERROR,
    };

    pub const PRODUCTION_MUTEX_NAME: &str = single_instance::PRODUCTION_MUTEX_NAME;

    pub enum TestAcquireResult {
        Acquired(TestGuard),
        AlreadyRunning,
        Failed { exit_code: u8 },
    }

    pub struct TestGuard {
        inner: SingleInstanceGuard,
    }

    impl TestGuard {
        pub fn close(self) -> u8 {
            match self.inner.close() {
                CloseOutcome::Closed => 0,
                CloseOutcome::Failed(error) => {
                    single_instance::debug_message(&format!(
                        "EasyGit test helper: guard close failed: {error}; not retrying"
                    ));
                    EXIT_CLOSE_ERROR
                }
            }
        }
    }

    pub fn acquire(mutex_name: &str) -> TestAcquireResult {
        match single_instance::acquire_named(mutex_name) {
            AcquireResult::Acquired(guard) => {
                TestAcquireResult::Acquired(TestGuard { inner: guard })
            }
            AcquireResult::AlreadyRunning => TestAcquireResult::AlreadyRunning,
            AcquireResult::Failed(error) => TestAcquireResult::Failed {
                exit_code: error.exit_code(),
            },
        }
    }

    pub fn run_with_mutex_name(mutex_name: &str) -> ExitCode {
        crate::run_guarded(single_instance::acquire_named(mutex_name))
    }
}
