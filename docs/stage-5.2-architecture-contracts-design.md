# Stage 5.2 — Architecture & Contracts Design (Traceability Record)

> **Status:** traceability reconstruction recorded during Stage 5 Closure Remediation (AUD-01). This document records documented and implemented Stage 5.2 decisions/contracts. It does not re-issue historical approval or claim that a pre-implementation design freeze is preserved in the repository.

## Purpose and evidence rules

- **USER-APPROVED** — an explicit user approval artifact exists in the repository.
- **DOCUMENTED** — the decision/contract is stated in repository documentation or a historical stage report.
- **IMPLEMENTED** — the behavior/contract exists in a recorded commit and/or the current tree; this is not evidence of prior approval.
- **NOT TRACEABLE** — repository evidence is insufficient to establish the claim.

Repository evidence examined:

- `ARCHITECTURE.md` — Stage 5.2 implementation section and follow-up sections.
- `PROGRESS.md` — Stage 5.2 report and follow-up history.
- `docs/ipc-contracts.md` — Stage 5.2 IPC protocol v2 contract section.
- `docs/security.md`, `docs/error-codes.md`, `docs/release.md`.
- `CHANGELOG.md`, `PROJECT_CONTEXT.md`, `ROADMAP.md`, `AGENTS.md`, `README.md`.
- Git history: `ef8163f` (`5.1`), `04a644d` (`5.2`), `8eb7900` (`v0.5.3-hotfix1`).
- `docs/adr/` contains no files; no ADR was created, changed, or renumbered for this record.

## Scope confirmed in documentation and implementation

Stage 5.2 is documented as **Local Git Write Operations** with sub-stages 5.2.0 Contracts & Domain, 5.2.1 Repository Identity/Admission/Recovery Integration, 5.2.2 Stage/Unstage, 5.2.4 Commit, 5.2.5 IPC protocol v2 & Frontend, and 5.2.6 Final Recovery & Security Verification. **5.2.3 Discard is deferred / NOT IMPLEMENTED.**

Sources: `ARCHITECTURE.md` Stage 5.2 section; `PROGRESS.md` Stage 5.2 report; `docs/ipc-contracts.md` Stage 5.2 section; commit `04a644d`.

## Confirmed contracts and decisions

The following are **DOCUMENTED** in the repository and **IMPLEMENTED** in `04a644d` / the current tree:

- **Single write pipeline:** `OperationRegistry → RecoveryService repository-scoped reservation/preflight → durable recovery journal → DurableLauncher/Job Object → trusted ProcessConfirmation → postcondition verification → atomic Database Actor resolution`. Write Git processes are not launched directly from IPC/frontend.
- **Repository identity and coordination:** canonical worktree root and common Git directory are resolved through controlled read-only Git commands. `repository_key` is derived from the common directory and `worktree_key` from the worktree root; raw absolute paths are not written to the journal. Linked worktrees sharing a common directory exclude each other; independent repositories may run in parallel within the existing global operation limit of 4.
- **Typed write evidence and limits:** `LocalWriteEvidence` schema v1 uses `deny_unknown_fields`; limits include at most 256 paths, at most 16 KiB total path characters, Commit message at most 64 KiB with NUL rejection, and bounded snapshot output. Stage/Unstage/Commit have typed per-operation postconditions and validators.
- **Stage/Unstage/Commit semantics:**
  - Stage uses path-limited `git add -A -- <paths>` with validated explicit file paths, including explicitly selected regular untracked files; no Stage All, no force, no ignored-file auto-add, no directories.
  - Unstage uses one path-limited index-only `git restore --staged --source=HEAD -- <paths>` command; unborn HEAD is rejected; worktree content is not changed.
  - Commit uses staged-only `git commit -F -` with the message passed through stdin, hooks enabled, signing through existing Git configuration, and the LocalWrite profile timeout (60s). Postcondition verification checks actual HEAD, parent set, commit tree versus baseline staged index, index/ref stability, locks, and unexpected mutations. `Commit PartiallySucceeded` is never auto-resolved.
