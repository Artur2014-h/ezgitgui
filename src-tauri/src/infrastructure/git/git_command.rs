use std::ffi::OsString;
use std::process::{Command, Stdio};

use crate::domain::changes::{DiffScope, RepoPath};
use crate::domain::history::{CommitOid, MAX_LOADED_COMMITS, MAX_LOCAL_REFS};

use super::error::{GitError, GitErrorKind};
use super::git_executable::GitExecutable;
use super::path::RepositoryRoot;

use crate::application::git_process::{REQUIRED_GIT_ENV, SAFE_PARENT_ENV_KEYS};

/// Console processes launched by this GUI executable must never allocate a
/// visible console window. `CREATE_NO_WINDOW` keeps stdio pipes and exit codes
/// working while omitting console allocation; `CREATE_NEW_CONSOLE` is never
/// used.
#[cfg(windows)]
pub(crate) const HIDDEN_CONSOLE_CREATION_FLAGS: u32 =
    windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

/// Typed, read-only Git command builder. The program is always `git`; callers
/// cannot supply raw arguments, environment variables, executables or a
/// working directory other than a validated `RepositoryRoot`.
#[derive(Debug, Clone)]
pub struct GitCommand {
    repository_root: RepositoryRoot,
    args: Vec<OsString>,
    operation_name: &'static str,
}

impl GitCommand {
    /// Stages 4.3 command construction: porcelain v2 status for the whole
    /// repository. No parsing or adapter logic is implemented here.
    pub fn status(repository_root: &RepositoryRoot) -> Self {
        let args = [
            "--literal-pathspecs",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "status.renames=true",
            "status",
            "--porcelain=v2",
            "-z",
            "--untracked-files=all",
        ]
        .into_iter()
        .map(OsString::from)
        .collect();
        Self {
            repository_root: repository_root.clone(),
            args,
            operation_name: "status",
        }
    }

    /// Stage 4.4 command construction for staged/unstaged diffs. Untracked
    /// files use a synthetic diff produced without invoking Git.
    pub fn diff(
        repository_root: &RepositoryRoot,
        scope: DiffScope,
        path: &RepoPath,
        old_path: Option<&RepoPath>,
    ) -> Result<Self, GitError> {
        if scope == DiffScope::Untracked {
            return Err(GitError::simple(GitErrorKind::CommandConfiguration(
                "untracked diff is generated synthetically without invoking git".to_owned(),
            )));
        }
        if old_path == Some(path) {
            return Err(GitError::simple(GitErrorKind::CommandConfiguration(
                "old path must differ from the current path".to_owned(),
            )));
        }

        let mut args: Vec<OsString> = [
            "--literal-pathspecs",
            "-c",
            "core.fsmonitor=false",
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--find-renames",
            "--unified=3",
        ]
        .into_iter()
        .map(OsString::from)
        .collect();
        if scope == DiffScope::Staged {
            args.push(OsString::from("--cached"));
        }
        args.push(OsString::from("--"));
        args.push(OsString::from(path.as_str()));
        if let Some(old_path) = old_path {
            args.push(OsString::from(old_path.as_str()));
        }

        Ok(Self {
            repository_root: repository_root.clone(),
            args,
            operation_name: "diff",
        })
    }

