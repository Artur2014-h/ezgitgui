import { fireEvent, screen, waitFor, within } from '@testing-library/react';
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
  startGitStatus: vi.fn(),
  startGitFileDiff: vi.fn(),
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
  startGitStage,
  startGitStatus,
  startGitUnstage,
} from '../../services/ipc/changesService';
import { useAppStore } from '../../stores/appStore';
import { renderWithQuery, resetUiStore } from '../../test/testUtils';
import type { ChangedFileDto, GetOperationResponse } from '../../types/ipc';
import { OperationsPage } from './OperationsPage';

const files: ChangedFileDto[] = [
  {
    path: 'src/lib.rs',
    originalPath: null,
    indexStatus: 'modified',
    worktreeStatus: 'modified',
  },
  {
    path: 'new.txt',
    originalPath: null,
    indexStatus: 'none',
    worktreeStatus: 'untracked',
  },
];

const mockedGetRepositoryState = vi.mocked(getRepositoryState);
const mockedStartStatus = vi.mocked(startGitStatus);
const mockedGetOperation = vi.mocked(getGitOperation);
const mockedPreflight = vi.mocked(preflightWrite);
const mockedStartStage = vi.mocked(startGitStage);
const mockedStartUnstage = vi.mocked(startGitUnstage);

const mixedFiles: ChangedFileDto[] = [
  {
    path: 'both.txt',
    originalPath: null,
    indexStatus: 'modified',
    worktreeStatus: 'modified',
  },
  {
    path: 'new.txt',
    originalPath: null,
    indexStatus: 'none',
    worktreeStatus: 'untracked',
  },
  {
    path: 'staged.txt',
    originalPath: null,
    indexStatus: 'modified',
    worktreeStatus: 'none',
  },
  {
    path: 'conflict.txt',
    originalPath: null,
    indexStatus: 'unmerged',
    worktreeStatus: 'unmerged',
  },
];

function succeededStatusFor(
  operationId: string,
  statusFiles: ChangedFileDto[],
): GetOperationResponse {
  return {
    operationId,
    state: 'succeeded',
    sequence: 1,
    status: { files: statusFiles },
    fileDiff: null,
    writeResult: null,
    historyResult: null,
    commitDiffResult: null,
    error: null,
  };
}

function succeededStatus(operationId: string): GetOperationResponse {
  return {
    operationId,
    state: 'succeeded',
    sequence: 1,
    status: { files },
    fileDiff: null,
    writeResult: null,
    historyResult: null,
    commitDiffResult: null,
    error: null,
  };
}

