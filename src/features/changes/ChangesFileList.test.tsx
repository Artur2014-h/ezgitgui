import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';

import { I18nProvider } from '../../i18n';
import { renderWithQuery } from '../../test/testUtils';
import type { ChangedFileDto } from '../../types/ipc';
import { ChangesFileList } from './ChangesFileList';

const files: ChangedFileDto[] = [
  {
    path: 'src/lib.rs',
    originalPath: null,
    indexStatus: 'modified',
    worktreeStatus: 'modified',
  },
  {
    path: 'src/added.rs',
    originalPath: null,
    indexStatus: 'added',
    worktreeStatus: 'none',
  },
  {
    path: 'src/deleted.rs',
    originalPath: null,
    indexStatus: 'none',
    worktreeStatus: 'deleted',
  },
  {
    path: 'src/new name.rs',
    originalPath: 'src/old name.rs',
    indexStatus: 'renamed',
    worktreeStatus: 'none',
  },
  {
    path: 'src/copied.rs',
    originalPath: 'src/source.rs',
    indexStatus: 'copied',
    worktreeStatus: 'none',
  },
  {
    path: 'src/type-changed.ts',
    originalPath: null,
    indexStatus: 'none',
    worktreeStatus: 'typeChanged',
  },
  {
    path: 'src/untracked file.txt',
    originalPath: null,
    indexStatus: 'none',
    worktreeStatus: 'untracked',
  },
  {
    path: 'src/conflict.ts',
    originalPath: null,
    indexStatus: 'unmerged',
    worktreeStatus: 'unmerged',
  },
];

function filePath(index: number): string {
  return `dir-${index % 17}/file-${String(index).padStart(5, '0')}.txt`;
}

function makeFiles(count: number): ChangedFileDto[] {
  return Array.from({ length: count }, (_, index) => ({
    path: filePath(index),
    originalPath: null,
    indexStatus: 'none' as const,
    worktreeStatus: 'modified' as const,
  }));
}

function mountCount(container: HTMLElement): number {
  return container.querySelectorAll('li').length;
}

function fileListView(files: ChangedFileDto[], selectedPath: string | null, onSelect: (file: ChangedFileDto) => void) {
  return (
    <I18nProvider locale="en">
      <ChangesFileList files={files} selectedPath={selectedPath} onSelect={onSelect} />
    </I18nProvider>
  );
}