    pub fn operation_name(&self) -> &'static str {
        self.operation_name
    }

    fn local_read(
        repository_root: &RepositoryRoot,
        operation_name: &'static str,
        args: &[&str],
    ) -> Self {
        let args = args.iter().map(OsString::from).collect();
        Self {
            repository_root: repository_root.clone(),
            args,
            operation_name,
        }
    }

    pub(crate) fn local_toplevel(repository_root: &RepositoryRoot) -> Self {
        Self::local_read(
            repository_root,
            "local.toplevel",
            &["rev-parse", "--show-toplevel"],
        )
    }

    pub(crate) fn local_is_inside_work_tree(repository_root: &RepositoryRoot) -> Self {
        Self::local_read(
            repository_root,
            "local.inside-work-tree",
            &["rev-parse", "--is-inside-work-tree"],
        )
    }

    pub(crate) fn local_absolute_git_dir(repository_root: &RepositoryRoot) -> Self {
        Self::local_read(
            repository_root,
            "local.git-dir",
            &["rev-parse", "--absolute-git-dir"],
        )
    }

    pub(crate) fn local_git_common_dir(repository_root: &RepositoryRoot) -> Self {
        Self::local_read(
            repository_root,
            "local.git-common-dir",
            &["rev-parse", "--git-common-dir"],
        )
    }

    pub(crate) fn local_symbolic_head(repository_root: &RepositoryRoot) -> Self {
        Self::local_read(
            repository_root,
            "local.symbolic-head",
            &["symbolic-ref", "-q", "HEAD"],
        )
    }

    pub(crate) fn local_head_oid(repository_root: &RepositoryRoot) -> Self {
        Self::local_read(
            repository_root,
            "local.head",
            &["rev-parse", "--verify", "--quiet", "HEAD"],
        )
    }

    pub(crate) fn local_ls_files_stage(repository_root: &RepositoryRoot) -> Self {
        Self::local_read(
            repository_root,
            "local.ls-files",
            &["ls-files", "--stage", "-z"],
        )
    }

    pub(crate) fn local_ls_tree(
        repository_root: &RepositoryRoot,
        oid: &str,
    ) -> Result<Self, GitError> {
        validate_git_oid(oid)?;
        Ok(Self::local_read(
            repository_root,
            "local.ls-tree",
            &["ls-tree", "-r", "-z", "--full-tree", oid],
        ))
    }

    pub(crate) fn local_commit_metadata(
        repository_root: &RepositoryRoot,
        oid: &str,
    ) -> Result<Self, GitError> {
        validate_git_oid(oid)?;
        Ok(Self::local_read(
            repository_root,
            "local.commit-metadata",
            &["show", "-s", "--no-patch", "--format=%H%x00%P%x00%T", oid],
        ))
    }

    pub(crate) fn local_local_refs(repository_root: &RepositoryRoot) -> Self {
        Self::local_read(
            repository_root,
            "local.refs",
            &[
                "for-each-ref",
                "--sort=refname",
                "--format=%(refname)%00%(objectname)%00%(objecttype)%00%(*objectname)%00%(*objecttype)",
                "refs/heads",
                "refs/tags",
            ],
        )
    }

    pub(crate) fn local_history_log(
        repository_root: &RepositoryRoot,
        tips: &[CommitOid],
        max_count: usize,
        path: Option<&crate::domain::changes::RepoPath>,
    ) -> Result<Self, GitError> {
        if tips.is_empty() {
            return Err(GitError::simple(GitErrorKind::CommandConfiguration(
                "history log requires at least one validated tip object id".to_owned(),
            )));
        }
        if tips.len() > MAX_LOCAL_REFS + 1 {
            return Err(GitError::simple(GitErrorKind::CommandConfiguration(
                "history log tip count exceeds the approved local refs limit".to_owned(),
            )));
        }
        if max_count == 0 || max_count > MAX_LOADED_COMMITS + 1 {
            return Err(GitError::simple(GitErrorKind::CommandConfiguration(
                "history log max count is outside the approved bounds".to_owned(),
            )));
        }
        let mut seen = std::collections::BTreeSet::new();
        for tip in tips {
            if !seen.insert(tip.as_str()) {
                return Err(GitError::simple(GitErrorKind::CommandConfiguration(
                    "history log tips must be deduplicated".to_owned(),
                )));
            }
            validate_git_oid(tip.as_str())?;
        }

        // Fixed output format: OID, parents, author name/email/time,
        // committer name/email/time, subject, bounded body. `-z` terminates
        // each record with NUL while internal fields use explicit `%x00`.
        const HISTORY_LOG_FORMAT: &str =
            "%H%x00%P%x00%an%x00%ae%x00%at%x00%cn%x00%ce%x00%ct%x00%s%x00%b";
        let mut args: Vec<OsString> = [
            "--literal-pathspecs",
            "-c",
            "core.fsmonitor=false",
            "log",
            "--no-color",
            "--no-show-signature",
            "--no-decorate",
            "--encoding=UTF-8",
            "--topo-order",
            "-z",
            &format!("--format={HISTORY_LOG_FORMAT}"),
            &format!("--max-count={max_count}"),
        ]
        .into_iter()
        .map(OsString::from)
        .collect();
        for tip in tips {
            args.push(OsString::from(tip.as_str()));
        }
        // Validated revisions are terminated by `--`; an optional validated
        // literal RepoPath is the only pathspec ever passed to Git.
        args.push(OsString::from("--"));
        if let Some(path) = path {
            args.push(OsString::from(path.as_str()));
        }
        Ok(Self {
            repository_root: repository_root.clone(),
            args,
            operation_name: "local.history-log",
        })
    }

    /// Read-only commit diff against an explicit parent (or the root commit
    /// semantics when no parent exists). Both object ids are validated, no
    /// revision syntax, pathspec magic or external diff/textconv is allowed.
    pub(crate) fn local_commit_diff(
        repository_root: &RepositoryRoot,
        parent: Option<&CommitOid>,
        commit: &CommitOid,
    ) -> Result<Self, GitError> {
        validate_git_oid(commit.as_str())?;
        let mut args: Vec<OsString> = [
            "-c",
            "core.fsmonitor=false",
            "diff-tree",
            "--no-commit-id",
            "--root",
            "-p",
            "-r",
            "--find-renames",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--unified=3",
        ]
        .into_iter()
        .map(OsString::from)
        .collect();
        match parent {
            Some(parent_oid) => {
                validate_git_oid(parent_oid.as_str())?;
                args.push(OsString::from(parent_oid.as_str()));
                args.push(OsString::from(commit.as_str()));
            }
            None => {
                args.push(OsString::from(commit.as_str()));
            }
        }
        args.push(OsString::from("--"));
        Ok(Self {
            repository_root: repository_root.clone(),
            args,
            operation_name: "local.commit-diff",
        })
    }

    pub(crate) fn prepare(&self, executable: &GitExecutable) -> Command {
        let mut command = Command::new(executable.as_path());
        command.args(&self.args);
        command.current_dir(self.repository_root.as_path());
        command.stdin(Stdio::null());
        apply_controlled_environment(&mut command);
        apply_hidden_console(&mut command);
        command
    }
}