describe('OperationsPage', () => {
  beforeEach(() => {
    resetUiStore();
    vi.clearAllMocks();
    mockedGetRepositoryState.mockResolvedValue({
      admissionState: 'open',
      recoveryRequired: false,
      writeAllowed: true,
      recoveryIssues: [],
    });
    mockedStartStatus.mockResolvedValue({ operationId: 'status-1', state: 'running' });
    mockedGetOperation.mockImplementation(async (operationId) =>
      succeededStatus(operationId),
    );
  });

  it('contains Stage, Unstage and Commit controls without Stage All or Discard', async () => {
    useAppStore.setState({ activeRepositoryPath: 'C:/repo' });
    renderWithQuery(<OperationsPage />);
    await waitFor(() =>
      expect(screen.getByRole('button', { name: /Stage selected/ })).toBeVisible(),
    );
    expect(screen.getByRole('heading', { name: 'Git Operations' })).toBeVisible();
    const fileList = screen.getByRole('region', { name: 'Changed files' });
    expect(
      within(fileList).getByRole('heading', { name: 'Changed files' }),
    ).toBeVisible();
    expect(within(fileList).getByLabelText('Select all')).toBeVisible();
    expect(
      within(screen.getByRole('region', { name: 'Local Git writes' })).queryByLabelText(
        'Select all',
      ),
    ).toBeNull();
    expect(screen.getByRole('button', { name: 'Unstage selected' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Commit staged (1)' })).toBeDisabled();
    expect(screen.getByLabelText('Commit message')).toBeVisible();
    expect(
      screen.getByLabelText(
        'I confirm that only already staged changes will be committed.',
      ),
    ).toBeVisible();
    expect(screen.getByText('0 / 65536 bytes')).toBeVisible();
    expect(screen.queryByRole('button', { name: /Stage All/i })).toBeNull();
    expect(screen.queryByRole('button', { name: /Discard/i })).toBeNull();
  });

  it('renders Git Operations controls in Russian', async () => {
    useAppStore.setState({ activeRepositoryPath: 'C:/repo' });
    renderWithQuery(<OperationsPage />, { locale: 'ru' });
    expect(
      await screen.findByRole('heading', { name: 'Git-операции' }),
    ).toBeVisible();
    const fileList = await screen.findByRole('region', {
      name: 'Изменённые файлы',
    });
    expect(within(fileList).getByLabelText('Выбрать все')).toBeVisible();
    expect(
      await screen.findByRole('button', { name: 'Индексировать выбранные' }),
    ).toBeVisible();
    expect(
      screen.getByRole('button', { name: 'Убрать из индекса выбранные' }),
    ).toBeVisible();
    expect(
      screen.getByRole('button', { name: 'Создать коммит (1)' }),
    ).toBeVisible();
  });

  it('Select all toggles only selectable files, supports indeterminate state and never starts writes', async () => {
    mockedGetOperation.mockImplementation(async (operationId) =>
      succeededStatusFor(operationId, mixedFiles),
    );
    mockedPreflight.mockResolvedValue({
      snapshotHash: 'snapshot',
      paths: [],
      admissionState: 'open',
      commitMessageRequired: false,
    });
    mockedStartStage.mockResolvedValue({ operationId: 'write-1', state: 'running' });
    mockedStartUnstage.mockResolvedValue({ operationId: 'write-2', state: 'running' });
    useAppStore.setState({ activeRepositoryPath: 'C:/repo' });
    renderWithQuery(<OperationsPage />);
    const fileList = await screen.findByRole('region', {
      name: 'Changed files',
    });
    const selectAll = within(fileList).getByLabelText('Select all');
    const both = screen.getByLabelText('Select both.txt for a Git write operation');
    const untracked = screen.getByLabelText('Select new.txt for a Git write operation');
    const stagedOnly = screen.getByLabelText('Select staged.txt for a Git write operation');
    const unmerged = screen.getByLabelText('Select conflict.txt for a Git write operation');
    expect(selectAll).not.toBeChecked();
    expect(selectAll).toHaveProperty('indeterminate', false);
    expect(unmerged).toBeDisabled();

    fireEvent.click(selectAll);
    expect(both).toBeChecked();
    expect(untracked).toBeChecked();
    expect(stagedOnly).toBeChecked();
    expect(unmerged).not.toBeChecked();
    expect(selectAll).toBeChecked();
    expect(selectAll).toHaveProperty('indeterminate', false);
    expect(mockedPreflight).not.toHaveBeenCalled();
    expect(mockedStartStage).not.toHaveBeenCalled();
    expect(mockedStartUnstage).not.toHaveBeenCalled();

    fireEvent.click(stagedOnly);
    expect(selectAll).not.toBeChecked();
    expect(selectAll).toHaveProperty('indeterminate', true);
    fireEvent.click(selectAll);
    expect(selectAll).toBeChecked();
    expect(selectAll).toHaveProperty('indeterminate', false);

    fireEvent.click(selectAll);
    expect(both).not.toBeChecked();
    expect(untracked).not.toBeChecked();
    expect(stagedOnly).not.toBeChecked();
    expect(selectAll).not.toBeChecked();
    expect(selectAll).toHaveProperty('indeterminate', false);
    expect(mockedPreflight).not.toHaveBeenCalled();
    expect(mockedStartStage).not.toHaveBeenCalled();
    expect(mockedStartUnstage).not.toHaveBeenCalled();
  });

  it('reconciles Select all state when the visible file list changes', async () => {
    const lists: Record<string, ChangedFileDto[]> = {
      'status-1': [mixedFiles[0]!],
      'status-2': [mixedFiles[0]!, mixedFiles[2]!],
      'status-3': [mixedFiles[2]!],
    };
    let nextStatus = 1;
    mockedStartStatus.mockImplementation(async () => ({
      operationId: `status-${nextStatus++}`,
      state: 'running',
    }));
    mockedGetOperation.mockImplementation(async (operationId) =>
      succeededStatusFor(operationId, lists[operationId] ?? []),
    );
    useAppStore.setState({ activeRepositoryPath: 'C:/repo' });
    renderWithQuery(<OperationsPage />);
    const selectAll = await screen.findByLabelText('Select all');
    await screen.findByLabelText('Select both.txt for a Git write operation');
    fireEvent.click(selectAll);
    expect(selectAll).toBeChecked();

    fireEvent.click(screen.getByRole('button', { name: 'Refresh' }));
    await screen.findByLabelText('Select staged.txt for a Git write operation');
    await waitFor(() => {
      expect(selectAll).not.toBeChecked();
      expect(selectAll).toHaveProperty('indeterminate', true);
    });

    fireEvent.click(selectAll);
    expect(selectAll).toBeChecked();
    fireEvent.click(screen.getByRole('button', { name: 'Refresh' }));
    await waitFor(() => {
      expect(screen.queryByLabelText('Select both.txt for a Git write operation')).toBeNull();
      expect(selectAll).toBeChecked();
      expect(selectAll).toHaveProperty('indeterminate', false);
    });
    expect(mockedPreflight).not.toHaveBeenCalled();
  });

  it('passes only operation-eligible selected paths after Select all', async () => {
    mockedGetOperation.mockImplementation(async (operationId) =>
      succeededStatusFor(operationId, mixedFiles),
    );
    mockedPreflight.mockResolvedValue({
      snapshotHash: 'snapshot',
      paths: [],
      admissionState: 'open',
      commitMessageRequired: false,
    });
    mockedStartStage.mockResolvedValue({ operationId: 'write-1', state: 'running' });
    useAppStore.setState({ activeRepositoryPath: 'C:/repo' });
    const first = renderWithQuery(<OperationsPage />);
    fireEvent.click(await screen.findByLabelText('Select all'));
    fireEvent.click(screen.getByRole('button', { name: 'Stage selected' }));
    await waitFor(() => expect(mockedStartStage).toHaveBeenCalled());
    expect(mockedPreflight).toHaveBeenCalledWith({
      repositoryPath: 'C:/repo',
      operation: 'stage',
      paths: ['both.txt', 'new.txt'],
      message: null,
    });
    first.unmount();

    mockedPreflight.mockClear();
    mockedStartUnstage.mockResolvedValue({ operationId: 'write-2', state: 'running' });
    renderWithQuery(<OperationsPage />);
    fireEvent.click(await screen.findByLabelText('Select all'));
    fireEvent.click(screen.getByRole('button', { name: 'Unstage selected' }));
    await waitFor(() => expect(mockedStartUnstage).toHaveBeenCalled());
    expect(mockedPreflight).toHaveBeenCalledWith({
      repositoryPath: 'C:/repo',
      operation: 'unstage',
      paths: ['both.txt', 'staged.txt'],
      message: null,
    });
  });
});
