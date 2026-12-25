import { act, fireEvent, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('../../services/ipc/changesService', () => ({
  getGitOperation: vi.fn(),
  cancelGitOperation: vi.fn(),
  getRepositoryState: vi.fn(),
  preflightWrite: vi.fn(),
  resolveManualRecovery: vi.fn(),
  startGitStage: vi.fn(),
  startGitUnstage: vi.fn(),
  startGitCommit: vi.fn(),
}));
vi.mock('../../services/events/gitOperationEvents', () => ({
  subscribeGitOperationUpdated: vi.fn().mockResolvedValue(() => undefined),
}));
vi.mock('../../services/ipc/diagnosticsService', () => ({
  reportDiagnostic: vi.fn().mockResolvedValue(undefined),
}));

import {
  getGitOperation,
  getRepositoryState,
  preflightWrite,
  resolveManualRecovery,
  startGitCommit,
  startGitStage,
  startGitUnstage,
} from '../../services/ipc/changesService';
import { renderWithQuery } from '../../test/testUtils';
import type { ChangedFileDto } from '../../types/ipc';
import { WriteActionsPanel } from './WriteActionsPanel';

const files: ChangedFileDto[] = [
  {
    path: 'src/lib.rs',
    originalPath: null,
    indexStatus: 'modified',
    worktreeStatus: 'modified',
  },
];

const mockedGetRepositoryState = vi.mocked(getRepositoryState);
const mockedPreflight = vi.mocked(preflightWrite);
const mockedStage = vi.mocked(startGitStage);
const mockedUnstage = vi.mocked(startGitUnstage);
const mockedCommit = vi.mocked(startGitCommit);
const mockedGetOperation = vi.mocked(getGitOperation);
const mockedResolveManualRecovery = vi.mocked(resolveManualRecovery);

describe('WriteActionsPanel', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockedResolveManualRecovery.mockReset();
    mockedGetRepositoryState.mockResolvedValue({
      admissionState: 'open',
      recoveryRequired: false,
      writeAllowed: true,
      recoveryIssues: [],
    });
    mockedPreflight.mockResolvedValue({
      snapshotHash: 'snapshot-1',
      paths: ['src/lib.rs'],
      admissionState: 'open',
      commitMessageRequired: false,
    });
    mockedStage.mockResolvedValue({ operationId: '10', state: 'running' });
    mockedCommit.mockResolvedValue({ operationId: '11', state: 'running' });
    mockedGetOperation.mockResolvedValue({
      operationId: '10',
      state: 'running',
      sequence: 1,
      status: null,
      fileDiff: null,
      writeResult: null,
      historyResult: null,
      commitDiffResult: null,
      error: null,
    });
  });

  it('stages selected files through preflight and typed start command', async () => {
    renderWithQuery(
      <WriteActionsPanel
        repositoryPath="C:/repo"
        files={files}
        selectedPaths={new Set(['src/lib.rs'])}
        onToggleSelection={() => undefined}
        onRefresh={() => undefined}
      />,
    );
    await waitFor(() => expect(mockedGetRepositoryState).toHaveBeenCalled());
    fireEvent.click(
      screen.getByRole('button', { name: 'Stage selected' }),
    );
    await waitFor(() => expect(mockedStage).toHaveBeenCalled());
    expect(mockedPreflight).toHaveBeenCalledWith({
      repositoryPath: 'C:/repo',
      operation: 'stage',
      paths: ['src/lib.rs'],
      message: null,
    });
    expect(mockedStage).toHaveBeenCalledWith(
      'C:/repo',
      'snapshot-1',
      ['src/lib.rs'],
    );
  });

  it('requires valid non-empty message and explicit confirmation before commit', async () => {
    renderWithQuery(
      <WriteActionsPanel
        repositoryPath="C:/repo"
        files={files}
        selectedPaths={new Set()}
        onToggleSelection={() => undefined}
        onRefresh={() => undefined}
      />,
    );
    await waitFor(() => expect(mockedGetRepositoryState).toHaveBeenCalled());
    const commitButton = screen.getByRole('button', {
      name: 'Commit staged (1)',
    });
    expect(commitButton).toBeDisabled();
    fireEvent.change(screen.getByLabelText('Commit message'), {
      target: { value: 'feat: stage 5.2' },
    });
    const confirmation = screen.getByLabelText(
      'I confirm that only already staged changes will be committed.',
    );
    expect(confirmation).not.toBeDisabled();
    fireEvent.click(confirmation);
    expect(commitButton).not.toBeDisabled();
    await act(async () => {
      fireEvent.click(commitButton);
    });
    await waitFor(() => expect(mockedCommit).toHaveBeenCalled());
    expect(mockedPreflight).toHaveBeenCalledWith({
      repositoryPath: 'C:/repo',
      operation: 'commit',
      paths: [],
      message: 'feat: stage 5.2',
    });
    expect(mockedCommit).toHaveBeenCalledWith(
      'C:/repo',
      'snapshot-1',
      'feat: stage 5.2',
    );
  });

  it.each([
    ['en', 'Writes to this repository are temporarily blocked. Recovery verification is required.'],
    ['ru', 'Запись в этом репозитории временно заблокирована. Требуется проверка состояния восстановления (Recovery).'],
  ] as const)(
    'shows a safe localized blocked message without technical enum names (%s) and never auto-retries',
    async (locale, expected) => {
      mockedGetRepositoryState.mockResolvedValue({
        admissionState: 'blockedByUnconfirmed',
        recoveryRequired: true,
        writeAllowed: false,
        recoveryIssues: [],
      });
      renderWithQuery(
        <WriteActionsPanel
          repositoryPath="C:/repo"
          files={files}
          selectedPaths={new Set(['src/lib.rs'])}
          onToggleSelection={() => undefined}
          onRefresh={() => undefined}
        />,
        { locale },
      );
      expect(await screen.findByText(expected)).toBeVisible();
      expect(screen.queryByText(/blockedByUnconfirmed/)).toBeNull();
      expect(screen.queryByText(/BlockedByUnconfirmed/)).toBeNull();
      expect(screen.queryByText(/UncertainAdmission/)).toBeNull();
      expect(mockedPreflight).not.toHaveBeenCalled();
      expect(mockedStage).not.toHaveBeenCalled();
      expect(mockedUnstage).not.toHaveBeenCalled();
      expect(mockedCommit).not.toHaveBeenCalled();
      expect(mockedGetRepositoryState).toHaveBeenCalledTimes(1);
    },
  );

  it('lists recovery issues, never auto-invokes manual resolution, and resolves only on explicit click', async () => {
    const onRefresh = vi.fn();
    mockedGetRepositoryState
      .mockResolvedValueOnce({
        admissionState: 'blockedByUnconfirmed',
        recoveryRequired: true,
        writeAllowed: false,
        recoveryIssues: [
          {
            recoveryId: 'old-1',
            kind: 'stage',
            reasonCode: 'RECOVERY_EVIDENCE_INSUFFICIENT',
            eligibleForManualResolution: true,
          },
        ],
      })
      .mockResolvedValueOnce({
        admissionState: 'open',
        recoveryRequired: false,
        writeAllowed: true,
        recoveryIssues: [],
      });
    let completeResolution:
      | ((value: Awaited<ReturnType<typeof resolveManualRecovery>>) => void)
      | null = null;
    mockedResolveManualRecovery.mockImplementation(
      () =>
        new Promise((resolve) => {
          completeResolution = resolve;
        }),
    );
    renderWithQuery(
      <WriteActionsPanel
        repositoryPath="C:/repo"
        files={files}
        selectedPaths={new Set(['src/lib.rs'])}
        onToggleSelection={() => undefined}
        onRefresh={onRefresh}
      />,
    );
    const button = await screen.findByRole('button', {
      name: 'Inspect and resolve recovery: Stage',
    });
    expect(
      screen.getByText(/Available recovery evidence is insufficient/),
    ).toBeVisible();
    expect(mockedResolveManualRecovery).not.toHaveBeenCalled();

    fireEvent.click(button);
    await waitFor(() =>
      expect(mockedResolveManualRecovery).toHaveBeenCalledWith(
        'C:/repo',
        'old-1',
      ),
    );
    expect(button).toBeDisabled();
    expect(screen.getByText('Inspecting repository…')).toBeVisible();
    expect(completeResolution).not.toBeNull();
    await act(async () => {
      completeResolution!({
        recoveryId: 'old-1',
        status: 'resolved',
        reasonCode: null,
        admissionState: 'open',
        recoveryRequired: false,
        writeAllowed: true,
        remainingIssues: [],
      });
    });
    expect(await screen.findByText('Recovery entry resolved.')).toBeVisible();
    await waitFor(() => expect(onRefresh).toHaveBeenCalled());
    expect(
      screen.queryByText(
        'Writes to this repository are temporarily blocked. Recovery verification is required.',
      ),
    ).toBeNull();
    expect(mockedResolveManualRecovery).toHaveBeenCalledTimes(1);
  });

  it.each([
    [
      'en',
      'stillBlocked',
      'RECOVERY_BASELINE_MISMATCH',
      'Recovery verification did not resolve the entry. The repository remains blocked.',
      'The repository state no longer matches the stored recovery baseline.',
    ],
    [
      'ru',
      'stillBlocked',
      'RECOVERY_BASELINE_MISMATCH',
      'Проверка не разрешила запись. Репозиторий остаётся заблокированным.',
      'Текущее состояние репозитория больше не совпадает с сохранённым baseline восстановления.',
    ],
    [
      'en',
      'uncertain',
      'RECOVERY_RESOLUTION_UNCERTAIN',
      'Recovery resolution status could not be confirmed. Refresh the repository state before trying again.',
      'The recovery resolution result could not be confirmed. The repository remains blocked until state is reconciled.',
    ],
  ] as const)(
    'keeps the block and localizes stillBlocked/uncertain outcomes (%s, %s)',
    async (locale, status, reasonCode, statusText, reasonText) => {
      const blockedState = {
        admissionState: 'blockedByUnconfirmed' as const,
        recoveryRequired: true,
        writeAllowed: false,
        recoveryIssues: [
          {
            recoveryId: 'old-1',
            kind: 'stage' as const,
            reasonCode: 'RECOVERY_EVIDENCE_INSUFFICIENT' as const,
            eligibleForManualResolution: true,
          },
        ],
      };
      mockedGetRepositoryState
        .mockResolvedValueOnce(blockedState)
        .mockResolvedValueOnce(blockedState);
      mockedResolveManualRecovery.mockResolvedValue({
        recoveryId: 'old-1',
        status,
        reasonCode,
        admissionState: 'blockedByUnconfirmed',
        recoveryRequired: true,
        writeAllowed: false,
        remainingIssues: blockedState.recoveryIssues,
      });
      renderWithQuery(
        <WriteActionsPanel
          repositoryPath="C:/repo"
          files={files}
          selectedPaths={new Set()}
          onToggleSelection={() => undefined}
          onRefresh={() => undefined}
        />,
        { locale },
      );
      fireEvent.click(
        await screen.findByRole('button', {
          name:
            locale === 'ru'
              ? 'Проверить и разрешить восстановление: Индексация'
              : 'Inspect and resolve recovery: Stage',
        }),
      );
      expect(await screen.findByText(statusText)).toBeVisible();
      expect(screen.getByText(reasonText)).toBeVisible();
      expect(screen.queryByText('Recovery entry resolved.')).toBeNull();
      expect(screen.queryByText('Запись восстановления разрешена.')).toBeNull();
      expect(
        screen.getByText(
          locale === 'ru'
            ? 'Запись в этом репозитории временно заблокирована. Требуется проверка состояния восстановления (Recovery).'
            : 'Writes to this repository are temporarily blocked. Recovery verification is required.',
        ),
      ).toBeVisible();
      expect(mockedResolveManualRecovery).toHaveBeenCalledTimes(1);
    },
  );

  it('hides the manual action for ineligible issues while showing the localized reason', async () => {
    mockedGetRepositoryState.mockResolvedValue({
      admissionState: 'blockedByUnconfirmed',
      recoveryRequired: true,
      writeAllowed: false,
      recoveryIssues: [
        {
          recoveryId: 'legacy-1',
          kind: 'commit',
          reasonCode: 'RECOVERY_ENTRY_INELIGIBLE',
          eligibleForManualResolution: false,
        },
      ],
    });
    renderWithQuery(
      <WriteActionsPanel
        repositoryPath="C:/repo"
        files={files}
        selectedPaths={new Set()}
        onToggleSelection={() => undefined}
        onRefresh={() => undefined}
      />,
      { locale: 'ru' },
    );
    expect(
      await screen.findByText(/не подходит для ручного разрешения/),
    ).toBeVisible();
    expect(
      screen.queryByRole('button', { name: /разрешить восстановление/ }),
    ).toBeNull();
    expect(mockedResolveManualRecovery).not.toHaveBeenCalled();
  });
});