fn apply_hidden_console(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(HIDDEN_CONSOLE_CREATION_FLAGS);
    }
    #[cfg(not(windows))]
    {
        let _ = command;
    }
}

fn validate_git_oid(oid: &str) -> Result<(), GitError> {
    let valid_length = oid.len() == 40 || oid.len() == 64;
    if !valid_length || !oid.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(GitError::simple(GitErrorKind::CommandConfiguration(
            "Git object id must be hexadecimal".to_owned(),
        )));
    }
    Ok(())
}

fn apply_controlled_environment(command: &mut Command) {
    command.env_clear();
    for key in SAFE_PARENT_ENV_KEYS {
        if let Some(value) = std::env::var_os(key) {
            command.env(key, value);
        }
    }
    for (key, value) in REQUIRED_GIT_ENV {
        command.env(key, value);
    }
}

#[cfg(test)]
mod tests {
    use super::super::git_executable::GitExecutable;
    use super::*;

    fn test_executable() -> GitExecutable {
        if cfg!(windows) {
            GitExecutable::from_path_for_tests(r"C:\Tools\Git\cmd\git.exe")
        } else {
            GitExecutable::from_path_for_tests("/usr/bin/git")
        }
    }

    fn repository() -> (tempfile::TempDir, RepositoryRoot) {
        let root = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir(root.path().join(".git")).expect("create .git marker");
        let repository = RepositoryRoot::new(root.path()).expect("valid repository root");
        (root, repository)
    }

    fn args_strings(command: &Command) -> Vec<String> {
        command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect()
    }

    fn env_value(command: &Command, key: &str) -> Option<String> {
        command.get_envs().find_map(|(name, value)| {
            if name.to_string_lossy().eq_ignore_ascii_case(key) {
                value.map(|value| value.to_string_lossy().into_owned())
            } else {
                None
            }
        })
    }

    #[cfg(windows)]
    #[test]
    fn hidden_console_flags_forbid_new_console_windows() {
        use windows_sys::Win32::System::Threading::{CREATE_NEW_CONSOLE, CREATE_NO_WINDOW};
        assert_eq!(HIDDEN_CONSOLE_CREATION_FLAGS, CREATE_NO_WINDOW);
        assert_eq!(HIDDEN_CONSOLE_CREATION_FLAGS & CREATE_NEW_CONSOLE, 0);
    }

