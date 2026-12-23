import type {
  DiffHunkDto,
  DiffLineDto,
  DiffLineKindDto,
  GitFileDiffDto,
} from '../../types/ipc';

export type DiffViewMode = 'unified' | 'side-by-side';

export interface UnifiedHunkRow {
  type: 'hunk';
  key: string;
  hunkIndex: number;
  hunk: DiffHunkDto;
}

export interface UnifiedLineRow {
  type: 'line';
  key: string;
  hunkIndex: number;
  lineIndex: number;
  line: DiffLineDto;
}

export interface UnifiedMarkerRow {
  type: 'marker';
  key: string;
  hunkIndex: number;
  lineIndex: number;
}

export type UnifiedDiffRow = UnifiedHunkRow | UnifiedLineRow | UnifiedMarkerRow;

export interface SideBySideCell {
  kind: DiffLineKindDto;
  lineNumber: number | null;
  content: string;
  noNewline: boolean;
}

export interface SideBySideHunkRow {
  type: 'hunk';
  key: string;
  hunkIndex: number;
  hunk: DiffHunkDto;
}

export interface SideBySidePairRow {
  type: 'pair';
  key: string;
  left: SideBySideCell | null;
  right: SideBySideCell | null;
}

export type SideBySideDiffRow = SideBySideHunkRow | SideBySidePairRow;

export function formatHunkHeader(hunk: DiffHunkDto): string {
  const oldRange = `${hunk.oldStart},${hunk.oldLines}`;
  const newRange = `${hunk.newStart},${hunk.newLines}`;
  const section = hunk.header.length > 0 ? ` ${hunk.header}` : '';
  return `@@ -${oldRange} +${newRange} @@${section}`;
}

export function buildUnifiedRows(diff: GitFileDiffDto): UnifiedDiffRow[] {
  const rows: UnifiedDiffRow[] = [];
  diff.hunks.forEach((hunk, hunkIndex) => {
    rows.push({
      type: 'hunk',
      key: `h${hunkIndex}-header`,
      hunkIndex,
      hunk,
    });
    hunk.lines.forEach((line, lineIndex) => {
      rows.push({
        type: 'line',
        key: `h${hunkIndex}-l${lineIndex}`,
        hunkIndex,
        lineIndex,
        line,
      });
      if (line.noNewline) {
        rows.push({
          type: 'marker',
          key: `h${hunkIndex}-l${lineIndex}-marker`,
          hunkIndex,
          lineIndex,
        });
      }
    });
  });
  return rows;
}

function contextCell(line: DiffLineDto): SideBySideCell {
  return {
    kind: 'context',
    lineNumber: line.oldLine,
    content: line.content,
    noNewline: line.noNewline,
  };
}

function sideCell(
  line: DiffLineDto,
  kind: 'addition' | 'deletion',
): SideBySideCell {
  return {
    kind,
    lineNumber: kind === 'addition' ? line.newLine : line.oldLine,
    content: line.content,
    noNewline: line.noNewline,
  };
}

export function buildSideBySideRows(diff: GitFileDiffDto): SideBySideDiffRow[] {
  const rows: SideBySideDiffRow[] = [];
  diff.hunks.forEach((hunk, hunkIndex) => {
    rows.push({
      type: 'hunk',
      key: `h${hunkIndex}-header`,
      hunkIndex,
      hunk,
    });

    let lineIndex = 0;
    let pairIndex = 0;
    while (lineIndex < hunk.lines.length) {
      const line = hunk.lines[lineIndex];
      if (!line) {
        lineIndex += 1;
        continue;
      }
      if (line.kind === 'context') {
        rows.push({
          type: 'pair',
          key: `h${hunkIndex}-p${pairIndex}`,
          left: contextCell(line),
          right: {
            kind: 'context',
            lineNumber: line.newLine,
            content: line.content,
            noNewline: line.noNewline,
          },
        });
        pairIndex += 1;
        lineIndex += 1;
        continue;
      }

      const deletions: DiffLineDto[] = [];
      const additions: DiffLineDto[] = [];
      while (lineIndex < hunk.lines.length) {
        const candidate = hunk.lines[lineIndex];
        if (!candidate || candidate.kind === 'context') {
          break;
        }
        if (candidate.kind === 'deletion') {
          deletions.push(candidate);
        } else {
          additions.push(candidate);
        }
        lineIndex += 1;
      }

      const rowCount = Math.max(deletions.length, additions.length);
      for (let index = 0; index < rowCount; index += 1) {
        const deletion = deletions[index];
        const addition = additions[index];
        rows.push({
          type: 'pair',
          key: `h${hunkIndex}-p${pairIndex}`,
          left: deletion ? sideCell(deletion, 'deletion') : null,
          right: addition ? sideCell(addition, 'addition') : null,
        });
        pairIndex += 1;
      }
    }
  });
  return rows;
}

export function maxDiffContentLength(diff: GitFileDiffDto): number {
  let max = 0;
  for (const hunk of diff.hunks) {
    for (const line of hunk.lines) {
      if (line.content.length > max) {
        max = line.content.length;
      }
    }
  }
  return max;
}

export function estimateDiffContentWidth(
  mode: DiffViewMode,
  maxContentLength: number,
): number {
  const codeWidth = maxContentLength * 8;
  if (mode === 'unified') {
    return Math.max(360, codeWidth + 160);
  }
  return Math.max(520, codeWidth * 2 + 240);
}
