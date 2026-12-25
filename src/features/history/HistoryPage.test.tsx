import { StrictMode } from 'react';
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('../../services/ipc/historyService', () => ({
  startGitHistory: vi.fn(),
  startGitCommitDiff: vi.fn(),
}));
vi.mock('../../services/ipc/changesService', () => ({
  getGitOperation: vi.fn(),
  cancelGitOperation: vi.fn(),
}));
vi.mock('../../services/events/gitOperationEvents', () => ({
  subscribeGitOperationUpdated: vi.fn(),
}));
vi.mock('../../services/ipc/diagnosticsService', () => ({
  reportDiagnostic: vi.fn().mockResolvedValue(undefined),
}));

import { cancelGitOperation, getGitOperation } from '../../services/ipc/changesService';
import { subscribeGitOperationUpdated } from '../../services/events/gitOperationEvents';
import {
  startGitCommitDiff,
  startGitHistory,
  type StartGitHistoryInput,
} from '../../services/ipc/historyService';
import { queryKeys } from '../../hooks/queryKeys';
import { useAppStore } from '../../stores/appStore';
import { renderWithQuery, resetUiStore } from '../../test/testUtils';
import type {
  AppError,
  GetOperationResponse,
  GitOperationUpdatedEvent,
  HistoryCommitDto,
  HistoryPageDto,
  HistoryRefDto,
} from '../../types/ipc';
import { HistoryPage } from './HistoryPage';

const mockedStart = vi.mocked(startGitHistory);
const mockedStartDiff = vi.mocked(startGitCommitDiff);
const mockedGetOperation = vi.mocked(getGitOperation);
const mockedCancel = vi.mocked(cancelGitOperation);
const mockedSubscribe = vi.mocked(subscribeGitOperationUpdated);

const oid = (value: number) => value.toString(16).padStart(40, '0');

function commit(
  value: number,
  parents: number[],
  subject: string,
  overrides: Partial<HistoryCommitDto> = {},
): HistoryCommitDto {
  return {
    oid: oid(value),
    parents: parents.map(oid),
    authorName: 'Alice',
    authorEmail: 'alice@example.com',
    authorTimestamp: 1700000000 + value,
    committerName: 'Bob',
    committerEmail: 'bob@example.com',
    committerTimestamp: 1700001000 + value,
    subject,
    body: '',
    ...overrides,
  };
}

const c1 = commit(1, [], 'Initial commit');
const c2 = commit(2, [1], 'Add history UI');
const c3 = commit(3, [2], 'Merge feature');

const refs: HistoryRefDto[] = [
  {
    fullName: 'refs/heads/feature',
    shortName: 'feature',
    kind: 'branch',
    targetOid: c2.oid,
  },
  {
    fullName: 'refs/heads/main',
    shortName: 'main',
    kind: 'branch',
    targetOid: c3.oid,
  },
  {
    fullName: 'refs/tags/v1',
    shortName: 'v1',
    kind: 'tag',
    targetOid: c1.oid,
  },
];

const snapshotId = 'a'.repeat(64);
const cursor = 'b'.repeat(64);

function page(overrides: Partial<HistoryPageDto> = {}): HistoryPageDto {
  return {
    snapshotId,
    filter: { kind: 'head', name: null },
    headOid: c3.oid,
    headBranch: 'main',
    refs,
    commits: [c3, c2, c1],
    nextCursor: null,
    hasMore: false,
    reachedLimit: false,
    ...overrides,
  };
}

type BackendOutcome = HistoryPageDto | { error: AppError };

