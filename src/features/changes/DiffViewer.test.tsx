import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { fireEvent, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';

import { renderWithQuery } from '../../test/testUtils';
import type {
  DiffHunkDto,
  DiffLineDto,
  GitFileDiffDto,
} from '../../types/ipc';
import { DiffHeader } from './DiffHeader';
import { DiffViewer } from './DiffViewer';

function line(
  kind: DiffLineDto['kind'],
  overrides: Partial<DiffLineDto> = {},
): DiffLineDto {
  return {
    kind,
    oldLine: kind === 'addition' ? null : 1,
    newLine: kind === 'deletion' ? null : 1,
    content: kind,
    noNewline: false,
    ...overrides,
  };
}

function hunk(overrides: Partial<DiffHunkDto> = {}): DiffHunkDto {
  return {
    oldStart: 1,
    oldLines: 3,
    newStart: 1,
    newLines: 3,
    header: 'fn main()',
    lines: [
      line('context', { oldLine: 1, newLine: 1, content: 'line one' }),
      line('deletion', { oldLine: 2, newLine: null, content: 'old line' }),
      line('addition', { oldLine: null, newLine: 2, content: 'new line' }),
      line('context', { oldLine: 3, newLine: 3, content: 'line three' }),
    ],
    ...overrides,
  };
}

function diff(overrides: Partial<GitFileDiffDto> = {}): GitFileDiffDto {
  return {
    path: 'src/lib.rs',
    oldPath: null,
    scope: 'unstaged',
    isBinary: false,
    modeChanged: false,
    hunks: [hunk()],
    stats: { additions: 1, deletions: 1 },
    ...overrides,
  };
}

describe('DiffViewer', () => {
  it('renders unified mode with hunk header, line numbers and kinds', () => {
    renderWithQuery(<DiffViewer diff={diff()} mode="unified" />);
    expect(
      screen.getByText('@@ -1,3 +1,3 @@ fn main()'),
    ).toBeVisible();
    expect(screen.getByText('line one')).toBeVisible();
    expect(screen.getByText('old line')).toBeVisible();
    expect(screen.getByText('new line')).toBeVisible();
    expect(screen.getByText('line three')).toBeVisible();
    expect(screen.getByTestId('diff-viewport')).toHaveAttribute(
      'data-mode',
      'unified',
    );
    const deletionRow = screen.getByText('old line').closest('[role="row"]');
    expect(deletionRow).toHaveAttribute('data-kind', 'deletion');
    const additionRow = screen.getByText('new line').closest('[role="row"]');
    expect(additionRow).toHaveAttribute('data-kind', 'addition');
    const table = screen.getByRole('table', { name: 'Diff for src/lib.rs' });
    expect(table).toBeVisible();
    expect(deletionRow?.closest('[role="table"]')).toBe(table);
    expect(
      screen
        .getByText('old line')
        .closest('[role="cell"]')
        ?.closest('[role="table"]'),
    ).toBe(table);
  });

  it('keeps row and cell roles inside a table for unified, side-by-side and windowed diffs', () => {
    const { rerender } = renderWithQuery(
      <DiffViewer diff={diff()} mode="unified" />,
    );
    const unifiedTable = screen.getByRole('table', {
      name: 'Diff for src/lib.rs',
    });
    expect(unifiedTable.querySelectorAll('[role="row"]').length).toBeGreaterThan(0);
    expect(unifiedTable.querySelectorAll('[role="cell"]').length).toBeGreaterThan(0);

    rerender(<DiffViewer diff={diff()} mode="side-by-side" />);
    const sideTable = screen.getByRole('table', {
      name: 'Diff for src/lib.rs',
    });
    const rows = [...sideTable.querySelectorAll('[role="row"]')];
    expect(rows.length).toBeGreaterThan(0);
    for (const row of rows) {
      expect(row.closest('[role="table"]')).toBe(sideTable);
      expect(row.querySelectorAll('[role="cell"]').length).toBeGreaterThan(0);
    }

    const manyLines = Array.from({ length: 300 }, (_, index) =>
      line('addition', {
        oldLine: null,
        newLine: index + 1,
        content: `row ${index + 1}`,
      }),
    );
    rerender(
      <DiffViewer
        diff={diff({
          hunks: [
            {
              oldStart: 0,
              oldLines: 0,
              newStart: 1,
              newLines: 300,
              header: '',
              lines: manyLines,
            },
          ],
          stats: { additions: 300, deletions: 0 },
        })}
        mode="unified"
      />,
    );
    const virtualTable = screen.getByRole('table', {
      name: 'Diff for src/lib.rs',
    });
    expect(virtualTable.querySelector('[role="row"]')).not.toBeNull();
    expect(virtualTable.querySelector('[role="cell"]')).not.toBeNull();
  });

  it('renders side-by-side mode with old/new columns and aligned cells', () => {
    renderWithQuery(<DiffViewer diff={diff()} mode="side-by-side" />);
    expect(screen.getByText('Old')).toBeVisible();
    expect(screen.getByText('New')).toBeVisible();
    expect(screen.getByText('old line')).toBeVisible();
    expect(screen.getByText('new line')).toBeVisible();
    expect(screen.getAllByText('line one')).toHaveLength(2);
    expect(screen.getAllByText('line three')).toHaveLength(2);
    expect(screen.getByTestId('diff-viewport')).toHaveAttribute(
      'data-mode',
      'side-by-side',
    );
    const oldCell = screen
      .getByText('old line')
      .closest('[data-side="left"]');
    const newCell = screen
      .getByText('new line')
      .closest('[data-side="right"]');
    expect(oldCell).toHaveAttribute('data-kind', 'deletion');
    expect(newCell).toHaveAttribute('data-kind', 'addition');
    expect(oldCell?.parentElement).toBe(newCell?.parentElement);
  });

  it('renders multiple hunks, no-newline markers and supports both modes', () => {
    const multiHunk = diff({
      hunks: [
        hunk(),
        hunk({
          oldStart: 10,
          oldLines: 1,
          newStart: 10,
          newLines: 1,
          header: 'second',
          lines: [
            line('deletion', {
              oldLine: 10,
              newLine: null,
              content: 'last old',
              noNewline: true,
            }),
            line('addition', {
              oldLine: null,
              newLine: 10,
              content: 'last new',
              noNewline: true,
            }),
          ],
        }),
      ],
      stats: { additions: 2, deletions: 2 },
    });
    const { rerender } = renderWithQuery(
      <DiffViewer diff={multiHunk} mode="unified" />,
    );
    expect(screen.getByText('@@ -10,1 +10,1 @@ second')).toBeVisible();
    expect(
      screen.getAllByText('\\ No newline at end of file'),
    ).toHaveLength(2);

    rerender(<DiffViewer diff={multiHunk} mode="side-by-side" />);
    expect(screen.getByText('@@ -10,1 +10,1 @@ second')).toBeVisible();
    expect(
      screen.getAllByText('\\ No newline at end of file'),
    ).toHaveLength(2);
  });

  it('renders binary, empty and mode-only notices without treating them as errors', () => {
    const binary = diff({
      path: 'assets/logo.png',
      isBinary: true,
      hunks: [],
      stats: { additions: 0, deletions: 0 },
    });
    const { rerender } = renderWithQuery(
      <DiffViewer diff={binary} mode="unified" />,
    );
    expect(screen.getByText('Binary file')).toBeVisible();
    expect(
      screen.getByText('This file is binary; textual diff is not available.'),
    ).toBeVisible();
    expect(screen.getByText('assets/logo.png')).toBeVisible();

    rerender(
      <DiffViewer
        diff={diff({ hunks: [], stats: { additions: 0, deletions: 0 } })}
        mode="unified"
      />,
    );
    expect(
      screen.getByText('No textual changes to display.'),
    ).toBeVisible();

    rerender(
      <DiffViewer
        diff={diff({
          hunks: [],
          modeChanged: true,
          stats: { additions: 0, deletions: 0 },
        })}
        mode="side-by-side"
      />,
    );
    expect(
      screen.getByText('File mode changed; no textual content changes.'),
    ).toBeVisible();
  });

  it('renders deleted file content with an empty new side in side-by-side mode', () => {
    const deleted = diff({
      path: 'deleted.txt',
      hunks: [
        {
          oldStart: 1,
          oldLines: 1,
          newStart: 0,
          newLines: 0,
          header: '',
          lines: [
            line('deletion', {
              oldLine: 1,
              newLine: null,
              content: 'removed',
            }),
          ],
        },
      ],
      stats: { additions: 0, deletions: 1 },
    });
    renderWithQuery(<DiffViewer diff={deleted} mode="side-by-side" />);
    expect(screen.getByText('removed')).toBeVisible();
    expect(screen.getAllByLabelText('No line')).toHaveLength(2);
  });

  it('renders long lines without truncation', () => {
    const longContent = `x${'y'.repeat(1500)}`;
    const longDiff = diff({
      hunks: [
        hunk({
          oldLines: 0,
          oldStart: 0,
          newStart: 1,
          newLines: 1,
          header: '',
          lines: [
            line('addition', {
              oldLine: null,
              newLine: 1,
              content: longContent,
            }),
          ],
        }),
      ],
      stats: { additions: 1, deletions: 0 },
    });
    renderWithQuery(<DiffViewer diff={longDiff} mode="unified" />);
    expect(screen.getByText(longContent)).toBeVisible();
  });

  it('virtualizes a large diff without losing lines and reveals later rows on scroll', async () => {
    const lines: DiffLineDto[] = Array.from({ length: 1000 }, (_, index) =>
      line('addition', {
        oldLine: null,
        newLine: index + 1,
        content: `generated line ${index + 1}`,
      }),
    );
    const large = diff({
      hunks: [
        {
          oldStart: 0,
          oldLines: 0,
          newStart: 1,
          newLines: 1000,
          header: '',
          lines,
        },
      ],
      stats: { additions: 1000, deletions: 0 },
    });
    renderWithQuery(<DiffViewer diff={large} mode="unified" />);
    const viewport = screen.getByTestId('diff-viewport');
    expect(viewport).toHaveAttribute('data-total-rows', '1001');
    const rendered = Number(viewport.getAttribute('data-rendered-rows'));
    expect(rendered).toBeGreaterThan(0);
    expect(rendered).toBeLessThan(1001);
    expect(screen.getByText('generated line 1')).toBeVisible();
    expect(screen.queryByText('generated line 900')).toBeNull();

    viewport.scrollTop = 24 * 890;
    fireEvent.scroll(viewport);
    await waitFor(() =>
      expect(screen.getByText('generated line 900')).toBeVisible(),
    );
  });
});

describe('Changes styles', () => {
  it('uses only defined design tokens and supports themes and reduced motion', () => {
    const changesCss = readFileSync(
      resolve(process.cwd(), 'src/features/changes/Changes.module.css'),
      'utf8',
    );
    const tokensCss = readFileSync(
      resolve(process.cwd(), 'src/styles/tokens.css'),
      'utf8',
    );
    const definedTokens = new Set(
      [...tokensCss.matchAll(/(--[a-z0-9-]+)\s*:/g)].map((match) => match[1]),
    );
    const usedTokens = [
      ...changesCss.matchAll(/var\((--[a-z0-9-]+)\)/g),
    ].map((match) => match[1]);

    expect(usedTokens.length).toBeGreaterThan(0);
    for (const token of usedTokens) {
      expect(definedTokens.has(token), `undefined token ${token}`).toBe(true);
    }
    expect(tokensCss).toContain(":root[data-theme='dark']");
    expect(tokensCss).toContain('@media (prefers-color-scheme: dark)');
    expect(changesCss).not.toMatch(/#[0-9a-fA-F]{3,8}\b/);
    expect(changesCss).not.toMatch(/rgba?\(/);
    expect(changesCss).toContain('@media (prefers-reduced-motion: reduce)');
  });

  it('uses fixed-height Changes shell and independent panel scroll containers', () => {
    const changesCss = readFileSync(
      resolve(process.cwd(), 'src/features/changes/Changes.module.css'),
      'utf8',
    );
    const appShellCss = readFileSync(
      resolve(process.cwd(), 'src/app/AppShell.module.css'),
      'utf8',
    );
    const ruleBody = (css: string, selector: string): string => {
      const start = css.indexOf(`${selector} {`);
      expect(start, `missing rule ${selector}`).toBeGreaterThanOrEqual(0);
      const end = css.indexOf('}', start);
      expect(end).toBeGreaterThan(start);
      return css.slice(start, end + 1);
    };

    const changesPage = ruleBody(changesCss, '.changesPage');
    expect(changesPage).toContain('flex: 1 1 0;');
    expect(changesPage).toContain('min-height: 0;');
    expect(changesPage).toContain('overflow: hidden;');
    expect(changesPage).not.toContain('min-height: 100%');

    const contentArea = ruleBody(changesCss, '.contentArea');
    expect(contentArea).toContain('display: flex;');
    expect(contentArea).toContain('min-height: 0;');
    expect(contentArea).toContain('overflow: hidden;');

    const workspace = ruleBody(changesCss, '.workspace');
    expect(workspace).toContain('grid-template-rows: minmax(0, 1fr);');
    expect(workspace).toContain('min-height: 0;');
    expect(workspace).toContain('overflow: hidden;');

    const panels = changesCss.match(
      /\.fileListPanel,\s*\.diffPanel\s*\{([^}]*)\}/,
    )?.[1];
    expect(panels).toContain('min-height: 0;');
    expect(panels).toContain('overflow: hidden;');

    expect(ruleBody(changesCss, '.panelHeader')).toContain('flex: 0 0 auto;');
    expect(ruleBody(changesCss, '.diffHeader')).toContain('flex: 0 0 auto;');
    expect(ruleBody(changesCss, '.diffPanel')).toContain('min-height: 0;');
    expect(changesCss).not.toContain('min-height: 320px');
    expect(changesCss).not.toContain('max-height: min(68vh, 720px)');

    const fileListViewport = ruleBody(changesCss, '.fileListViewport');
    expect(fileListViewport).toContain('flex: 1 1 0;');
    expect(fileListViewport).toContain('min-height: 0;');
    expect(fileListViewport).toContain('overflow-y: auto;');
    expect(fileListViewport).toContain('overscroll-behavior: contain;');

    const diffViewport = ruleBody(changesCss, '.diffViewport');
    expect(diffViewport).toContain('flex: 1 1 0;');
    expect(diffViewport).toContain('min-height: 0;');
    expect(diffViewport).toContain('overflow: auto;');
    expect(diffViewport).not.toContain('max-height');

    const contentChanges = ruleBody(appShellCss, '.contentChanges');
    expect(contentChanges).toContain('display: flex;');
    expect(contentChanges).toContain('flex-direction: column;');
    expect(contentChanges).toContain('overflow: hidden;');
    expect(ruleBody(appShellCss, '.workspace')).toContain('overflow: hidden;');
    expect(ruleBody(appShellCss, '.workspace')).toContain('height: 100%;');
  });
});

describe('DiffHeader', () => {
  it('shows rename metadata, stats and only available scopes', async () => {
    const onScopeChange = vi.fn();
    const user = userEvent.setup();
    renderWithQuery(
      <DiffHeader
        path="new name.txt"
        oldPath="old name.txt"
        diff={diff({
          path: 'new name.txt',
          oldPath: 'old name.txt',
          scope: 'staged',
          stats: { additions: 4, deletions: 2 },
        })}
        availableScopes={['staged', 'unstaged']}
        scope="staged"
        onScopeChange={onScopeChange}
      />,
    );
    expect(
      screen.getByRole('heading', { name: 'old name.txt → new name.txt' }),
    ).toBeVisible();
    expect(screen.getByText('+4')).toBeVisible();
    expect(screen.getByText('-2')).toBeVisible();
    expect(screen.queryByRole('button', { name: 'Untracked' })).toBeNull();
    expect(screen.getByRole('button', { name: 'Staged' })).toHaveAttribute(
      'aria-pressed',
      'true',
    );
    await user.click(screen.getByRole('button', { name: 'Unstaged' }));
    expect(onScopeChange).toHaveBeenCalledWith('unstaged');
  });
});
