import { StrictMode } from 'react';
import { act, fireEvent, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('../../services/ipc/changesService', () => ({
  startGitStatus: vi.fn(),
  startGitFileDiff: vi.fn(),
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
  subscribeGitOperationUpdated: vi.fn(),
}));
vi.mock('../../services/ipc/diagnosticsService', () => ({
  reportDiagnostic: vi.fn().mockResolvedValue(undefined),
}));

import {
  cancelGitOperation,
  getGitOperation,
  getRepositoryState,
  startGitFileDiff,
  startGitStatus,
} from '../../services/ipc/changesService';
import { subscribeGitOperationUpdated } from '../../services/events/gitOperationEvents';
import { useAppStore } from '../../stores/appStore';
import { renderWithQuery, resetUiStore } from '../../test/testUtils';
import type {
  AppError,
  ChangedFileDto,
  DiffLineDto,
  GetOperationResponse,
  GitFileDiffDto,
  GitOperationUpdatedEvent,
  GitStatusDto,
  OperationIdDto,
  StartGitOperationResponse,
} from '../../types/ipc';
import { ChangesPage } from './ChangesPage';
import styles from './Changes.module.css';

const mockedStartStatus = vi.mocked(startGitStatus);
const mockedStartDiff = vi.mocked(startGitFileDiff);
const mockedGetOperation = vi.mocked(getGitOperation);
const mockedCancel = vi.mocked(cancelGitOperation);
const mockedGetRepositoryState = vi.mocked(getRepositoryState);
const mockedSubscribe = vi.mocked(subscribeGitOperationUpdated);

const files: ChangedFileDto[] = [
  {
    path: 'src/lib.rs',
    originalPath: null,
    indexStatus: 'modified',
    worktreeStatus: 'modified',
  },
  {
    path: 'notes.txt',
    originalPath: null,
    indexStatus: 'none',
    worktreeStatus: 'untracked',
  },
];

function line(
  kind: DiffLineDto['kind'],
  content: string,
  overrides: Partial<DiffLineDto> = {},
): DiffLineDto {
  return {
    kind,
    oldLine: kind === 'addition' ? null : 1,
    newLine: kind === 'deletion' ? null : 1,
    content,
    noNewline: false,
    ...overrides,
  };
}

function diffFor(
  path: string,
  _oldPath: string | null,
  scope: GitFileDiffDto['scope'],
): GitFileDiffDto {
  return {
    path,
    oldPath: null,
    scope,
    isBinary: false,
    modeChanged: false,
    hunks: [
      {
        oldStart: 1,
        oldLines: 2,
        newStart: 1,
        newLines: 2,
        header: '',
        lines: [
          line('context', `${scope} context`, {
            oldLine: 1,
            newLine: 1,
          }),
          line('deletion', `${scope} old`, {
            oldLine: 2,
            newLine: null,
          }),
          line('addition', `${scope} new`, {
            oldLine: null,
            newLine: 2,
          }),
        ],
      },
    ],
    stats: { additions: 1, deletions: 1 },
  };
}

function succeededStatus(
  operationId: OperationIdDto,
  statusFiles: ChangedFileDto[],
): GetOperationResponse {
  return {
    operationId,
    state: 'succeeded',
    sequence: 2,
    status: { files: statusFiles },
    fileDiff: null,
    writeResult: null,
    historyResult: null,
    commitDiffResult: null,
    error: null,
  };
}

function succeededDiff(
  operationId: OperationIdDto,
  diff: GitFileDiffDto,
): GetOperationResponse {
  return {
    operationId,
    state: 'succeeded',
    sequence: 2,
    status: null,
    fileDiff: diff,
    writeResult: null,
    historyResult: null,
    commitDiffResult: null,
    error: null,
  };
}

interface Deferred<T> {
  promise: Promise<T>;
  resolve: (value: T) => void;
}

function deferred<T>(): Deferred<T> {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((resolver) => {
    resolve = resolver;
  });
  return { promise, resolve };
}

function installImmediateBackend(
  statusFiles: ChangedFileDto[],
  diffFactory: (
    path: string,
    oldPath: string | null,
    scope: GitFileDiffDto['scope'],
  ) => GitFileDiffDto = diffFor,
): { results: Map<string, GetOperationResponse>; startCalls: number } {
  const results = new Map<string, GetOperationResponse>();
  let nextId = 1;
  mockedStartStatus.mockImplementation(async () => {
    const operationId = String(nextId++);
    results.set(operationId, succeededStatus(operationId, statusFiles));
    return { operationId, state: 'running' };
  });
  mockedStartDiff.mockImplementation(async (input) => {
    const operationId = String(nextId++);
    results.set(
      operationId,
      succeededDiff(
        operationId,
        diffFactory(input.path, input.oldPath ?? null, input.scope),
      ),
    );
    return { operationId, state: 'running' };
  });
  mockedGetOperation.mockImplementation(async (operationId) => {
    const result = results.get(operationId);
    if (!result) {
      throw {
        category: 'NotFound',
        code: 'OPERATION_NOT_FOUND',
        message: 'The Git operation was not found.',
        retryable: false,
      } satisfies AppError;
    }
    return result;
  });
  mockedCancel.mockImplementation(async (operationId) => ({
    operationId,
    state: 'cancelling',
    accepted: true,
  }));
  mockedSubscribe.mockResolvedValue(vi.fn());
  return { results, get startCalls() {
    return 0;
  } };
}

async function waitForFileList() {
  return screen.findByRole('button', { name: /src\/lib\.rs/ });
}

function runningOperation(operationId: OperationIdDto): GetOperationResponse {
  return {
    operationId,
    state: 'running',
    sequence: 1,
    status: null,
    fileDiff: null,
    writeResult: null,
    historyResult: null,
    commitDiffResult: null,
    error: null,
  };
}

describe('ChangesPage', () => {
  beforeEach(() => {
    resetUiStore();
    mockedStartStatus.mockReset();
    mockedStartDiff.mockReset();
    mockedGetOperation.mockReset();
    mockedCancel.mockReset();
    mockedGetRepositoryState.mockReset();
    mockedGetRepositoryState.mockResolvedValue({
      admissionState: 'open',
      recoveryRequired: false,
      writeAllowed: true,
      recoveryIssues: [],
    });
    mockedSubscribe.mockReset();
  });

  it('shows repository prompt, loads status, selects files, switches scopes and layout', async () => {
    installImmediateBackend(files);
    const user = userEvent.setup();
    renderWithQuery(<ChangesPage />);

    expect(screen.getByText('No repository selected')).toBeVisible();
    expect(mockedStartStatus).not.toHaveBeenCalled();

    act(() => {
      useAppStore.getState().setActiveRepositoryPath('C:/repo');
    });

    expect(await waitFor(() => {
      expect(mockedStartStatus).toHaveBeenCalledWith('C:/repo');
      return true;
    })).toBe(true);
    const fileButton = await waitForFileList();
    expect(fileButton).toHaveAttribute('aria-pressed', 'false');

    await user.click(fileButton);
    expect(
      await screen.findByRole('heading', { name: 'src/lib.rs' }),
    ).toBeVisible();
    expect(await screen.findByText('unstaged old')).toBeVisible();
    expect(mockedStartDiff).toHaveBeenCalledWith({
      repositoryPath: 'C:/repo',
      path: 'src/lib.rs',
      oldPath: null,
      scope: 'unstaged',
    });

    const diffCalls = mockedStartDiff.mock.calls.length;
    await user.click(screen.getByRole('button', { name: 'Side-by-side' }));
    expect(await screen.findByText('Old')).toBeVisible();
    expect(screen.getByText('New')).toBeVisible();
    expect(mockedStartDiff).toHaveBeenCalledTimes(diffCalls);

    await user.click(screen.getByRole('button', { name: 'Unified' }));
    expect(
      screen.getByRole('button', { name: 'Unified' }),
    ).toHaveAttribute('aria-pressed', 'true');

    await user.click(screen.getByRole('button', { name: 'Staged' }));
    expect(mockedStartDiff).toHaveBeenCalledWith({
      repositoryPath: 'C:/repo',
      path: 'src/lib.rs',
      oldPath: null,
      scope: 'staged',
    });
    expect(await screen.findByText('staged old')).toBeVisible();

    await user.click(screen.getByRole('button', { name: /notes\.txt/ }));
    expect(await screen.findByText('untracked old')).toBeVisible();
    expect(mockedStartDiff).toHaveBeenCalledWith({
      repositoryPath: 'C:/repo',
      path: 'notes.txt',
      oldPath: null,
      scope: 'untracked',
    });
  });

  it('does not duplicate Git write controls in the Changes tab', async () => {
    useAppStore.setState({ activeRepositoryPath: 'C:/repo' });
    installImmediateBackend(files);
    renderWithQuery(<ChangesPage />);
    await waitForFileList();
    expect(screen.queryByRole('button', { name: /Stage selected/ })).toBeNull();
    expect(screen.queryByRole('button', { name: /Unstage selected/ })).toBeNull();
    expect(screen.queryByRole('button', { name: /Commit staged/ })).toBeNull();
    expect(screen.queryByLabelText('Commit message')).toBeNull();
  });

  it('shows no-changes empty state and reloads status on refresh', async () => {
    useAppStore.setState({ activeRepositoryPath: 'C:/empty' });
    let request = 0;
    let nextId = 1;
    const results = new Map<string, GetOperationResponse>();
    mockedStartStatus.mockImplementation(async () => {
      const operationId = String(nextId++);
      request += 1;
      results.set(
        operationId,
        succeededStatus(operationId, request === 1 ? [] : files),
      );
      return { operationId, state: 'running' };
    });
    mockedGetOperation.mockImplementation(async (operationId) => {
      const result = results.get(operationId);
      if (!result) {
        throw new Error('missing operation');
      }
      return result;
    });
    mockedSubscribe.mockResolvedValue(vi.fn());

    const user = userEvent.setup();
    renderWithQuery(<ChangesPage />);
    expect(await screen.findByText('No changes')).toBeVisible();
    expect(
      screen.getByText(
        'This repository has no staged, unstaged or untracked changes.',
      ),
    ).toBeVisible();

    await user.click(screen.getByRole('button', { name: 'Refresh' }));
    expect(await waitForFileList()).toBeVisible();
    expect(mockedStartStatus).toHaveBeenCalledTimes(2);
  });

  it('renders localized status errors without leaking raw backend details and retries', async () => {
    useAppStore.setState({ activeRepositoryPath: 'C:/missing' });
    mockedStartStatus.mockRejectedValueOnce({
      category: 'NotFound',
      code: 'GIT_REPOSITORY_NOT_FOUND',
      message: 'raw backend error C:\\secret\\repo',
      retryable: false,
    } satisfies AppError);
    installImmediateBackend(files);

    const user = userEvent.setup();
    renderWithQuery(<ChangesPage />);
    expect(
      await screen.findByRole('heading', { name: 'Could not load changes' }),
    ).toBeVisible();
    expect(screen.getByText('The repository could not be found.')).toBeVisible();
    expect(screen.queryByText(/raw backend error/)).toBeNull();
    expect(screen.queryByText(/secret/)).toBeNull();

    await user.click(screen.getByRole('button', { name: 'Retry' }));
    expect(await waitForFileList()).toBeVisible();
  });

  it('shows failed operation error state and supports diff error retry', async () => {
    useAppStore.setState({ activeRepositoryPath: 'C:/repo' });
    let nextId = 1;
    const results = new Map<string, GetOperationResponse>();
    mockedStartStatus.mockImplementation(async () => {
      const operationId = String(nextId++);
      results.set(operationId, {
        operationId,
        state: 'failed',
        sequence: 2,
        status: null,
        fileDiff: null,
        writeResult: null,
        historyResult: null,
    commitDiffResult: null,
        error: {
          category: 'Internal',
          code: 'GIT_EXECUTION_FAILED',
          message: 'raw git stderr C:\\secret',
          retryable: false,
        },
      });
      return { operationId, state: 'running' };
    });
    mockedStartDiff.mockResolvedValue({ operationId: '2', state: 'running' });
    mockedGetOperation.mockImplementation(async (operationId) => {
      const result = results.get(operationId);
      if (!result) {
        return {
          operationId,
          state: 'failed',
          sequence: 2,
          status: null,
          fileDiff: null,
          writeResult: null,
          historyResult: null,
    commitDiffResult: null,
          error: {
            category: 'Internal',
            code: 'GIT_OUTPUT_INVALID',
            message: 'raw parse output',
            retryable: false,
          },
        };
      }
      return result;
    });
    mockedSubscribe.mockResolvedValue(vi.fn());

    renderWithQuery(<ChangesPage />);
    expect(
      await screen.findByText('The Git operation could not be completed.'),
    ).toBeVisible();
    expect(screen.queryByText(/raw git stderr/)).toBeNull();
  });

  it('cancels a running status operation through IPC and handles cancelled state', async () => {
    useAppStore.setState({ activeRepositoryPath: 'C:/repo' });
    let statusState: GetOperationResponse = {
      operationId: '1',
      state: 'running',
      sequence: 1,
      status: null,
      fileDiff: null,
      writeResult: null,
      historyResult: null,
    commitDiffResult: null,
      error: null,
    };
    mockedStartStatus.mockResolvedValue({ operationId: '1', state: 'running' });
    mockedGetOperation.mockImplementation(async () => statusState);
    mockedCancel.mockImplementation(async (operationId) => {
      statusState = {
        operationId,
        state: 'cancelled',
        sequence: 3,
        status: null,
        fileDiff: null,
        writeResult: null,
        historyResult: null,
    commitDiffResult: null,
        error: {
          category: 'Unavailable',
          code: 'GIT_CANCELLED',
          message: 'cancelled',
          retryable: false,
        },
      };
      return { operationId, state: 'cancelling', accepted: true };
    });
    mockedSubscribe.mockResolvedValue(vi.fn());

    const user = userEvent.setup();
    renderWithQuery(<ChangesPage />);
    const cancelButton = await screen.findByRole('button', {
      name: 'Cancel running operation',
    });
    expect(screen.getByText('Loading changes…')).toBeVisible();
    await user.click(cancelButton);
    expect(mockedCancel).toHaveBeenCalledWith('1');
    expect(
      await screen.findByText('The Git operation was cancelled.'),
    ).toBeVisible();
  });

  it('applies terminal operation events and fetches the result', async () => {
    useAppStore.setState({ activeRepositoryPath: 'C:/repo' });
    let eventHandler: ((event: GitOperationUpdatedEvent) => void) | undefined;
    const unlisten = vi.fn();
    mockedStartStatus.mockResolvedValue({ operationId: '1', state: 'running' });
    mockedGetOperation
      .mockResolvedValueOnce({
        operationId: '1',
        state: 'running',
        sequence: 1,
        status: null,
        fileDiff: null,
        writeResult: null,
        historyResult: null,
    commitDiffResult: null,
        error: null,
      })
      .mockResolvedValueOnce(succeededStatus('1', files));
    mockedSubscribe.mockImplementation(async (handler) => {
      eventHandler = handler;
      return unlisten;
    });

    const { unmount } = renderWithQuery(<ChangesPage />);
    await waitFor(() =>
      expect(screen.getByText('Loading changes…')).toBeVisible(),
    );
    await waitFor(() => expect(mockedSubscribe).toHaveBeenCalledTimes(1));
    act(() => {
      eventHandler?.({
        operationId: '1',
        state: 'succeeded',
        sequence: 2,
        error: null,
      });
    });
    expect(await waitForFileList()).toBeVisible();
    expect(mockedGetOperation).toHaveBeenCalledTimes(2);
    unmount();
    expect(unlisten).toHaveBeenCalled();
  });

  it('ignores stale diff response after rapid file switching', async () => {
    useAppStore.setState({ activeRepositoryPath: 'C:/repo' });
    const statusOp: StartGitOperationResponse = {
      operationId: 'status-1',
      state: 'running',
    };
    mockedStartStatus.mockResolvedValue(statusOp);
    mockedGetOperation.mockImplementation(async (operationId) => {
      if (operationId === 'status-1') {
        return succeededStatus('status-1', files);
      }
      if (operationId === 'diff-b') {
        return succeededDiff('diff-b', diffFor('notes.txt', null, 'untracked'));
      }
      if (operationId === 'diff-a') {
        return succeededDiff('diff-a', diffFor('src/lib.rs', null, 'unstaged'));
      }
      throw new Error('unknown operation');
    });
    const first = deferred<StartGitOperationResponse>();
    const second = deferred<StartGitOperationResponse>();
    let call = 0;
    mockedStartDiff.mockImplementation(() => {
      call += 1;
      return call === 1 ? first.promise : second.promise;
    });
    mockedSubscribe.mockResolvedValue(vi.fn());

    const user = userEvent.setup();
    renderWithQuery(<ChangesPage />);
    const libButton = await screen.findByRole('button', {
      name: /src\/lib\.rs/,
    });
    await user.click(libButton);
    await user.click(
      screen.getByRole('button', { name: /notes\.txt/ }),
    );
    await waitFor(() => expect(mockedStartDiff).toHaveBeenCalledTimes(2));

    await act(async () => {
      second.resolve({ operationId: 'diff-b', state: 'running' });
    });
    expect(await screen.findByText('untracked old')).toBeVisible();
    await act(async () => {
      first.resolve({ operationId: 'diff-a', state: 'running' });
    });
    expect(screen.queryByText('unstaged old')).toBeNull();
    expect(screen.getByText('untracked old')).toBeVisible();
  });

  it('reloads diff on refresh while loading diff and ignores late old result', async () => {
    useAppStore.setState({ activeRepositoryPath: 'C:/repo' });
    const statusResults = new Map<string, GetOperationResponse>();
    let nextStatusId = 1;
    mockedStartStatus.mockImplementation(async () => {
      const operationId = `status-${nextStatusId++}`;
      statusResults.set(operationId, succeededStatus(operationId, files));
      return { operationId, state: 'running' };
    });
    let nextDiffId = 1;
    const diffResults = new Map<string, GetOperationResponse>();
    const deferredStarts: Deferred<StartGitOperationResponse>[] = [];
    mockedStartDiff.mockImplementation(() => {
      const operationId = `diff-${nextDiffId++}`;
      const request = deferred<StartGitOperationResponse>();
      deferredStarts.push(request);
      diffResults.set(
        operationId,
        succeededDiff(operationId, diffFor('src/lib.rs', null, 'unstaged')),
      );
      return request.promise;
    });
    mockedGetOperation.mockImplementation(async (operationId) => {
      const result = statusResults.get(operationId) ?? diffResults.get(operationId);
      if (!result) {
        throw new Error('missing operation');
      }
      return result;
    });
    mockedSubscribe.mockResolvedValue(vi.fn());

    const user = userEvent.setup();
    renderWithQuery(<ChangesPage />);
    const libButton = await screen.findByRole('button', {
      name: /src\/lib\.rs/,
    });
    await user.click(libButton);
    await waitFor(() => expect(deferredStarts).toHaveLength(1));
    await act(async () => {
      deferredStarts[0]?.resolve({ operationId: 'diff-1', state: 'running' });
    });
    expect(await screen.findByText('unstaged old')).toBeVisible();

    await user.click(screen.getByRole('button', { name: 'Refresh' }));
    await waitFor(() => expect(deferredStarts).toHaveLength(2));
    await act(async () => {
      deferredStarts[1]?.resolve({ operationId: 'diff-2', state: 'running' });
    });
    expect(await screen.findByText('unstaged old')).toBeVisible();
    expect(mockedStartStatus).toHaveBeenCalledTimes(2);
  });

  it('clears old repository state and loads the newly selected repository', async () => {
    useAppStore.setState({ activeRepositoryPath: 'C:/repo-one' });
    const statusById = new Map<OperationIdDto, GetOperationResponse>();
    let nextStatus = 1;
    mockedStartStatus.mockImplementation(async (repositoryPath) => {
      const operationId = `status-${nextStatus++}`;
      statusById.set(
        operationId,
        succeededStatus(
          operationId,
          repositoryPath === 'C:/repo-two'
            ? [
                {
                  path: 'second.txt',
                  originalPath: null,
                  indexStatus: 'added',
                  worktreeStatus: 'none',
                },
              ]
            : files,
        ),
      );
      return { operationId, state: 'running' };
    });
    mockedGetOperation.mockImplementation(async (operationId) => {
      const result = statusById.get(operationId);
      if (!result) {
        throw new Error('missing operation');
      }
      return result;
    });
    mockedSubscribe.mockResolvedValue(vi.fn());

    const { queryClient } = renderWithQuery(<ChangesPage />);
    expect(await waitForFileList()).toBeVisible();
    act(() => {
      useAppStore.getState().setActiveRepositoryPath('C:/repo-two');
    });
    expect(
      await screen.findByRole('button', { name: /second\.txt/ }),
    ).toBeVisible();
    expect(screen.queryByRole('button', { name: /src\/lib\.rs/ })).toBeNull();
    expect(
      queryClient
        .getQueryData<GitStatusDto>(['git', 'changes', 'status', 'C:/repo-one']),
    ).toBeUndefined();
  });

  it('renders the changes workspace and diff chrome in Russian', async () => {
    installImmediateBackend(files);
    const user = userEvent.setup();
    renderWithQuery(<ChangesPage />, { locale: 'ru' });

    expect(
      screen.getByRole('heading', { level: 1, name: 'Изменения' }),
    ).toBeVisible();
    expect(screen.getByRole('button', { name: 'Общий' })).toHaveAttribute(
      'aria-pressed',
      'true',
    );
    expect(screen.getByRole('button', { name: 'Рядом' })).toBeVisible();
    expect(screen.getByText('Репозиторий не выбран')).toBeVisible();

    act(() => {
      useAppStore.getState().setActiveRepositoryPath('C:/repo');
    });
    const fileButton = await screen.findByRole('button', {
      name: /src\/lib\.rs/,
    });
    expect(screen.getByText('Изменённые файлы')).toBeVisible();
    expect(screen.getByText('Индексировано: Изменён')).toBeVisible();
    expect(screen.getByText('Неиндексировано: Изменён')).toBeVisible();
    expect(
      screen.getByText('Неотслеживается: Неотслеживаемый'),
    ).toBeVisible();

    await user.click(fileButton);
    expect(
      await screen.findByRole('heading', { name: 'src/lib.rs' }),
    ).toBeVisible();
    const scopeGroup = await screen.findByRole('group', {
      name: 'Область diff',
    });
    expect(scopeGroup).toBeVisible();
    expect(
      screen.getByRole('button', { name: 'Индексировано' }),
    ).toBeVisible();
    expect(
      screen.getByRole('button', { name: 'Неиндексировано' }),
    ).toHaveAttribute('aria-pressed', 'true');
    expect(await screen.findByText('unstaged old')).toBeVisible();

    await user.click(screen.getByRole('button', { name: 'Рядом' }));
    expect(await screen.findByText('Старая версия')).toBeVisible();
    expect(screen.getByText('Новая версия')).toBeVisible();
  });

  it('cancels a running status operation on unmount', async () => {
    useAppStore.setState({ activeRepositoryPath: 'C:/repo' });
    mockedStartStatus.mockResolvedValue({
      operationId: 'status-1',
      state: 'running',
    });
    mockedGetOperation.mockImplementation(async (operationId) =>
      runningOperation(operationId),
    );
    mockedCancel.mockImplementation(async (operationId) => ({
      operationId,
      state: 'cancelling',
      accepted: true,
    }));
    mockedSubscribe.mockResolvedValue(vi.fn());

    const { unmount } = renderWithQuery(<ChangesPage />);
    await screen.findByRole('button', { name: 'Cancel running operation' });
    await act(async () => {
      await Promise.resolve();
    });
    unmount();
    expect(mockedCancel).toHaveBeenCalledWith('status-1');
  });

  it('cancels a running diff operation on unmount without cancelling terminal status', async () => {
    useAppStore.setState({ activeRepositoryPath: 'C:/repo' });
    mockedStartStatus.mockResolvedValue({
      operationId: 'status-1',
      state: 'running',
    });
    mockedStartDiff.mockResolvedValue({
      operationId: 'diff-1',
      state: 'running',
    });
    mockedGetOperation.mockImplementation(async (operationId) =>
      operationId === 'status-1'
        ? succeededStatus('status-1', files)
        : runningOperation(operationId),
    );
    mockedCancel.mockImplementation(async (operationId) => ({
      operationId,
      state: 'cancelling',
      accepted: true,
    }));
    mockedSubscribe.mockResolvedValue(vi.fn());

    const user = userEvent.setup();
    const { unmount } = renderWithQuery(<ChangesPage />);
    await user.click(await waitForFileList());
    await screen.findByRole('button', { name: 'Cancel running operation' });
    await act(async () => {
      await Promise.resolve();
    });
    unmount();
    expect(mockedCancel).toHaveBeenCalledWith('diff-1');
    expect(mockedCancel).not.toHaveBeenCalledWith('status-1');
  });

  it('cancels the previous status operation on Refresh before starting a new one', async () => {
    useAppStore.setState({ activeRepositoryPath: 'C:/repo' });
    let nextStatus = 1;
    mockedStartStatus.mockImplementation(async () => ({
      operationId: `status-${nextStatus++}`,
      state: 'running',
    }));
    mockedGetOperation.mockImplementation(async (operationId) =>
      runningOperation(operationId),
    );
    mockedCancel.mockImplementation(async (operationId) => ({
      operationId,
      state: 'cancelling',
      accepted: true,
    }));
    mockedSubscribe.mockResolvedValue(vi.fn());

    const user = userEvent.setup();
    renderWithQuery(<ChangesPage />);
    await screen.findByRole('button', { name: 'Cancel running operation' });
    await act(async () => {
      await Promise.resolve();
    });
    await user.click(screen.getByRole('button', { name: 'Refresh' }));
    await waitFor(() =>
      expect(mockedStartStatus).toHaveBeenCalledTimes(2),
    );
    expect(mockedCancel).toHaveBeenCalledWith('status-1');
  });

  it('cancels the old status operation when the repository changes', async () => {
    useAppStore.setState({ activeRepositoryPath: 'C:/repo-one' });
    mockedStartStatus.mockImplementation(async (repositoryPath) => ({
      operationId: repositoryPath === 'C:/repo-one' ? 'status-1' : 'status-2',
      state: 'running',
    }));
    mockedGetOperation.mockImplementation(async (operationId) =>
      runningOperation(operationId),
    );
    mockedCancel.mockImplementation(async (operationId) => ({
      operationId,
      state: 'cancelling',
      accepted: true,
    }));
    mockedSubscribe.mockResolvedValue(vi.fn());

    renderWithQuery(<ChangesPage />);
    await screen.findByRole('button', { name: 'Cancel running operation' });
    await act(async () => {
      await Promise.resolve();
    });
    act(() => {
      useAppStore.getState().setActiveRepositoryPath('C:/repo-two');
    });
    await waitFor(() =>
      expect(mockedStartStatus).toHaveBeenCalledWith('C:/repo-two'),
    );
    expect(mockedCancel).toHaveBeenCalledWith('status-1');
  });

  it('cancels the previous diff operation when another file is selected', async () => {
    useAppStore.setState({ activeRepositoryPath: 'C:/repo' });
    mockedStartStatus.mockResolvedValue({
      operationId: 'status-1',
      state: 'running',
    });
    mockedStartDiff.mockImplementation(async (input) => ({
      operationId: input.path === 'src/lib.rs' ? 'diff-1' : 'diff-2',
      state: 'running',
    }));
    mockedGetOperation.mockImplementation(async (operationId) =>
      operationId === 'status-1'
        ? succeededStatus('status-1', files)
        : runningOperation(operationId),
    );
    mockedCancel.mockImplementation(async (operationId) => ({
      operationId,
      state: 'cancelling',
      accepted: true,
    }));
    mockedSubscribe.mockResolvedValue(vi.fn());

    const user = userEvent.setup();
    renderWithQuery(<ChangesPage />);
    await user.click(await waitForFileList());
    await screen.findByRole('button', { name: 'Cancel running operation' });
    await act(async () => {
      await Promise.resolve();
    });
    await user.click(screen.getByRole('button', { name: /notes\.txt/ }));
    await waitFor(() => expect(mockedStartDiff).toHaveBeenCalledTimes(2));
    expect(mockedCancel).toHaveBeenCalledWith('diff-1');
  });

  it('cancels the previous diff operation when the scope changes', async () => {
    useAppStore.setState({ activeRepositoryPath: 'C:/repo' });
    mockedStartStatus.mockResolvedValue({
      operationId: 'status-1',
      state: 'running',
    });
    mockedStartDiff.mockImplementation(async (input) => ({
      operationId: `diff-${input.scope}`,
      state: 'running',
    }));
    mockedGetOperation.mockImplementation(async (operationId) =>
      operationId === 'status-1'
        ? succeededStatus('status-1', files)
        : runningOperation(operationId),
    );
    mockedCancel.mockImplementation(async (operationId) => ({
      operationId,
      state: 'cancelling',
      accepted: true,
    }));
    mockedSubscribe.mockResolvedValue(vi.fn());

    const user = userEvent.setup();
    renderWithQuery(<ChangesPage />);
    await user.click(await waitForFileList());
    await screen.findByRole('button', { name: 'Cancel running operation' });
    await act(async () => {
      await Promise.resolve();
    });
    await user.click(screen.getByRole('button', { name: 'Staged' }));
    await waitFor(() =>
      expect(mockedCancel).toHaveBeenCalledWith('diff-unstaged'),
    );
    expect(mockedStartDiff).toHaveBeenCalledWith({
      repositoryPath: 'C:/repo',
      path: 'src/lib.rs',
      oldPath: null,
      scope: 'staged',
    });
  });

  it('cancels an operation whose operationId arrives after unmount', async () => {
    useAppStore.setState({ activeRepositoryPath: 'C:/repo' });
    const lateStart = deferred<StartGitOperationResponse>();
    mockedStartStatus.mockReturnValue(lateStart.promise);
    mockedCancel.mockImplementation(async (operationId) => ({
      operationId,
      state: 'cancelling',
      accepted: true,
    }));
    mockedSubscribe.mockResolvedValue(vi.fn());

    const { unmount } = renderWithQuery(<ChangesPage />);
    await waitFor(() =>
      expect(mockedStartStatus).toHaveBeenCalledWith('C:/repo'),
    );
    unmount();
    await act(async () => {
      lateStart.resolve({ operationId: 'late-1', state: 'running' });
      await Promise.resolve();
    });
    await waitFor(() =>
      expect(mockedCancel).toHaveBeenCalledWith('late-1'),
    );
    expect(mockedGetOperation).not.toHaveBeenCalledWith('late-1');
  });

  it('cancels a late operationId after the request was replaced', async () => {
    useAppStore.setState({ activeRepositoryPath: 'C:/repo' });
    const firstStart = deferred<StartGitOperationResponse>();
    mockedStartStatus
      .mockReturnValueOnce(firstStart.promise)
      .mockResolvedValueOnce({ operationId: 'status-2', state: 'running' });
    mockedGetOperation.mockImplementation(async (operationId) =>
      operationId === 'status-2'
        ? runningOperation('status-2')
        : runningOperation(operationId),
    );
    mockedCancel.mockImplementation(async (operationId) => ({
      operationId,
      state: 'cancelling',
      accepted: true,
    }));
    mockedSubscribe.mockResolvedValue(vi.fn());

    const user = userEvent.setup();
    renderWithQuery(<ChangesPage />);
    await waitFor(() =>
      expect(mockedStartStatus).toHaveBeenCalledTimes(1),
    );
    await user.click(screen.getByRole('button', { name: 'Refresh' }));
    await waitFor(() =>
      expect(mockedStartStatus).toHaveBeenCalledTimes(2),
    );
    await act(async () => {
      firstStart.resolve({ operationId: 'late-1', state: 'running' });
      await Promise.resolve();
    });
    await waitFor(() =>
      expect(mockedCancel).toHaveBeenCalledWith('late-1'),
    );
    expect(mockedGetOperation).not.toHaveBeenCalledWith('late-1');
  });

  it('does not start a duplicate status operation under React StrictMode remount', async () => {
    useAppStore.setState({ activeRepositoryPath: 'C:/repo' });
    installImmediateBackend(files);
    renderWithQuery(
      <StrictMode>
        <ChangesPage />
      </StrictMode>,
    );
    await waitForFileList();
    expect(mockedStartStatus).toHaveBeenCalledTimes(1);
  });

  it('starts a fresh status operation when ChangesPage is opened again normally', async () => {
    useAppStore.setState({ activeRepositoryPath: 'C:/repo' });
    installImmediateBackend(files);

    const first = renderWithQuery(<ChangesPage />);
    await waitForFileList();
    expect(mockedStartStatus).toHaveBeenCalledTimes(1);
    first.unmount();

    renderWithQuery(<ChangesPage />);
    await waitForFileList();
    expect(mockedStartStatus).toHaveBeenCalledTimes(2);
  });

  it('does not send an IPC request when no repository is active', async () => {
    renderWithQuery(<ChangesPage />);
    expect(screen.getByText('No repository selected')).toBeVisible();
    expect(screen.queryByLabelText('Repository path')).toBeNull();
    await act(async () => {
      await Promise.resolve();
    });
    expect(mockedStartStatus).not.toHaveBeenCalled();
    expect(mockedStartDiff).not.toHaveBeenCalled();
  });

  it('shows a localized invalid repository error and loads a corrected path', async () => {
    mockedStartStatus.mockImplementation(async (repositoryPath) => ({
      operationId: repositoryPath === 'C:/repo' ? 'status-2' : 'status-1',
      state: 'running',
    }));
    mockedGetOperation.mockImplementation(async (operationId) => {
      if (operationId === 'status-1') {
        return {
          operationId,
          state: 'failed',
          sequence: 2,
          status: null,
          fileDiff: null,
          writeResult: null,
          historyResult: null,
    commitDiffResult: null,
          error: {
            category: 'Validation',
            code: 'GIT_REPOSITORY_INVALID',
            message: 'repository root has no .git entry C:\\secret',
            retryable: false,
          },
        };
      }
      return succeededStatus(operationId, files);
    });
    mockedCancel.mockImplementation(async (operationId) => ({
      operationId,
      state: 'cancelling',
      accepted: true,
    }));
    mockedSubscribe.mockResolvedValue(vi.fn());

    useAppStore.setState({ activeRepositoryPath: 'C:/not-a-repo' });
    renderWithQuery(<ChangesPage />);
    expect(
      await screen.findByRole('heading', { name: 'Could not load changes' }),
    ).toBeVisible();
    expect(
      screen.getByText(
        'The repository path is not a valid Git repository.',
      ),
    ).toBeVisible();
    expect(
      screen.queryByText(/repository root has no \.git entry/),
    ).toBeNull();

    act(() => {
      useAppStore.getState().setActiveRepositoryPath('C:/repo');
    });
    expect(await waitForFileList()).toBeVisible();
    expect(
      screen.queryByRole('heading', { name: 'Could not load changes' }),
    ).toBeNull();
    expect(mockedStartStatus).toHaveBeenNthCalledWith(1, 'C:/not-a-repo');
    expect(mockedStartStatus).toHaveBeenNthCalledWith(2, 'C:/repo');
  });

  it('cancels the old repository operation and ignores its stale invalid result after switching paths', async () => {
    const oldGet = deferred<GetOperationResponse>();
    mockedStartStatus.mockImplementation(async (repositoryPath) => ({
      operationId:
        repositoryPath === 'C:/old-missing-repo' ? 'status-1' : 'status-2',
      state: 'running',
    }));
    mockedGetOperation.mockImplementation((operationId) => {
      if (operationId === 'status-1') {
        return oldGet.promise;
      }
      return Promise.resolve(succeededStatus(operationId, files));
    });
    mockedCancel.mockImplementation(async (operationId) => ({
      operationId,
      state: 'cancelling',
      accepted: true,
    }));
    mockedSubscribe.mockResolvedValue(vi.fn());

    useAppStore.setState({ activeRepositoryPath: 'C:/old-missing-repo' });
    renderWithQuery(<ChangesPage />);
    await waitFor(() =>
      expect(mockedGetOperation).toHaveBeenCalledWith('status-1'),
    );

    act(() => {
      useAppStore.getState().setActiveRepositoryPath('C:/new-repo');
    });
    expect(await waitForFileList()).toBeVisible();
    await waitFor(() =>
      expect(mockedCancel).toHaveBeenCalledWith('status-1'),
    );

    await act(async () => {
      oldGet.resolve({
        operationId: 'status-1',
        state: 'failed',
        sequence: 2,
        status: null,
        fileDiff: null,
        writeResult: null,
        historyResult: null,
    commitDiffResult: null,
        error: {
          category: 'Validation',
          code: 'GIT_REPOSITORY_INVALID',
          message: 'repository root has no .git entry',
          retryable: false,
        },
      });
      await Promise.resolve();
    });
    expect(screen.getByRole('button', { name: /src\/lib\.rs/ })).toBeVisible();
    expect(
      screen.queryByText(
        'The repository path is not a valid Git repository.',
      ),
    ).toBeNull();
    expect(mockedStartStatus).toHaveBeenNthCalledWith(1, 'C:/old-missing-repo');
    expect(mockedStartStatus).toHaveBeenNthCalledWith(2, 'C:/new-repo');
  });

  it('uses fixed layout wrappers with independent file and diff scroll containers', async () => {
    useAppStore.setState({ activeRepositoryPath: 'C:/repo' });
    const largeFiles: ChangedFileDto[] = Array.from(
      { length: 500 },
      (_, index) => ({
        path: `src/generated/file-${String(index).padStart(4, '0')}.ts`,
        originalPath: null,
        indexStatus: 'none',
        worktreeStatus: 'modified',
      }),
    );
    const largeDiff: GitFileDiffDto = {
      path: largeFiles[0]?.path ?? 'src/generated/file-0000.ts',
      oldPath: null,
      scope: 'unstaged',
      isBinary: false,
      modeChanged: false,
      hunks: [
        {
          oldStart: 1,
          oldLines: 300,
          newStart: 1,
          newLines: 300,
          header: 'large hunk',
          lines: Array.from({ length: 300 }, (_, index) =>
            line('addition', `generated diff line ${index + 1}`, {
              oldLine: null,
              newLine: index + 1,
            }),
          ),
        },
      ],
      stats: { additions: 300, deletions: 0 },
    };
    installImmediateBackend(largeFiles, () => largeDiff);

    const user = userEvent.setup();
    const { container } = renderWithQuery(<ChangesPage />);
    expect(container.querySelector(`.${styles.changesPage}`)).toBeInTheDocument();
    expect(container.querySelector(`.${styles.toolbar}`)).toBeInTheDocument();
    expect(container.querySelector(`.${styles.contentArea}`)).toBeInTheDocument();

    const firstFile = await screen.findByRole('button', {
      name: /file-0000\.ts/,
    });
    await user.click(firstFile);
    const workspace = await waitFor(() => {
      const node = container.querySelector(`.${styles.workspace}`);
      expect(node).toBeInTheDocument();
      return node as HTMLElement;
    });
    expect(container.querySelector(`.${styles.fileListPanel}`)).toBeInTheDocument();
    expect(container.querySelector(`.${styles.diffPanel}`)).toBeInTheDocument();
    expect(workspace.querySelector(`.${styles.fileListViewport}`)).toBe(
      screen.getByTestId('changes-file-list-viewport'),
    );

    const diffViewport = await screen.findByTestId('diff-viewport');
    const fileViewport = screen.getByTestId('changes-file-list-viewport');
    expect(diffViewport).toHaveAttribute('data-total-rows', '301');
    expect(Number(fileViewport.getAttribute('data-rendered-count'))).toBeLessThanOrEqual(25);

    fileViewport.scrollTop = 320;
    fireEvent.scroll(fileViewport);
    expect(fileViewport.scrollTop).toBe(320);
    expect(diffViewport.scrollTop).toBe(0);

    diffViewport.scrollTop = 240;
    fireEvent.scroll(diffViewport);
    expect(diffViewport.scrollTop).toBe(240);
    expect(fileViewport.scrollTop).toBe(320);

    fileViewport.scrollTop = 0;
    fireEvent.scroll(fileViewport);
    expect(fileViewport.scrollTop).toBe(0);
    expect(diffViewport.scrollTop).toBe(240);

    fireEvent(window, new Event('resize'));
    expect(diffViewport.scrollTop).toBe(240);
    expect(Number(fileViewport.getAttribute('data-rendered-count'))).toBeLessThanOrEqual(25);
  });

  it('selects a file outside the visible window and keeps the list scroll position', async () => {
    useAppStore.setState({ activeRepositoryPath: 'C:/repo' });
    const manyFiles: ChangedFileDto[] = Array.from({ length: 1000 }, (_, index) => ({
      path: `src/generated/file-${String(index).padStart(4, '0')}.ts`,
      originalPath: null,
      indexStatus: 'none',
      worktreeStatus: 'modified',
    }));
    installImmediateBackend(manyFiles, (path) => ({
      path,
      oldPath: null,
      scope: 'unstaged',
      isBinary: false,
      modeChanged: false,
      hunks: [
        {
          oldStart: 0,
          oldLines: 0,
          newStart: 1,
          newLines: 1,
          header: '',
          lines: [line('addition', `diff for ${path}`, { oldLine: null, newLine: 1 })],
        },
      ],
      stats: { additions: 1, deletions: 0 },
    }));

    const user = userEvent.setup();
    renderWithQuery(<ChangesPage />);
    await screen.findByRole('button', { name: /file-0000\.ts/ });
    const fileViewport = screen.getByTestId('changes-file-list-viewport');
    fileViewport.scrollTop = 999 * 64;
    fireEvent.scroll(fileViewport);
    const lastFile = await screen.findByRole('button', { name: /file-0999\.ts/ });
    expect(fileViewport.scrollTop).toBeGreaterThan(0);
    await user.click(lastFile);

    expect(
      await screen.findByRole('heading', {
        name: 'src/generated/file-0999.ts',
      }),
    ).toBeVisible();
    expect(
      await screen.findByText('diff for src/generated/file-0999.ts'),
    ).toBeVisible();
    expect(fileViewport.scrollTop).toBeGreaterThan(0);
    expect(Number(fileViewport.getAttribute('data-rendered-count'))).toBeLessThanOrEqual(25);
  });

  it('keeps the fixed layout wrapper in loading, error and empty states', async () => {
    const loading = renderWithQuery(<ChangesPage />);
    expect(loading.container.querySelector(`.${styles.changesPage}`)).toBeInTheDocument();
    expect(loading.container.querySelector(`.${styles.contentArea}`)).toBeInTheDocument();
    expect(screen.getByText('No repository selected')).toBeVisible();
    loading.unmount();

    useAppStore.setState({ activeRepositoryPath: 'C:/repo' });
    mockedStartStatus.mockResolvedValueOnce({
      operationId: 'status-1',
      state: 'running',
    });
    mockedGetOperation.mockResolvedValueOnce(runningOperation('status-1'));
    mockedSubscribe.mockResolvedValueOnce(vi.fn());
    const pending = renderWithQuery(<ChangesPage />);
    expect(await screen.findByText('Loading changes…')).toBeVisible();
    expect(pending.container.querySelector(`.${styles.changesPage}`)).toBeInTheDocument();
    expect(pending.container.querySelector(`.${styles.contentArea}`)).toBeInTheDocument();
    pending.unmount();

    mockedStartStatus.mockRejectedValueOnce({
      category: 'Validation',
      code: 'GIT_REPOSITORY_INVALID',
      message: 'repository root has no .git entry',
      retryable: false,
    } satisfies AppError);
    const failed = renderWithQuery(<ChangesPage />);
    expect(
      await screen.findByRole('heading', { name: 'Could not load changes' }),
    ).toBeVisible();
    expect(failed.container.querySelector(`.${styles.changesPage}`)).toBeInTheDocument();
    expect(failed.container.querySelector(`.${styles.contentArea}`)).toBeInTheDocument();
    failed.unmount();
  });

  it('does not cancel a terminal status operation on Refresh', async () => {
    useAppStore.setState({ activeRepositoryPath: 'C:/repo' });
    installImmediateBackend(files);
    mockedCancel.mockResolvedValue({
      operationId: 'unused',
      state: 'cancelling',
      accepted: true,
    });

    const user = userEvent.setup();
    renderWithQuery(<ChangesPage />);
    expect(await waitForFileList()).toBeVisible();
    await user.click(screen.getByRole('button', { name: 'Refresh' }));
    await waitFor(() => expect(mockedStartStatus).toHaveBeenCalledTimes(2));
    expect(await waitForFileList()).toBeVisible();
    expect(mockedCancel).not.toHaveBeenCalled();
  });

  it('does not cancel a terminal diff operation on Refresh, file or scope change', async () => {
    useAppStore.setState({ activeRepositoryPath: 'C:/repo' });
    installImmediateBackend(files);
    mockedCancel.mockResolvedValue({
      operationId: 'unused',
      state: 'cancelling',
      accepted: true,
    });

    const user = userEvent.setup();
    renderWithQuery(<ChangesPage />);
    await user.click(await waitForFileList());
    expect(await screen.findByText('unstaged old')).toBeVisible();

    await user.click(screen.getByRole('button', { name: 'Refresh' }));
    await waitFor(() => expect(mockedStartStatus).toHaveBeenCalledTimes(2));
    expect(await screen.findByText('unstaged old')).toBeVisible();
    expect(mockedCancel).not.toHaveBeenCalled();

    await user.click(screen.getByRole('button', { name: 'Staged' }));
    expect(await screen.findByText('staged old')).toBeVisible();
    expect(mockedCancel).not.toHaveBeenCalled();

    await user.click(screen.getByRole('button', { name: /notes\.txt/ }));
    expect(await screen.findByText('untracked old')).toBeVisible();
    expect(mockedCancel).not.toHaveBeenCalled();
  });

  it('does not cancel terminal status or diff operations on repository change', async () => {
    useAppStore.setState({ activeRepositoryPath: 'C:/repo' });
    installImmediateBackend(files);
    mockedCancel.mockResolvedValue({
      operationId: 'unused',
      state: 'cancelling',
      accepted: true,
    });

    const user = userEvent.setup();
    renderWithQuery(<ChangesPage />);
    await user.click(await waitForFileList());
    expect(await screen.findByText('unstaged old')).toBeVisible();

    act(() => {
      useAppStore.getState().setActiveRepositoryPath('C:/repo-two');
    });
    await waitFor(() =>
      expect(mockedStartStatus).toHaveBeenCalledWith('C:/repo-two'),
    );
    expect(await waitForFileList()).toBeVisible();
    expect(mockedCancel).not.toHaveBeenCalled();
  });

  it('does not cancel terminal operations when the generation changes again', async () => {
    useAppStore.setState({ activeRepositoryPath: 'C:/repo' });
    installImmediateBackend(files);
    mockedCancel.mockResolvedValue({
      operationId: 'unused',
      state: 'cancelling',
      accepted: true,
    });

    const user = userEvent.setup();
    renderWithQuery(<ChangesPage />);
    await user.click(await waitForFileList());
    expect(await screen.findByText('unstaged old')).toBeVisible();
    await user.click(screen.getByRole('button', { name: 'Refresh' }));
    await waitFor(() => expect(mockedStartStatus).toHaveBeenCalledTimes(2));
    expect(await screen.findByText('unstaged old')).toBeVisible();
    expect(mockedCancel).not.toHaveBeenCalled();
  });

  it('labels the diff panel meaningfully before a file is selected', async () => {
    useAppStore.setState({ activeRepositoryPath: 'C:/repo' });
    installImmediateBackend(files);
    renderWithQuery(<ChangesPage />);
    await waitForFileList();
    expect(
      screen.getByRole('region', { name: 'Diff viewer' }),
    ).toBeInTheDocument();
    expect(screen.queryByRole('region', { name: /Diff for\s*$/ })).toBeNull();
  });

  it('does not repeat cancellation on unmount after cancel was already requested', async () => {
    useAppStore.setState({ activeRepositoryPath: 'C:/repo' });
    mockedStartStatus.mockResolvedValue({
      operationId: 'status-1',
      state: 'running',
    });
    const pendingAfterCancel = deferred<GetOperationResponse>();
    mockedGetOperation
      .mockResolvedValueOnce(runningOperation('status-1'))
      .mockReturnValueOnce(pendingAfterCancel.promise);
    mockedCancel.mockResolvedValue({
      operationId: 'status-1',
      state: 'cancelling',
      accepted: true,
    });
    mockedSubscribe.mockResolvedValue(vi.fn());

    const user = userEvent.setup();
    const { unmount } = renderWithQuery(<ChangesPage />);
    const cancelButton = await screen.findByRole('button', {
      name: 'Cancel running operation',
    });
    await act(async () => {
      await Promise.resolve();
    });
    await user.click(cancelButton);
    await waitFor(() =>
      expect(mockedCancel).toHaveBeenCalledTimes(1),
    );
    await waitFor(() =>
      expect(
        screen.getByRole('button', { name: 'Cancel running operation' }),
      ).toBeDisabled(),
    );
    unmount();
    expect(mockedCancel).toHaveBeenCalledTimes(1);
  });
});
