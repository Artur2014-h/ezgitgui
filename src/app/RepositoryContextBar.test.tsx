import { screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('../services/ipc/changesService', () => ({
  getRepositoryState: vi.fn(),
}));

import { getRepositoryState } from '../services/ipc/changesService';
import { useAppStore } from '../stores/appStore';
import { resetUiStore, renderWithQuery } from '../test/testUtils';
import { RepositoryContextBar } from './RepositoryContextBar';

const mockedGetRepositoryState = vi.mocked(getRepositoryState);

describe('RepositoryContextBar', () => {
  beforeEach(() => {
    resetUiStore();
    mockedGetRepositoryState.mockReset();
    mockedGetRepositoryState.mockResolvedValue({
      admissionState: 'open',
      recoveryRequired: false,
      writeAllowed: true,
      recoveryIssues: [],
    });
  });

  it('validates through backend and updates the shared active repository context', async () => {
    renderWithQuery(<RepositoryContextBar />);
    const user = userEvent.setup();
    const input = screen.getByLabelText('Repository path');
    expect(useAppStore.getState().activeRepositoryPath).toBe('');
    expect(screen.getByText('Repository: not selected')).toBeVisible();

    await user.type(input, '  C:/repo  ');
    await user.click(screen.getByRole('button', { name: 'Open' }));

    await waitFor(() =>
      expect(useAppStore.getState().activeRepositoryPath).toBe('C:/repo'),
    );
    expect(mockedGetRepositoryState).toHaveBeenCalledWith('C:/repo');
    expect(screen.getByText('Active repository: C:/repo')).toBeVisible();
    expect(input).toHaveValue('C:/repo');
  });

  it('keeps the previous active repository and shows a safe error for invalid paths', async () => {
    useAppStore.setState({ activeRepositoryPath: 'C:/repo' });
    mockedGetRepositoryState.mockImplementation(async (path) => {
      if (path === 'C:/bad') {
        throw {
          category: 'Validation',
          code: 'GIT_REPOSITORY_INVALID',
          message: 'internal path C:\\secret',
          retryable: false,
        };
      }
      return {
        admissionState: 'open',
        recoveryRequired: false,
        writeAllowed: true,
        recoveryIssues: [],
      };
    });
    renderWithQuery(<RepositoryContextBar />);
    const user = userEvent.setup();
    const input = screen.getByLabelText('Repository path');

    await user.clear(input);
    await user.type(input, 'C:/bad');
    await user.click(screen.getByRole('button', { name: 'Open' }));

    expect(
      await screen.findByText('The repository path is not a valid Git repository.'),
    ).toBeVisible();
    expect(screen.queryByText(/internal path/)).toBeNull();
    expect(useAppStore.getState().activeRepositoryPath).toBe('C:/repo');
    expect(screen.getByText('Active repository: C:/repo')).toBeVisible();
  });
});