function installBackend(
  factory: (input: StartGitHistoryInput, call: number) => BackendOutcome,
) {
  const calls: StartGitHistoryInput[] = [];
  const responses = new Map<string, GetOperationResponse>();
  let nextId = 1;
  mockedStart.mockImplementation(async (input) => {
    calls.push(input);
    const operationId = String(nextId++);
    const outcome = factory(input, calls.length);
    if ('error' in outcome) {
      responses.set(operationId, {
        operationId,
        state: 'failed',
        sequence: 2,
        status: null,
        fileDiff: null,
        writeResult: null,
        historyResult: null,
        commitDiffResult: null,
        error: outcome.error,
      });
    } else {
      const responsePage = {
        ...outcome,
        filter: input.filter ?? outcome.filter,
      };
      responses.set(operationId, {
        operationId,
        state: 'succeeded',
        sequence: 2,
        status: null,
        fileDiff: null,
        writeResult: null,
        historyResult: responsePage,
        commitDiffResult: null,
        error: null,
      });
    }
    return { operationId, state: 'running' };
  });
  mockedGetOperation.mockImplementation(async (operationId) => {
    const response = responses.get(operationId);
    if (!response) {
      throw new Error(`Missing operation ${operationId}`);
    }
    return response;
  });
  mockedCancel.mockImplementation(async (operationId) => ({
    operationId,
    state: 'cancelling',
    accepted: true,
  }));
  mockedSubscribe.mockResolvedValue(vi.fn());
  return { calls, responses };
}

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((resolver, rejecter) => {
    resolve = resolver;
    reject = rejecter;
  });
  return { promise, resolve, reject };
}

function historyPageForRow(subject: string): HTMLElement {
  const row = screen
    .getAllByTestId('history-commit-row')
    .find((element) => element.textContent?.includes(subject));
  if (!row) {
    throw new Error(`Row not found: ${subject}`);
  }
  return row;
}