    #[test]
    fn status_command_has_required_flags_and_controlled_environment() {
        let (_temp, repository) = repository();
        let executable = test_executable();
        let command = GitCommand::status(&repository).prepare(&executable);

        assert_eq!(command.get_program(), executable.as_path().as_os_str());
        assert!(command.get_program().to_string_lossy().contains("git"));
        assert_eq!(
            args_strings(&command),
            vec![
                "--literal-pathspecs",
                "-c",
                "core.fsmonitor=false",
                "-c",
                "status.renames=true",
                "status",
                "--porcelain=v2",
                "-z",
                "--untracked-files=all",
            ]
        );
        assert_eq!(
            command.get_current_dir(),
            Some(repository.as_path()),
            "command must run only in the validated repository root"
        );

        assert_eq!(
            env_value(&command, "GIT_OPTIONAL_LOCKS").as_deref(),
            Some("0")
        );
        assert_eq!(
            env_value(&command, "GIT_TERMINAL_PROMPT").as_deref(),
            Some("0")
        );
        assert_eq!(env_value(&command, "GIT_PAGER").as_deref(), Some("cat"));

        let git_keys: Vec<String> = command
            .get_envs()
            .filter_map(|(key, _)| {
                let key = key.to_string_lossy().into_owned();
                if key.to_ascii_uppercase().starts_with("GIT_") {
                    Some(key)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(
            git_keys.len(),
            3,
            "only required GIT_* variables may be present: {git_keys:?}"
        );
    }

    #[test]
    fn controlled_environment_drops_injected_git_and_secret_variables() {
        let mut command = Command::new("unused");
        command
            .env("GIT_DIR", r"C:\evil\repo")
            .env("GIT_WORK_TREE", r"C:\evil\worktree")
            .env("GIT_EXTERNAL_DIFF", "evil-diff")
            .env("GIT_CONFIG_PARAMETERS", "status.renames=false")
            .env("SECRET_TOKEN", "secret");

        apply_controlled_environment(&mut command);

        for forbidden in [
            "GIT_DIR",
            "GIT_WORK_TREE",
            "GIT_EXTERNAL_DIFF",
            "GIT_CONFIG_PARAMETERS",
            "SECRET_TOKEN",
        ] {
            assert!(
                env_value(&command, forbidden).is_none(),
                "{forbidden} must not be inherited"
            );
        }
        assert_eq!(
            env_value(&command, "GIT_OPTIONAL_LOCKS").as_deref(),
            Some("0")
        );
        assert_eq!(env_value(&command, "GIT_PAGER").as_deref(), Some("cat"));

        for (key, _) in command.get_envs() {
            let key = key.to_string_lossy();
            let is_allowed_parent = SAFE_PARENT_ENV_KEYS
                .iter()
                .any(|allowed| allowed.eq_ignore_ascii_case(&key));
            let is_required = REQUIRED_GIT_ENV
                .iter()
                .any(|(required, _)| required.eq_ignore_ascii_case(&key));
            assert!(
                is_allowed_parent || is_required,
                "unexpected inherited variable: {key}"
            );
        }
    }

    #[test]
    fn diff_command_has_security_flags_and_paths_only_after_separator() {
        let (_temp, repository) = repository();
        let path = RepoPath::parse("--cached").expect("valid literal filename");
        let old_path = RepoPath::parse("dir/old name; echo <bad>.txt").expect("valid old path");

        let executable = test_executable();
        let staged = GitCommand::diff(&repository, DiffScope::Staged, &path, Some(&old_path))
            .expect("staged diff command")
            .prepare(&executable);
        assert_eq!(
            args_strings(&staged),
            vec![
                "--literal-pathspecs",
                "-c",
                "core.fsmonitor=false",
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "--no-color",
                "--find-renames",
                "--unified=3",
                "--cached",
                "--",
                "--cached",
                "dir/old name; echo <bad>.txt",
            ]
        );

        let unstaged = GitCommand::diff(&repository, DiffScope::Unstaged, &path, None)
            .expect("unstaged diff command")
            .prepare(&executable);
        assert_eq!(
            args_strings(&unstaged),
            vec![
                "--literal-pathspecs",
                "-c",
                "core.fsmonitor=false",
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "--no-color",
                "--find-renames",
                "--unified=3",
                "--",
                "--cached",
            ]
        );
    }

    #[test]
    fn diff_command_rejects_untracked_scope_and_matching_old_path() {
        let (_temp, repository) = repository();
        let path = RepoPath::parse("file.txt").expect("path");

        let untracked = GitCommand::diff(&repository, DiffScope::Untracked, &path, None)
            .expect_err("untracked diff is synthetic");
        assert!(matches!(
            untracked.kind(),
            GitErrorKind::CommandConfiguration(_)
        ));

        let same_old_path = GitCommand::diff(&repository, DiffScope::Staged, &path, Some(&path))
            .expect_err("old path must differ");
        assert!(matches!(
            same_old_path.kind(),
            GitErrorKind::CommandConfiguration(_)
        ));
    }
}