- **Recovery/DB semantics:** Database Actor validates typed evidence in the atomic resolution path. Failed/cancelled/partial outcomes require the documented evidence and baseline conditions; unconfirmed outcomes remain blocked and are not auto-resolved. `TransactionBehavior::Immediate` is an implementation fact, while `TransactionBehavior` as an architectural policy remains **Open**.
- **IPC contract at Stage 5.2:** `IPC_PROTOCOL_VERSION` was raised from 1 to 2. Commands added: `git_preflight_write`, `git_get_repository_state`, `git_start_stage`, `git_start_unstage`, `git_start_commit`; `GetOperationResponse.writeResult` became required nullable; DTOs use strict camelCase/`deny_unknown_fields` where documented; ts-rs bindings were regenerated. **Current global IPC protocol is 4** after later Stage 5.3/5.4 additions; the Stage 5.2 section documents the protocol v2 contract at that stage and is not a statement of the current version.
- **Frontend scope:** Changes review/diff UI is separated from Git Operations write controls; explicit file selection, Stage/Unstage/Commit controls, progress/cancel/result, blocked/recovery UI and EN/RU localization are present. Stage All, Unstage All and Discard are absent.
- **Shutdown fence:** `OperationRegistry` shutdown uses the documented 15s policy; if write operations remain unconfirmed after the bounded wait, lifecycle logs critical, exits with code 1, and skips graceful Database Actor shutdown. Canonical DB/WAL/SHM are not modified/deleted by that path.
- **Discard 5.2.3:** deferred/NOT IMPLEMENTED; no production command, UI, `git restore --worktree`, or placeholder. Documented reason: residual TOCTOU overwrite risk that preflight/post-verification does not eliminate; requires separate security design and explicit owner risk acceptance.
- **Follow-up scope is separate:** Stage 5.2.7 manual recovery resolution and later Stage 5.2 UI/navigation/recovery follow-ups are documented in `ARCHITECTURE.md`, `PROGRESS.md`, and `docs/ipc-contracts.md` and are not retroactively part of the original Stage 5.2 contract freeze.

## Traceability matrix

| Claim | Status | Evidence and limitation |
|---|---|---|
| Stage 5.2 contracts and scope | **DOCUMENTED** | `ARCHITECTURE.md` Stage 5.2; `PROGRESS.md` Stage 5.2; `docs/ipc-contracts.md` Stage 5.2; `docs/security.md`; `CHANGELOG.md`. |
| Stage 5.2 implementation | **IMPLEMENTED** | Commit `04a644d` (`5.2`) and current tree. |
| A pre-implementation Stage 5.2 Architecture & Contracts Design approval record exists | **NOT TRACEABLE** | No separate design-freeze document or explicit approval artifact is present. `ARCHITECTURE.md` describes an "accepted implementation scope" and says the freeze is confirmed as the actual implementation of the scope; this is retrospective documentation, not proof of prior approval. Commit `04a644d` combines code and documentation. |
| Discard 5.2.3 is deferred/NOT IMPLEMENTED | **DOCUMENTED / NOT IMPLEMENTED** | `ARCHITECTURE.md`, `PROGRESS.md`, `docs/ipc-contracts.md`; no command/UI/implementation exists. |
| Explicit owner risk acceptance for Discard | **NOT TRACEABLE / OPEN** | Documentation states that separate security design and owner risk acceptance are required; no acceptance artifact exists. |
| `TransactionBehavior::Immediate` is an implementation fact | **DOCUMENTED / IMPLEMENTED** | Recovery resolution uses Immediate transactions; architectural policy remains Open. |
| Windows/Job Object runtime guarantees | **UNVERIFIED** | Real crash/restart, `KILL_ON_JOB_CLOSE`, fallback Job assignment, hooks/signing/GCM runtime, power loss/kernel crash, clean VM installation/provisioning, and Tauri runtime remain unverified. |

## What remains NOT TRACEABLE

- The original pre-implementation Stage 5.2 design approval/freeze record, date, reviewer and exact design baseline.
- Whether any design changed between an earlier design review and implementation commit `04a644d`; the commit combines implementation and documentation.
- The Hardening Design Addendum referenced by Stage 5.1 (see `docs/stage-5.0-final-architecture-contracts-freeze.md`); its contents and approval record are absent.
- Explicit owner risk acceptance for Discard 5.2.3.

## Relationship to later implementation

- Stage 5.1 foundation: commit `ef8163f` (`5.1`) and `PROGRESS.md` Stage 5.1.
- Stage 5.2 implementation: commit `04a644d` (`5.2`) and current tree.
- Stage 5.2.7 manual recovery resolution is a later explicit-user-action-only flow for failed trusted NotCreated Stage/Unstage/Commit entries; it is documented in `ARCHITECTURE.md`, `PROGRESS.md`, and `docs/ipc-contracts.md`.
- Stage 5.3/5.4/5.4.1 read-only History extensions later raised the global IPC protocol to 4 and added read-only History/Commit Diff; they do not change the historical Stage 5.2 record or make Discard/remote/GitHub functionality implemented.
- Stage 6 is not started. This record does not make Stage 5.2 or Stage 5 production-ready.