describe('HistoryPage', () => {
  beforeEach(() => {
    resetUiStore();
    useAppStore.setState({ activeRepositoryPath: 'C:/repo' });
    mockedStart.mockReset();
    mockedStartDiff.mockReset();
    mockedStartDiff.mockImplementation(
      () => new Promise(() => undefined),
    );
    mockedGetOperation.mockReset();
    mockedCancel.mockReset();
    mockedSubscribe.mockReset();
  });

  it('shows no-repository state without sending any history IPC', () => {
    useAppStore.setState({ activeRepositoryPath: '' });
    renderWithQuery(<HistoryPage />);

    expect(screen.getByRole('heading', { name: 'History' })).toBeVisible();
    expect(
      screen.getByRole('heading', { name: 'No repository selected' }),
    ).toBeVisible();
    expect(screen.getByRole('button', { name: 'HEAD' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Refresh' })).toBeDisabled();
    expect(mockedStart).not.toHaveBeenCalled();
    expect(mockedGetOperation).not.toHaveBeenCalled();
  });

  it('loads the default HEAD snapshot and renders graph rows, metadata and commit details', async () => {
    const backend = installBackend(() => page());
    const user = userEvent.setup();
    renderWithQuery(<HistoryPage />);

    expect(await screen.findByText('Merge feature')).toBeVisible();
    expect(backend.calls).toEqual([
      {
        repositoryPath: 'C:/repo',
        filter: { kind: 'head', name: null },
        pageSize: null,
        snapshotId: null,
        cursor: null,
        search: null,
        path: null,
      },
    ]);

    const rows = screen.getAllByTestId('history-commit-row');
    expect(rows.map((row) => row.getAttribute('data-oid'))).toEqual([
      c3.oid,
      c2.oid,
      c1.oid,
    ]);
    const graphCells = screen.getAllByTestId('history-graph-cell');
    expect(graphCells).toHaveLength(3);
    expect(graphCells[0]).toHaveAttribute('data-lanes', '1');
    expect(rows[0]).toHaveTextContent('HEAD');
    expect(rows[0]).toHaveTextContent('Branch: main');
    expect(rows[2]).toHaveTextContent('Tag: v1');
    expect(screen.getByText('3 loaded')).toBeVisible();

    expect(screen.getByText('Select a commit')).toBeVisible();
    await user.click(historyPageForRow('Merge feature'));
    const details = screen.getByRole('complementary', {
      name: 'Commit details',
    });
    expect(within(details).getByTestId('history-details-oid')).toHaveTextContent(
      c3.oid,
    );
    expect(within(details).getByText(c2.oid)).toBeVisible();
    expect(within(details).getAllByText('Merge feature').length).toBeGreaterThan(0);
    expect(within(details).getByText(/Alice/)).toBeVisible();
    expect(within(details).getByText(/alice@example\.com/)).toBeVisible();
    expect(within(details).getByText(/Bob/)).toBeVisible();
    expect(within(details).getByText('Branch: main')).toBeVisible();
  });

  it('renders commit body and bounded read-only commit diff for the selected commit', async () => {
    const backend = installBackend(() =>
      page({
        commits: [
          {
            ...c3,
            body: 'Detailed body line',
          },
          c2,
          c1,
        ],
      }),
    );
    const diffResponse: GetOperationResponse = {
      operationId: '900',
      state: 'succeeded',
      sequence: 2,
      status: null,
      fileDiff: null,
      writeResult: null,
      historyResult: null,
      commitDiffResult: {
        snapshotId,
        commitOid: c3.oid,
        parentOid: c2.oid,
        files: [
          {
            path: 'src/a.txt',
            oldPath: null,
            isBinary: false,
            modeChanged: false,
            hunks: [
              {
                oldStart: 0,
                oldLines: 0,
                newStart: 1,
                newLines: 1,
                header: '@@ -0,0 +1 @@',
                lines: [
                  {
                    kind: 'addition',
                    oldLine: null,
                    newLine: 1,
                    content: 'hello',
                    noNewline: false,
                  },
                ],
              },
            ],
            stats: { additions: 1, deletions: 0 },
          },
        ],
      },
      error: null,
    };
    backend.responses.set('900', diffResponse);
    mockedStartDiff.mockResolvedValue({ operationId: '900', state: 'running' });
    const user = userEvent.setup();
    renderWithQuery(<HistoryPage />);
    await screen.findByText('Merge feature');

    await user.click(historyPageForRow('Merge feature'));
    expect(mockedStartDiff).toHaveBeenCalledWith({
      repositoryPath: 'C:/repo',
      snapshotId,
      commitOid: c3.oid,
    });
    expect(await screen.findByText('Detailed body line')).toBeVisible();
    expect(await screen.findByText('Commit diff')).toBeVisible();
    expect(await screen.findByText('src/a.txt')).toBeVisible();
    expect(await screen.findByText(/\+hello/)).toBeVisible();
  });

  it('submits bounded search and path filters through the typed history request', async () => {
    const backend = installBackend(() => page());
    const user = userEvent.setup();
    renderWithQuery(<HistoryPage />);
    await screen.findByText('Merge feature');

    await user.type(screen.getByLabelText('Search history'), 'merge');
    await user.click(screen.getByRole('button', { name: 'Search' }));
    await waitFor(() => expect(backend.calls).toHaveLength(2));
    expect(backend.calls[1]).toMatchObject({
      repositoryPath: 'C:/repo',
      search: 'merge',
      path: null,
      snapshotId: null,
      cursor: null,
    });
    await screen.findByText('Merge feature');

    await user.type(screen.getByLabelText('History path'), 'src/a.txt');
    await user.click(screen.getByRole('button', { name: 'Filter path' }));
    await waitFor(() => expect(backend.calls).toHaveLength(3));
    expect(backend.calls[2]).toMatchObject({
      repositoryPath: 'C:/repo',
      search: 'merge',
      path: 'src/a.txt',
      snapshotId: null,
      cursor: null,
    });
    await screen.findByText('Merge feature');
  });

  it('switches between HEAD, all local refs, branch and tag filters without passing revisions for commits', async () => {
    const backend = installBackend((input) => page({ filter: input.filter ?? page().filter }));
    const user = userEvent.setup();
    renderWithQuery(<HistoryPage />);
    await screen.findByText('Merge feature');

    await user.click(screen.getByRole('button', { name: 'All local refs' }));
    await waitFor(() => expect(backend.calls).toHaveLength(2));
    expect(backend.calls[1]).toMatchObject({
      repositoryPath: 'C:/repo',
      filter: { kind: 'allLocalRefs', name: null },
      pageSize: null,
      snapshotId: null,
      cursor: null,
      search: null,
      path: null,
    });
    await screen.findByText('Merge feature');

    await user.click(screen.getByRole('button', { name: 'Branches' }));
    await waitFor(() => expect(backend.calls).toHaveLength(3));
    expect(backend.calls[2]).toMatchObject({
      filter: { kind: 'branch', name: 'feature' },
      snapshotId: null,
      cursor: null,
      search: null,
      path: null,
    });
    const branchSelect = await screen.findByLabelText('Local branch');
    expect(branchSelect).toHaveValue('feature');

    await user.selectOptions(branchSelect, 'main');
    await waitFor(() => expect(backend.calls).toHaveLength(4));
    expect(backend.calls[3]).toMatchObject({
      filter: { kind: 'branch', name: 'main' },
    });

    await user.click(screen.getByRole('button', { name: 'Tags' }));
    await waitFor(() => expect(backend.calls).toHaveLength(5));
    expect(backend.calls[4]).toMatchObject({
      filter: { kind: 'tag', name: 'v1' },
    });
    expect(await screen.findByLabelText('Local tag')).toHaveValue('v1');
  });

  it('loads the next page only with the backend snapshot id and single-use cursor', async () => {
    const first = page({
      commits: [c3, c2],
      nextCursor: cursor,
      hasMore: true,
    });
    const second = page({ commits: [c1], nextCursor: null, hasMore: false });
    const backend = installBackend((_input, call) => (call === 1 ? first : second));
    const user = userEvent.setup();
    const { queryClient } = renderWithQuery(<HistoryPage />);
    await screen.findByText('Add history UI');
    expect(screen.getByText('2 loaded')).toBeVisible();

    await user.click(screen.getByRole('button', { name: 'Load more' }));
    expect(await screen.findByText('Initial commit')).toBeVisible();
    expect(backend.calls).toHaveLength(2);
    expect(backend.calls[1]).toEqual({
      repositoryPath: 'C:/repo',
      filter: { kind: 'head', name: null },
      pageSize: null,
      snapshotId,
      cursor,
      search: null,
      path: null,
    });
    expect(screen.getAllByTestId('history-commit-row')).toHaveLength(3);
    expect(screen.getByText('3 loaded')).toBeVisible();
    expect(
      screen.queryByRole('button', { name: 'Load more' }),
    ).toBeNull();

    const cached = queryClient.getQueryData<HistoryPageDto>(
      queryKeys.historyLatest('C:/repo', 'head:'),
    );
    expect(cached?.commits.map((entry) => entry.oid)).toEqual([
      c3.oid,
      c2.oid,
      c1.oid,
    ]);
  });

  it('shows the loaded commit limit notice and does not offer more pages', async () => {
    installBackend(() =>
      page({
        commits: [c3],
        nextCursor: null,
        hasMore: false,
        reachedLimit: true,
      }),
    );
    renderWithQuery(<HistoryPage />);
    expect(await screen.findByText(/2000/)).toBeVisible();
    expect(screen.queryByRole('button', { name: 'Load more' })).toBeNull();
  });

  it('shows a localized initial error and retries only after explicit action', async () => {
    mockedSubscribe.mockResolvedValue(vi.fn());
    mockedStart.mockRejectedValueOnce({
      category: 'Conflict',
      code: 'HISTORY_SNAPSHOT_STALE',
      message: 'refs changed',
      retryable: true,
    } satisfies AppError);
    const backend = installBackend(() => page());
    const user = userEvent.setup();
    renderWithQuery(<HistoryPage />);

    expect(
      await screen.findByText(
        'Repository refs changed while reading history. Refresh the list.',
      ),
    ).toBeVisible();
    expect(
      screen.getByText('Error code: HISTORY_SNAPSHOT_STALE'),
    ).toBeVisible();
    expect(screen.queryByText('refs changed')).toBeNull();
    expect(mockedStart).toHaveBeenCalledTimes(1);
    expect(backend.calls).toHaveLength(0);

    await user.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText('Merge feature')).toBeVisible();
    expect(mockedStart).toHaveBeenCalledTimes(2);
    expect(backend.calls).toHaveLength(1);
    expect(backend.calls[0]).toEqual({
      repositoryPath: 'C:/repo',
      filter: { kind: 'head', name: null },
      pageSize: null,
      snapshotId: null,
      cursor: null,
      search: null,
      path: null,
    });
  });

  it('surfaces an expired snapshot on load-more and requires an explicit refresh', async () => {
    const first = page({
      commits: [c3, c2],
      nextCursor: cursor,
      hasMore: true,
    });
    const backend = installBackend((_input, call) =>
      call === 1
        ? first
        : call === 2
          ? {
              error: {
                category: 'Unavailable',
                code: 'HISTORY_SNAPSHOT_EXPIRED',
                message: 'expired',
                retryable: true,
              },
            }
          : first,
    );
    const user = userEvent.setup();
    const { queryClient } = renderWithQuery(<HistoryPage />);
    await screen.findByText('Add history UI');

    await user.click(screen.getByRole('button', { name: 'Load more' }));
    const alert = await screen.findByRole('alert');
    expect(
      within(alert).getByText(
        'The history snapshot expired. Refresh the list to continue.',
      ),
    ).toBeVisible();
    expect(screen.getAllByTestId('history-commit-row')).toHaveLength(2);
    expect(screen.queryByRole('button', { name: 'Load more' })).toBeNull();
    expect(backend.calls).toHaveLength(2);

    await user.click(within(alert).getByRole('button', { name: 'Refresh' }));
    await waitFor(() => expect(backend.calls).toHaveLength(3));
    expect(backend.calls[2]).toEqual({
      repositoryPath: 'C:/repo',
      filter: { kind: 'head', name: null },
      pageSize: null,
      snapshotId: null,
      cursor: null,
      search: null,
      path: null,
    });
    await screen.findByText('Add history UI');
    expect(
      queryClient.getQueryData<HistoryPageDto>(
        queryKeys.historyLatest('C:/repo', 'head:'),
      )?.snapshotId,
    ).toBe(snapshotId);
  });

  it('virtualizes large commit lists while preserving total row count', async () => {
    const many: HistoryCommitDto[] = [];
    for (let value = 70; value >= 1; value -= 1) {
      many.push(
        commit(
          value,
          value > 1 ? [value - 1] : [],
          `Commit ${value}`,
        ),
      );
    }
    installBackend(() =>
      page({
        commits: many,
        headOid: oid(70),
        refs: [],
        headBranch: 'main',
      }),
    );
    renderWithQuery(<HistoryPage />);
    expect(await screen.findByText('Commit 70')).toBeVisible();
    const viewport = screen.getByTestId('history-commit-viewport');
    expect(viewport).toHaveAttribute('data-total-rows', '70');
    const rendered = Number(viewport.getAttribute('data-rendered-rows'));
    expect(rendered).toBeGreaterThan(0);
    expect(rendered).toBeLessThan(70);
    expect(screen.getAllByTestId('history-commit-row')).toHaveLength(rendered);
    expect(screen.getByText('70 loaded')).toBeVisible();

    Object.defineProperty(viewport, 'scrollTop', {
      value: 60 * 48,
      configurable: true,
    });
    Object.defineProperty(viewport, 'clientHeight', {
      value: 480,
      configurable: true,
    });
    fireEvent.scroll(viewport);
    await waitFor(() =>
      expect(
        screen
          .getAllByTestId('history-commit-row')
          .some((row) => row.getAttribute('data-oid') === oid(1)),
      ).toBe(true),
    );
  });

  it('offers cancellation while a history operation is running', async () => {
    mockedStart.mockResolvedValue({ operationId: '1', state: 'running' });
    mockedGetOperation.mockResolvedValue({
      operationId: '1',
      state: 'running',
      sequence: 1,
      status: null,
      fileDiff: null,
      writeResult: null,
      historyResult: null,
      commitDiffResult: null,
      error: null,
    });
    mockedCancel.mockResolvedValue({
      operationId: '1',
      state: 'cancelling',
      accepted: true,
    });
    mockedSubscribe.mockResolvedValue(vi.fn());
    const user = userEvent.setup();
    renderWithQuery(<HistoryPage />);

    const cancel = await screen.findByRole('button', {
      name: 'Cancel running history operation',
    });
    await user.click(cancel);
    await waitFor(() => expect(mockedCancel).toHaveBeenCalledWith('1'));
  });

  it('does not start a duplicate history request under React StrictMode remount', async () => {
    const backend = installBackend(() => page());
    renderWithQuery(
      <StrictMode>
        <HistoryPage />
      </StrictMode>,
    );

    expect(await screen.findByText('Merge feature')).toBeVisible();
    await waitFor(() => expect(backend.calls).toHaveLength(1));
    expect(mockedStart).toHaveBeenCalledTimes(1);
  });

  it('renders reconciled history without INTERNAL_ERROR when a terminal event arrives before the Get result', async () => {
    const reconcileGet = deferred<GetOperationResponse>();
    let eventHandler:
      | ((payload: GitOperationUpdatedEvent) => void)
      | undefined;
    mockedStart.mockResolvedValue({ operationId: '1', state: 'running' });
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
      .mockReturnValueOnce(reconcileGet.promise);
    mockedCancel.mockResolvedValue({
      operationId: '1',
      state: 'cancelling',
      accepted: true,
    });
    mockedSubscribe.mockImplementation(async (handler) => {
      eventHandler = handler;
      return () => undefined;
    });

    renderWithQuery(<HistoryPage />);
    await waitFor(() =>
      expect(mockedGetOperation).toHaveBeenCalledTimes(1),
    );
    await waitFor(() => expect(eventHandler).toBeDefined());

    act(() => {
      eventHandler?.({
        operationId: '1',
        state: 'succeeded',
        sequence: 2,
        error: null,
      });
    });
    await waitFor(() =>
      expect(mockedGetOperation).toHaveBeenCalledTimes(2),
    );
    expect(screen.queryByText('Could not load history')).toBeNull();
    expect(screen.queryByText('Error code: INTERNAL_ERROR')).toBeNull();

    await act(async () => {
      reconcileGet.resolve({
        operationId: '1',
        state: 'succeeded',
        sequence: 2,
        status: null,
        fileDiff: null,
        writeResult: null,
        historyResult: page(),
        commitDiffResult: null,
        error: null,
      });
      await reconcileGet.promise;
    });

    expect(await screen.findByText('Merge feature')).toBeVisible();
    expect(screen.queryByText('Could not load history')).toBeNull();
    expect(screen.queryByText('Error code: INTERNAL_ERROR')).toBeNull();
    expect(screen.getByText('3 loaded')).toBeVisible();
  });

  it('clears commit selection on refresh, filter change and repository switch', async () => {
    installBackend(() => page());
    const user = userEvent.setup();
    renderWithQuery(<HistoryPage />);
    await screen.findByText('Merge feature');

    await user.click(historyPageForRow('Merge feature'));
    expect(historyPageForRow('Merge feature')).toHaveAttribute(
      'aria-pressed',
      'true',
    );
    expect(screen.getByTestId('history-details-oid')).toHaveTextContent(
      c3.oid,
    );

    await user.click(screen.getByRole('button', { name: 'Refresh' }));
    await waitFor(() =>
      expect(screen.getByText('Select a commit')).toBeVisible(),
    );
    await screen.findByText('Merge feature');
    expect(historyPageForRow('Merge feature')).toHaveAttribute(
      'aria-pressed',
      'false',
    );

    await user.click(historyPageForRow('Add history UI'));
    expect(screen.getByTestId('history-details-oid')).toHaveTextContent(
      c2.oid,
    );
    await user.click(screen.getByRole('button', { name: 'All local refs' }));
    await waitFor(() =>
      expect(screen.getByText('Select a commit')).toBeVisible(),
    );
    await screen.findByText('Merge feature');
    expect(historyPageForRow('Merge feature')).toHaveAttribute(
      'aria-pressed',
      'false',
    );

    await user.click(historyPageForRow('Merge feature'));
    useAppStore.setState({ activeRepositoryPath: 'C:/repo-2' });
    await waitFor(() =>
      expect(screen.getByText('Select a commit')).toBeVisible(),
    );
    await screen.findByText('Merge feature');
    expect(historyPageForRow('Merge feature')).toHaveAttribute(
      'aria-pressed',
      'false',
    );
  });
});