describe('ChangesFileList', () => {
  it('renders all statuses, staged/unstaged combinations, rename metadata and selection', async () => {
    const onSelect = vi.fn();
    const user = userEvent.setup();
    renderWithQuery(
      <ChangesFileList
        files={files}
        selectedPath="src/lib.rs"
        onSelect={onSelect}
      />,
    );

    expect(screen.getByText('Changed files')).toBeVisible();
    expect(screen.getByText('8')).toBeVisible();
    expect(screen.getAllByText('Staged: Modified')).toHaveLength(1);
    expect(screen.getAllByText('Unstaged: Modified')).toHaveLength(1);
    expect(screen.getByText('Staged: Added')).toBeVisible();
    expect(screen.getByText('Unstaged: Deleted')).toBeVisible();
    expect(screen.getByText('Staged: Renamed')).toBeVisible();
    expect(screen.getByText('Staged: Copied')).toBeVisible();
    expect(screen.getByText('Unstaged: Type changed')).toBeVisible();
    expect(screen.getByText('Untracked: Untracked')).toBeVisible();
    expect(screen.getAllByText('Staged: Unmerged')).toHaveLength(1);
    expect(screen.getAllByText('Unstaged: Unmerged')).toHaveLength(1);
    expect(
      screen.getByText('src/old name.rs → src/new name.rs'),
    ).toBeVisible();
    expect(screen.getByText('src/source.rs → src/copied.rs')).toBeVisible();
    expect(screen.getByText('src/untracked file.txt')).toBeVisible();

    const modifiedButton = screen.getByRole('button', {
      name: /src\/lib\.rs/,
    });
    expect(modifiedButton).toHaveAttribute('aria-pressed', 'true');
    expect(modifiedButton.parentElement?.tagName).toBe('LI');
    expect(modifiedButton.parentElement).toHaveAttribute('aria-posinset', '1');
    expect(modifiedButton.parentElement).toHaveAttribute('aria-setsize', '8');

    const addedButton = screen.getByRole('button', {
      name: /src\/added\.rs/,
    });
    expect(addedButton).toHaveAttribute('aria-pressed', 'false');
    await user.click(addedButton);
    expect(onSelect).toHaveBeenCalledWith(files[1]);
  });

  it('renders header action next to the Changed files heading', () => {
    renderWithQuery(
      <ChangesFileList
        files={files}
        selectedPath={null}
        onSelect={vi.fn()}
        headerAction={<label><input type="checkbox" /> Select all</label>}
      />,
    );
    const region = screen.getByRole('region', { name: 'Changed files' });
    const heading = within(region).getByRole('heading', {
      name: 'Changed files',
    });
    const selectAll = within(region).getByLabelText('Select all');
    expect(heading.parentElement).toContainElement(selectAll);
  });

  it('keeps duplicate basenames, Unicode and long paths distinct and selectable', async () => {
    const onSelect = vi.fn();
    const user = userEvent.setup();
    const specialFiles: ChangedFileDto[] = [
      {
        path: 'dir-one/file.txt',
        originalPath: null,
        indexStatus: 'modified',
        worktreeStatus: 'none',
      },
      {
        path: 'dir-two/file.txt',
        originalPath: null,
        indexStatus: 'none',
        worktreeStatus: 'modified',
      },
      {
        path: 'папка/файл с пробелами.txt',
        originalPath: null,
        indexStatus: 'none',
        worktreeStatus: 'untracked',
      },
      {
        path: `very-long-directory/${'nested-'.repeat(12)}very-long-file-name.txt`,
        originalPath: null,
        indexStatus: 'added',
        worktreeStatus: 'none',
      },
    ];
    renderWithQuery(
      <ChangesFileList
        files={specialFiles}
        selectedPath={null}
        onSelect={onSelect}
      />,
    );

    expect(screen.getAllByText('file.txt')).toHaveLength(2);
    expect(
      screen.getByText('папка/файл с пробелами.txt'),
    ).toBeVisible();
    expect(
      screen.getByText(`very-long-directory/${'nested-'.repeat(12)}very-long-file-name.txt`),
    ).toBeVisible();

    await user.click(
      screen.getByRole('button', { name: /dir-two\/file\.txt/ }),
    );
    expect(onSelect).toHaveBeenCalledWith(specialFiles[1]);
    await user.click(
      screen.getByRole('button', { name: /dir-one\/file\.txt/ }),
    );
    expect(onSelect).toHaveBeenCalledWith(specialFiles[0]);
  });

  it.each([100, 1000, 5000, 10000])(
    'virtualizes %i files with bounded mounted elements and correct scroll access',
    async (count) => {
      const listFiles = makeFiles(count);
      const onSelect = vi.fn();
      const { container } = renderWithQuery(
        <ChangesFileList
          files={listFiles}
          selectedPath={null}
          onSelect={onSelect}
        />,
      );
      const viewport = screen.getByTestId('changes-file-list-viewport');
      const mountedAtTop = mountCount(container);
      expect(Number(viewport.getAttribute('data-total-count'))).toBe(count);
      expect(mountedAtTop).toBe(18);
      expect(Number(viewport.getAttribute('data-rendered-count'))).toBe(
        mountedAtTop,
      );
      expect(screen.getByText(String(count))).toBeVisible();
      expect(
        screen.getByRole('button', { name: /file-00000\.txt/ }),
      ).toBeInTheDocument();
      expect(
        screen.queryByRole('button', {
          name: new RegExp(`file-${String(count - 1).padStart(5, '0')}\\.txt`),
        }),
      ).toBeNull();

      viewport.scrollTop = 640000;
      fireEvent.scroll(viewport);
      expect(
        await screen.findByRole('button', {
          name: new RegExp(`file-${String(count - 1).padStart(5, '0')}\\.txt`),
        }),
      ).toBeVisible();
      expect(mountCount(container)).toBeLessThanOrEqual(25);
    },
  );

  it('renders rename, Unicode, long paths and all statuses as virtualized items become visible', async () => {
    const base = makeFiles(100);
    base[0] = {
      path: `very-long-directory/${'nested-'.repeat(12)}very-long-file-name.txt`,
      originalPath: null,
      indexStatus: 'none',
      worktreeStatus: 'modified',
    };
    base[1] = {
      path: 'папка/файл с пробелами.txt',
      originalPath: 'старая/папка/файл.txt',
      indexStatus: 'renamed',
      worktreeStatus: 'none',
    };
    base[2] = {
      path: 'dir/file.txt',
      originalPath: null,
      indexStatus: 'none',
      worktreeStatus: 'untracked',
    };
    base[3] = {
      path: 'dir-two/file.txt',
      originalPath: null,
      indexStatus: 'modified',
      worktreeStatus: 'deleted',
    };
    const { container } = renderWithQuery(
      <ChangesFileList files={base} selectedPath={null} onSelect={vi.fn()} />,
    );
    expect(
      screen.getByText(
        `very-long-directory/${'nested-'.repeat(12)}very-long-file-name.txt`,
      ),
    ).toBeVisible();
    expect(
      screen.getByText('папка/файл с пробелами.txt'),
    ).toBeVisible();
    expect(
      screen.getByText('старая/папка/файл.txt → папка/файл с пробелами.txt'),
    ).toBeVisible();
    expect(screen.getAllByText('file.txt')).toHaveLength(2);
    expect(screen.getByText('Unstaged: Deleted')).toBeVisible();
    expect(mountCount(container)).toBeLessThanOrEqual(25);
  });

  it('keeps order and reaches elements across real scroll positions without loss', async () => {
    const count = 1000;
    const listFiles = makeFiles(count);
    const onSelect = vi.fn();
    const { container } = renderWithQuery(
      <ChangesFileList
        files={listFiles}
        selectedPath={null}
        onSelect={onSelect}
      />,
    );
    const viewport = screen.getByTestId('changes-file-list-viewport');
    const positions = [0, 250, 500, 750, 999];
    const expectedMounted = new Map([
      [0, 18],
      [250, 24],
      [500, 24],
      [750, 24],
      [999, 18],
    ]);
    for (const index of positions) {
      viewport.scrollTop = index * 64;
      fireEvent.scroll(viewport);
      const expected = new RegExp(
        `file-${String(index).padStart(5, '0')}\\.txt`,
      );
      const button = await screen.findByRole('button', { name: expected });
      expect(button).toBeVisible();
      expect(mountCount(container)).toBe(expectedMounted.get(index));
    }
    const buttons = screen.getAllByRole('button');
    const visibleIndices = buttons
      .map((button) => button.getAttribute('title') ?? '')
      .filter((title) => /file-\d{5}\.txt$/.test(title))
      .map((title) => Number(title.match(/file-(\d{5})\.txt$/)?.[1]));
    expect([...visibleIndices].sort((a, b) => a - b)).toEqual(visibleIndices);
    expect(new Set(visibleIndices).size).toBe(visibleIndices.length);
  });

  it('scrolls to a selected item outside the initial window and keeps it accessible', async () => {
    const listFiles = makeFiles(5000);
    const selected = listFiles[4321];
    renderWithQuery(
      <ChangesFileList
        files={listFiles}
        selectedPath={selected?.path ?? null}
        onSelect={vi.fn()}
      />,
    );
    const viewport = screen.getByTestId('changes-file-list-viewport');
    await waitFor(() => expect(viewport.scrollTop).toBeGreaterThan(0));
    const selectedButton = screen.getByRole('button', {
      name: /file-04321\.txt/,
    });
    expect(selectedButton).toHaveAttribute('aria-pressed', 'true');
    expect(viewport).toHaveAttribute('data-rendered-count', expect.any(String));
    expect(Number(viewport.getAttribute('data-rendered-count'))).toBeLessThanOrEqual(25);
  });

  it('handles list refresh while preserving selection and bounded rendering', async () => {
    const initial = makeFiles(1000);
    const selectedPath = filePath(500);
    const onSelect = vi.fn();
    const { container, rerender } = render(
      fileListView(initial, selectedPath, onSelect),
    );
    await waitFor(() =>
      expect(
        screen.getByRole('button', { name: /file-00500\.txt/ }),
      ).toHaveAttribute('aria-pressed', 'true'),
    );
    expect(mountCount(container)).toBeLessThanOrEqual(25);

    const refreshed: ChangedFileDto[] = [
      {
        path: 'new/added-file.txt',
        originalPath: 'old/added-file.txt',
        indexStatus: 'renamed',
        worktreeStatus: 'none',
      },
      ...makeFiles(1200),
    ];
    rerender(fileListView(refreshed, selectedPath, onSelect));
    expect(screen.getByTestId('changes-file-list-viewport')).toHaveAttribute(
      'data-total-count',
      '1201',
    );
    expect(
      screen.getByRole('button', { name: /file-00500\.txt/ }),
    ).toHaveAttribute('aria-pressed', 'true');
    expect(mountCount(container)).toBeLessThanOrEqual(25);
    await act(async () => {
      await Promise.resolve();
    });

    const refreshedViewport = screen.getByTestId(
      'changes-file-list-viewport',
    );
    refreshedViewport.scrollTop = 1200 * 64;
    fireEvent.scroll(refreshedViewport);
    expect(
      await screen.findByRole('button', { name: /file-01199\.txt/ }),
    ).toBeVisible();
    expect(mountCount(container)).toBeLessThanOrEqual(25);

    rerender(fileListView(makeFiles(10), null, onSelect));
    expect(screen.getByTestId('changes-file-list-viewport')).toHaveAttribute(
      'data-total-count',
      '10',
    );
    expect(
      screen.queryByRole('button', { name: /file-01199\.txt/ }),
    ).toBeNull();
    expect(
      screen.getByRole('button', { name: /file-00000\.txt/ }),
    ).toBeVisible();
  });

  it('supports keyboard navigation, scrolling to focused items and preserving focus on refresh', async () => {
    const initial = makeFiles(1000);
    const onSelect = vi.fn();
    const user = userEvent.setup();
    const { container, rerender } = render(
      fileListView(initial, null, onSelect),
    );
    const firstButton = screen.getByRole('button', {
      name: /file-00000\.txt/,
    });
    await user.click(firstButton);
    expect(onSelect).not.toHaveBeenCalledWith(initial[1]);
    expect(document.activeElement).toBe(firstButton);

    await user.keyboard('{ArrowDown}');
    await waitFor(() =>
      expect(document.activeElement).toHaveAccessibleName(/file-00001\.txt/),
    );
    await user.keyboard('{End}');
    await waitFor(() =>
      expect(document.activeElement).toHaveAccessibleName(/file-00999\.txt/),
    );
    const viewport = screen.getByTestId('changes-file-list-viewport');
    expect(viewport.scrollTop).toBeGreaterThan(0);
    expect(mountCount(container)).toBeLessThanOrEqual(25);

    await user.keyboard('{Home}');
    await waitFor(() =>
      expect(document.activeElement).toHaveAccessibleName(/file-00000\.txt/),
    );
    await user.keyboard('{ArrowDown}');
    await waitFor(() =>
      expect(document.activeElement).toHaveAccessibleName(/file-00001\.txt/),
    );
    await user.keyboard('{Enter}');
    expect(onSelect).toHaveBeenCalledWith(initial[1]);

    const focusedTitle = document.activeElement?.getAttribute('title');
    expect(focusedTitle).toBe(initial[1]?.path);
    const refreshed: ChangedFileDto[] = [
      {
        path: 'dir-new/inserted-before.txt',
        originalPath: null,
        indexStatus: 'added',
        worktreeStatus: 'none',
      },
      ...initial,
    ];
    rerender(fileListView(refreshed, null, onSelect));
    expect(document.activeElement?.getAttribute('title')).toBe(focusedTitle);
    expect(mountCount(container)).toBeLessThanOrEqual(25);
  });

  it('prunes measured heights for removed files and re-measures when they return', async () => {
    const originalFiles = makeFiles(2);
    const getRectSpy = vi
      .spyOn(HTMLElement.prototype, 'getBoundingClientRect')
      .mockImplementation(
        () =>
          ({
            x: 0,
            y: 0,
            width: 100,
            height: 100,
            top: 0,
            right: 100,
            bottom: 100,
            left: 0,
            toJSON: () => ({}),
          }) as DOMRect,
      );
    try {
      const { container, rerender } = render(
        fileListView(originalFiles, null, vi.fn()),
      );
      const list = container.querySelector('ul');
      await waitFor(() => expect(list?.style.height).toBe('200px'));

      const onlySecond = [originalFiles[1]!];
      rerender(fileListView(onlySecond, null, vi.fn()));
      await waitFor(() => expect(list?.style.height).toBe('100px'));

      getRectSpy.mockReturnValue({
        x: 0,
        y: 0,
        width: 0,
        height: 0,
        top: 0,
        right: 0,
        bottom: 0,
        left: 0,
        toJSON: () => ({}),
      } as DOMRect);
      rerender(fileListView([], null, vi.fn()));
      await waitFor(() => expect(list?.style.height).toBe('0px'));

      rerender(fileListView(originalFiles, null, vi.fn()));
      await waitFor(() => expect(list?.style.height).toBe('128px'));
    } finally {
      getRectSpy.mockRestore();
    }
  });

  it('preserves scroll position while removed file heights are pruned from the list', async () => {
    const initial = makeFiles(100);
    const { container, rerender } = render(
      fileListView(initial, null, vi.fn()),
    );
    const viewport = screen.getByTestId('changes-file-list-viewport');
    viewport.scrollTop = 50 * 64;
    fireEvent.scroll(viewport);
    await waitFor(() =>
      expect(screen.getByRole('button', { name: /file-00050\.txt/ })).toBeVisible(),
    );
    const withoutFirst: ChangedFileDto[] = initial.slice(1);
    rerender(fileListView(withoutFirst, null, vi.fn()));
    await act(async () => {
      await Promise.resolve();
    });
    expect(viewport.scrollTop).toBe(50 * 64);
    expect(container.querySelectorAll('li').length).toBeLessThanOrEqual(25);
  });

  it('does not lose focus when scrolling the focused item outside the viewport', async () => {
    const listFiles = makeFiles(1000);
    const { container } = renderWithQuery(
      <ChangesFileList files={listFiles} selectedPath={null} onSelect={vi.fn()} />,
    );
    const first = screen.getByRole('button', { name: /file-00000\.txt/ });
    act(() => {
      first.focus();
    });
    expect(document.activeElement).toBe(first);
    const viewport = screen.getByTestId('changes-file-list-viewport');
    viewport.scrollTop = 900 * 64;
    fireEvent.scroll(viewport);
    await waitFor(() => expect(viewport.scrollTop).toBeGreaterThan(0));
    expect(document.activeElement).toBe(first);
    expect(mountCount(container)).toBeLessThanOrEqual(25);
  });
});
