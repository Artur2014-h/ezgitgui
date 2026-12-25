#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use ts_rs::{Config, TS};

    use crate::commands::app_info::GetAppInfoResponse;
    use crate::commands::changes::{
        CancelOperationRequest, CancelOperationResponse, ChangeStatusDto, ChangedFileDto,
        DiffHunkDto, DiffLineDto, DiffLineKindDto, DiffScopeDto, DiffStatsDto, GetOperationRequest,
        GetOperationResponse, GitFileDiffDto, GitStatusDto, OperationIdDto, OperationStatusDto,
        StartGitFileDiffRequest, StartGitOperationResponse, StartGitStatusRequest,
    };
    use crate::commands::diagnostics::{
        DiagnosticLevel, FrontendDiagnosticComponent, ReportFrontendDiagnosticRequest,
        ReportFrontendDiagnosticResponse,
    };
    use crate::commands::events::{GitOperationUpdatedEvent, SettingsUpdatedEvent};
    use crate::commands::history::{
        CommitDiffDto, CommitDiffFileDto, HistoryCommitDto, HistoryFilterDto, HistoryFilterKindDto,
        HistoryPageDto, HistoryRefDto, HistoryRefKindDto, StartGitCommitDiffRequest,
        StartGitHistoryRequest,
    };
    use crate::commands::local_write::{
        AdmissionStateDto, GetRepositoryStateRequest, PreflightWriteRequest,
        PreflightWriteResponse, RepositoryStateResponse, StartCommitRequest, StartStageRequest,
        StartUnstageRequest, WriteOperationKindDto, WriteOperationResultDto, WriteOutcomeDto,
    };
    use crate::commands::settings::{
        AppMode, GetSettingsResponse, Locale, SettingsDto, ThemePreference, UpdateSettingsRequest,
        UpdateSettingsResponse,
    };
    use crate::errors::app_error::{AppError, ErrorCategory};

    fn generated_dir() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("src")
            .join("types")
            .join("generated")
    }

    macro_rules! assert_generated {
        ($ty:ty, $file:literal) => {{
            let expected = <$ty as TS>::export_to_string(&Config::default())
                .expect("generate TypeScript contract");
            let path = generated_dir().join($file);
            let actual = std::fs::read_to_string(&path).unwrap_or_else(|error| {
                panic!(
                    "missing generated file {}: {error}; run `cargo test export_bindings`",
                    path.display()
                )
            });
            assert_eq!(
                actual, expected,
                "generated TypeScript is out of sync for {}",
                $file
            );
        }};
    }

    #[test]
    fn generated_typescript_matches_rust_contracts() {
        assert_generated!(AppError, "AppError.ts");
        assert_generated!(ErrorCategory, "ErrorCategory.ts");
        assert_generated!(GetAppInfoResponse, "GetAppInfoResponse.ts");
        assert_generated!(GetSettingsResponse, "GetSettingsResponse.ts");
        assert_generated!(UpdateSettingsRequest, "UpdateSettingsRequest.ts");
        assert_generated!(UpdateSettingsResponse, "UpdateSettingsResponse.ts");
        assert_generated!(SettingsDto, "SettingsDto.ts");
        assert_generated!(Locale, "Locale.ts");
        assert_generated!(ThemePreference, "ThemePreference.ts");
        assert_generated!(AppMode, "AppMode.ts");
        assert_generated!(DiagnosticLevel, "DiagnosticLevel.ts");
        assert_generated!(
            FrontendDiagnosticComponent,
            "FrontendDiagnosticComponent.ts"
        );
        assert_generated!(
            ReportFrontendDiagnosticRequest,
            "ReportFrontendDiagnosticRequest.ts"
        );
        assert_generated!(
            ReportFrontendDiagnosticResponse,
            "ReportFrontendDiagnosticResponse.ts"
        );
        assert_generated!(SettingsUpdatedEvent, "SettingsUpdatedEvent.ts");
        assert_generated!(GitOperationUpdatedEvent, "GitOperationUpdatedEvent.ts");
        assert_generated!(OperationIdDto, "OperationIdDto.ts");
        assert_generated!(OperationStatusDto, "OperationStatusDto.ts");
        assert_generated!(DiffScopeDto, "DiffScopeDto.ts");
        assert_generated!(ChangeStatusDto, "ChangeStatusDto.ts");
        assert_generated!(DiffLineKindDto, "DiffLineKindDto.ts");
        assert_generated!(ChangedFileDto, "ChangedFileDto.ts");
        assert_generated!(GitStatusDto, "GitStatusDto.ts");
        assert_generated!(DiffLineDto, "DiffLineDto.ts");
        assert_generated!(DiffHunkDto, "DiffHunkDto.ts");
        assert_generated!(DiffStatsDto, "DiffStatsDto.ts");
        assert_generated!(GitFileDiffDto, "GitFileDiffDto.ts");
        assert_generated!(StartGitStatusRequest, "StartGitStatusRequest.ts");
        assert_generated!(StartGitFileDiffRequest, "StartGitFileDiffRequest.ts");
        assert_generated!(GetOperationRequest, "GetOperationRequest.ts");
        assert_generated!(CancelOperationRequest, "CancelOperationRequest.ts");
        assert_generated!(StartGitOperationResponse, "StartGitOperationResponse.ts");
        assert_generated!(GetOperationResponse, "GetOperationResponse.ts");
        assert_generated!(CancelOperationResponse, "CancelOperationResponse.ts");
        assert_generated!(WriteOperationKindDto, "WriteOperationKindDto.ts");
        assert_generated!(WriteOutcomeDto, "WriteOutcomeDto.ts");
        assert_generated!(AdmissionStateDto, "AdmissionStateDto.ts");
        assert_generated!(PreflightWriteRequest, "PreflightWriteRequest.ts");
        assert_generated!(PreflightWriteResponse, "PreflightWriteResponse.ts");
        assert_generated!(GetRepositoryStateRequest, "GetRepositoryStateRequest.ts");
        assert_generated!(RepositoryStateResponse, "RepositoryStateResponse.ts");
        assert_generated!(StartStageRequest, "StartStageRequest.ts");
        assert_generated!(StartUnstageRequest, "StartUnstageRequest.ts");
        assert_generated!(StartCommitRequest, "StartCommitRequest.ts");
        assert_generated!(WriteOperationResultDto, "WriteOperationResultDto.ts");
        assert_generated!(HistoryFilterKindDto, "HistoryFilterKindDto.ts");
        assert_generated!(HistoryFilterDto, "HistoryFilterDto.ts");
        assert_generated!(HistoryRefKindDto, "HistoryRefKindDto.ts");
        assert_generated!(HistoryRefDto, "HistoryRefDto.ts");
        assert_generated!(HistoryCommitDto, "HistoryCommitDto.ts");
        assert_generated!(HistoryPageDto, "HistoryPageDto.ts");
        assert_generated!(StartGitHistoryRequest, "StartGitHistoryRequest.ts");
        assert_generated!(CommitDiffFileDto, "CommitDiffFileDto.ts");
        assert_generated!(CommitDiffDto, "CommitDiffDto.ts");
        assert_generated!(StartGitCommitDiffRequest, "StartGitCommitDiffRequest.ts");
    }
}
