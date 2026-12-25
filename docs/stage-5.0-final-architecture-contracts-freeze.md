# Stage 5.0 — Final Architecture & Contracts Freeze (Traceability Record)

> **Status:** traceability reconstruction recorded during Stage 5 Closure Remediation (AUD-01). This document does not re-issue a historical approval, does not create an ADR, and does not claim that Stage 5.0 was formally approved on a date or in a form not preserved in this repository.

## Purpose and evidence rules

This record separates what can be verified from what cannot:

- **USER-APPROVED** — an explicit user approval artifact (message, signed decision, or equivalent record) exists in the repository.
- **DOCUMENTED** — a decision, constraint, or scope is stated in repository documentation or a historical Stage report.
- **IMPLEMENTED** — the behavior or contract exists in the current source tree or a recorded implementation commit; implementation alone is not evidence of prior approval.
- **NOT TRACEABLE** — the repository does not contain evidence sufficient to establish the claim.

Repository evidence examined for this record:

- `PROGRESS.md` — Stage 5.1 report and chronological project history.
- `ARCHITECTURE.md` — Stage 0/4 architecture, Stage 4.10 startup/recovery constraints, and Stage 5.1–5.2 implementation sections.
- `PROJECT_CONTEXT.md`, `ROADMAP.md`, `CHANGELOG.md`, `AGENTS.md`, `README.md`.
- `docs/ipc-contracts.md`, `docs/security.md`, `docs/error-codes.md`, `docs/release.md`.
- Git history: `4953c9e` (`4.10`), `ef8163f` (`5.1`), `04a644d` (`5.2`), `8eb7900` (`v0.5.3-hotfix1`).
- `docs/adr/` contains no files; no ADR was created or renumbered for this record.

## Stage 5.0 traceability summary

| Claim | Classification | Evidence and limitation |
|---|---|---|
| A separately recorded Stage 5.0 Final Architecture & Contracts Freeze exists | **NOT TRACEABLE** | No Stage 5.0 heading, standalone document, commit, or approval artifact is present. `PROGRESS.md` begins Stage 5 implementation at Stage 5.1 (`Stage 5.1 — Write Infrastructure + Hardening H1–H5`). |
| Architectural boundaries inherited by Stage 5 were already documented/implemented before Stage 5.1 | **DOCUMENTED / IMPLEMENTED in earlier stages** | `ARCHITECTURE.md` §2/§10, Stage 4.10 sections, and `PROGRESS.md` Stage 4 history document Git CLI/typed builders, Database Actor, WAL/backup/recovery constraints, single-instance guard, typed IPC/events/AppError, and read-only safety boundaries. These are inherited constraints, not proof of a new Stage 5.0 sign-off. |
| Stage 5.1 H1–H5 was based on a "Hardening Design Addendum" | **DOCUMENTED as report assertion; approval artifact NOT TRACEABLE** | The Stage 5.1 report in `PROGRESS.md` says H1–H5 was implemented according to an approved "Hardening Design Addendum"; the addendum text and any separate approval record are not present in the repository. |
| Stage 5.1 implementation matches the documented H1–H5 infrastructure scope | **DOCUMENTED / IMPLEMENTED** | `PROGRESS.md` Stage 5.1, `ARCHITECTURE.md` Stage 5.1 section, and implementation commit `ef8163f` (`5.1`) record the recovery journal migrations v2/v3, typed process boundary, process confirmation, durable launch, admission, startup inspection, and shutdown behavior. |
| Individual detailed Stage 5.1 decisions were approved before implementation | **NOT TRACEABLE** | Current documentation and code describe the resulting implementation; no pre-implementation review record is present. Later implementation is not treated as proof of earlier approval. |

## Confirmed constraints documented for the Stage 5.1 foundation

These items are **DOCUMENTED** in repository records and **IMPLEMENTED** in `ef8163f` / the current tree; their exact pre-implementation approval is not independently traceable:

- SQLite access remains exclusively through the Database Actor; migrations v2 (`operation_recovery_journal`) and v3 (`0003_recovery_verification.sql`) are additive. Recovery transactions use `TransactionBehavior::Immediate` as an implementation fact, while `TransactionBehavior` as an architectural policy remains **Open**.
- Recovery journal SQL triggers enforce allowed phase transitions, immutable resolved/confirmation/identity/outcome data, no deletion, no resolved Unknown/blocking diagnostics, and no resolution without trusted process confirmation and required evidence.
- `GitProcessSpec` uses private fields, validated `Vec<OsString>` arguments with NUL rejection, typed `GitExecutionProfile` values (10s/60s/120s), stdin limits, and a controlled environment allowlist. Read-only `GitCommand` retains its typed builder; `ProcessLaunchConfig` is removed.
- `JobProcess` and `WindowsJobProcessLauncher` are private implementation details. `DurableLauncher` is the application boundary; `launch_prepared` is `pub(crate)`.
- `ProcessConfirmation` has private fields and a validated `pub(crate)` constructor. Trust relies on the crate/module boundary, validation, and Database Actor validation; it is not cryptographic attestation and not a compile-time sealed-producer guarantee.
- `RecoveryService` admission states include `Open`, `BlockedByUnconfirmed`, `Recovering`, `Starting`, `UncertainAdmission`, and `Closing`; no database await is performed while the admission mutex is held; lost ACK/timeout fails closed; closing/stale-reservation protections apply.
- Startup order is Guard → database open → fail-closed recovery journal load → blocks/projection → bounded local inspection → persist trusted confirmations only → reload → Tauri UI. Startup does not auto-resolve, auto-replay, or auto-kill orphan Jobs.
- `DurableJob::complete` requires confirmed termination, matching trusted confirmation, terminal classification, required evidence, and atomic Database Actor verify/resolve. Launch failure never auto-resolves.
- Discard is not part of the Stage 5.1 implementation. Automatic orphan Job termination at startup, remote/manual resolution for ambiguous Push/Pull/AliveOutsideJob, full Recovery UI/first-run state machine, and Windows runtime guarantees remain **OPEN/NOT IMPLEMENTED/UNVERIFIED** as recorded in `PROGRESS.md`.

## What remains NOT TRACEABLE

- The original Stage 5.0 freeze record, its exact scope, date, and explicit approval.
- The Hardening Design Addendum document, its revision history, and its approval record.
- Proof that every detailed design decision was approved before implementation rather than documented during or after implementation.
- Any separate formal sign-off that would allow treating Stage 5.0 as completed independently of this traceability record.

This record therefore claims only **DOCUMENTED/IMPLEMENTED** architecture and contracts with explicit gaps. It does not convert later implementation into prior approval and does not declare Stage 5.0 formally approved.

## Relationship to implementation stages

- Stage 5.1 implementation: commit `ef8163f` (`5.1`), current tree, `PROGRESS.md` Stage 5.1, `ARCHITECTURE.md` Stage 5.1 section.
- Stage 5.2 design/contracts traceability: [`docs/stage-5.2-architecture-contracts-design.md`](stage-5.2-architecture-contracts-design.md).
- Later Stage 5.3/5.4/5.4.1 read-only History work is separate later scope and does not retroactively establish Stage 5.0 approval.
