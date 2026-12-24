import {
  memo,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type FocusEvent,
  type KeyboardEvent,
  type ReactNode,
  type UIEvent,
} from 'react';

import { useI18n } from '../../i18n';
import type { ChangedFileDto } from '../../types/ipc';
import { basename, fileStatusBadges } from './changesModel';
import {
  ChangesFileItem,
  type ChangesFileListEntry,
} from './ChangesFileItem';
import styles from './Changes.module.css';

const DEFAULT_VIEWPORT_HEIGHT = 720;
const OVERSCAN = 6;
const ESTIMATED_ROW_HEIGHT = 64;
const ESTIMATED_RENAME_ROW_HEIGHT = 86;

export interface ChangesFileListProps {
  files: ChangedFileDto[];
  selectedPath: string | null;
  onSelect: (file: ChangedFileDto) => void;
  checkedPaths?: ReadonlySet<string>;
  disabledPaths?: ReadonlySet<string>;
  onToggleCheck?: (path: string) => void;
  headerAction?: ReactNode;
}

const EMPTY_CHECKED_PATHS: ReadonlySet<string> = new Set();

function estimateRowHeight(file: ChangedFileDto): number {
  return file.originalPath ? ESTIMATED_RENAME_ROW_HEIGHT : ESTIMATED_ROW_HEIGHT;
}

function findFirstIntersecting(
  offsets: readonly number[],
  sizes: readonly number[],
  target: number,
): number {
  let low = 0;
  let high = offsets.length;
  while (low < high) {
    const mid = (low + high) >> 1;
    const end = (offsets[mid] ?? 0) + (sizes[mid] ?? 0);
    if (end <= target) {
      low = mid + 1;
    } else {
      high = mid;
    }
  }
  return low;
}

function findFirstAfter(
  offsets: readonly number[],
  target: number,
): number {
  let low = 0;
  let high = offsets.length;
  while (low < high) {
    const mid = (low + high) >> 1;
    if ((offsets[mid] ?? 0) <= target) {
      low = mid + 1;
    } else {
      high = mid;
    }
  }
  return low;
}

export const ChangesFileList = memo(function ChangesFileList({
  files,
  selectedPath,
  onSelect,
  checkedPaths = EMPTY_CHECKED_PATHS,
  disabledPaths = EMPTY_CHECKED_PATHS,
  onToggleCheck,
  headerAction,
}: ChangesFileListProps) {
  const { t } = useI18n();
  const viewportRef = useRef<HTMLDivElement | null>(null);
  const buttonNodesRef = useRef<Map<string, HTMLButtonElement>>(new Map());
  const pendingFocusPathRef = useRef<string | null>(null);
  const lastSelectionRef = useRef<{ path: string | null; index: number }>({
    path: null,
    index: -1,
  });

  const [heights, setHeights] = useState<ReadonlyMap<string, number>>(
    () => new Map(),
  );
  const [scrollTop, setScrollTop] = useState(0);
  const [viewportHeight, setViewportHeight] = useState(
    DEFAULT_VIEWPORT_HEIGHT,
  );
  const [focusedPath, setFocusedPath] = useState<string | null>(null);

  const entries = useMemo<ChangesFileListEntry[]>(
    () =>
      files.map((file) => ({
        file,
        name: basename(file.path),
        badges: fileStatusBadges(file),
        checked: checkedPaths.has(file.path),
      })),
    [files, checkedPaths],
  );

  const indexByPath = useMemo(() => {
    const map = new Map<string, number>();
    entries.forEach((entry, index) => {
      map.set(entry.file.path, index);
    });
    return map;
  }, [entries]);

  useEffect(() => {
    const currentPaths = new Set(entries.map((entry) => entry.file.path));
    setHeights((previous) => {
      let hasRemovedPath = false;
      for (const path of previous.keys()) {
        if (!currentPaths.has(path)) {
          hasRemovedPath = true;
          break;
        }
      }
      if (!hasRemovedPath) {
        return previous;
      }
      const next = new Map<string, number>();
      for (const [path, height] of previous) {
        if (currentPaths.has(path)) {
          next.set(path, height);
        }
      }
      return next;
    });
  }, [entries]);

  const selectedIndex = selectedPath
    ? indexByPath.get(selectedPath) ?? -1
    : -1;
  const focusedIndex = focusedPath ? indexByPath.get(focusedPath) ?? -1 : -1;

  const layout = useMemo(() => {
    const offsets = new Array<number>(entries.length);
    const sizes = new Array<number>(entries.length);
    let total = 0;
    entries.forEach((entry, index) => {
      const size =
        heights.get(entry.file.path) ?? estimateRowHeight(entry.file);
      offsets[index] = total;
      sizes[index] = size;
      total += size;
    });
    return { offsets, sizes, total };
  }, [entries, heights]);

  const effectiveScrollTop = Math.min(
    Math.max(0, scrollTop),
    Math.max(0, layout.total - viewportHeight),
  );

  const { startIndex, endIndex } = useMemo(() => {
    if (entries.length === 0) {
      return { startIndex: 0, endIndex: 0 };
    }
    const viewportBottom = effectiveScrollTop + viewportHeight;
    const first = findFirstIntersecting(
      layout.offsets,
      layout.sizes,
      effectiveScrollTop,
    );
    const after = findFirstAfter(layout.offsets, viewportBottom);
    return {
      startIndex: Math.max(0, first - OVERSCAN),
      endIndex: Math.min(entries.length, after + OVERSCAN),
    };
  }, [effectiveScrollTop, entries.length, layout.offsets, layout.sizes, viewportHeight]);

  const mountedIndices = useMemo(() => {
    const indices = new Set<number>();
    for (let index = startIndex; index < endIndex; index += 1) {
      indices.add(index);
    }
    if (selectedIndex >= 0) {
      indices.add(selectedIndex);
    }
    if (focusedIndex >= 0) {
      indices.add(focusedIndex);
    }
    return [...indices].sort((left, right) => left - right);
  }, [endIndex, focusedIndex, selectedIndex, startIndex]);

  const handleMeasure = useCallback((path: string, height: number) => {
    const rounded = Math.max(1, Math.ceil(height));
    setHeights((previous) => {
      if (previous.get(path) === rounded) {
        return previous;
      }
      const next = new Map(previous);
      next.set(path, rounded);
      return next;
    });
  }, []);

  const handleButtonRef = useCallback(
    (path: string, node: HTMLButtonElement | null) => {
      if (node) {
        buttonNodesRef.current.set(path, node);
      } else {
        buttonNodesRef.current.delete(path);
      }
    },
    [],
  );

  const handleItemFocus = useCallback((path: string) => {
    setFocusedPath((previous) => (previous === path ? previous : path));
  }, []);

  const handleViewportBlur = useCallback(
    (event: FocusEvent<HTMLDivElement>) => {
      const next = event.relatedTarget;
      if (!(next instanceof Node) || !event.currentTarget.contains(next)) {
        setFocusedPath(null);
      }
    },
    [],
  );

  const scrollIndexIntoView = useCallback(
    (index: number) => {
      const viewport = viewportRef.current;
      const top = layout.offsets[index];
      const size = layout.sizes[index];
      if (!viewport || top === undefined || size === undefined) {
        return;
      }
      const height = viewport.clientHeight || viewportHeight;
      const maxTop = Math.max(0, layout.total - height);
      let nextTop = viewport.scrollTop;
      if (top < nextTop) {
        nextTop = top;
      } else if (top + size > nextTop + height) {
        nextTop = Math.min(maxTop, top + size - height);
      }
      nextTop = Math.max(0, Math.min(maxTop, nextTop));
      if (nextTop !== viewport.scrollTop) {
        viewport.scrollTop = nextTop;
        setScrollTop(nextTop);
      }
    },
    [layout, viewportHeight],
  );

  const handleScroll = useCallback((event: UIEvent<HTMLDivElement>) => {
    const target = event.currentTarget;
    const height = target.clientHeight;
    if (height > 0) {
      setViewportHeight((previous) =>
        previous === height ? previous : height,
      );
    }
    setScrollTop(target.scrollTop);
  }, []);

  const handleItemKeyDown = useCallback(
    (event: KeyboardEvent<HTMLButtonElement>, index: number) => {
      if (entries.length === 0) {
        return;
      }
      const viewport = viewportRef.current;
      const height = viewport?.clientHeight || viewportHeight;
      const page = Math.max(
        1,
        Math.floor(height / ESTIMATED_ROW_HEIGHT),
      );
      let nextIndex: number;
      switch (event.key) {
        case 'ArrowDown':
          nextIndex = Math.min(entries.length - 1, index + 1);
          break;
        case 'ArrowUp':
          nextIndex = Math.max(0, index - 1);
          break;
        case 'Home':
          nextIndex = 0;
          break;
        case 'End':
          nextIndex = entries.length - 1;
          break;
        case 'PageDown':
          nextIndex = Math.min(entries.length - 1, index + page);
          break;
        case 'PageUp':
          nextIndex = Math.max(0, index - page);
          break;
        default:
          return;
      }
      event.preventDefault();
      const target = entries[nextIndex];
      if (!target) {
        return;
      }
      pendingFocusPathRef.current = target.file.path;
      setFocusedPath(target.file.path);
      scrollIndexIntoView(nextIndex);
    },
    [entries, scrollIndexIntoView, viewportHeight],
  );

  useEffect(() => {
    const viewport = viewportRef.current;
    if (!viewport) {
      return;
    }
    const updateHeight = () => {
      const height = viewport.clientHeight;
      if (height > 0) {
        setViewportHeight((previous) =>
          previous === height ? previous : height,
        );
      }
    };
    let observer: ResizeObserver | null = null;
    if (typeof ResizeObserver !== 'undefined') {
      observer = new ResizeObserver(updateHeight);
      observer.observe(viewport);
    }
    window.addEventListener('resize', updateHeight);
    return () => {
      observer?.disconnect();
      window.removeEventListener('resize', updateHeight);
    };
  }, []);

  useEffect(() => {
    if (selectedIndex < 0) {
      lastSelectionRef.current = { path: selectedPath, index: -1 };
      return;
    }
    const previous = lastSelectionRef.current;
    if (
      previous.path === selectedPath &&
      previous.index === selectedIndex
    ) {
      return;
    }
    lastSelectionRef.current = { path: selectedPath, index: selectedIndex };
    let active = true;
    queueMicrotask(() => {
      if (active) {
        scrollIndexIntoView(selectedIndex);
      }
    });
    return () => {
      active = false;
    };
  }, [scrollIndexIntoView, selectedIndex, selectedPath]);

  useEffect(() => {
    const path = pendingFocusPathRef.current;
    if (!path) {
      return;
    }
    const node = buttonNodesRef.current.get(path);
    if (!node) {
      return;
    }
    pendingFocusPathRef.current = null;
    if (document.activeElement !== node) {
      node.focus();
    }
  });

  return (
    <section
      className={styles.fileListPanel}
      aria-labelledby="changes-file-list-title"
    >
      <div className={styles.panelHeader}>
        <h2 id="changes-file-list-title" className={styles.panelTitle}>
          {t('changes.listLabel')}
        </h2>
        <div className={styles.panelHeaderMeta}>
          {headerAction}
          <span className={styles.fileCount} aria-label={String(files.length)}>
            {files.length}
          </span>
        </div>
      </div>
      <div
        ref={viewportRef}
        className={styles.fileListViewport}
        data-testid="changes-file-list-viewport"
        data-rendered-count={mountedIndices.length}
        data-total-count={entries.length}
        onScroll={handleScroll}
        onBlur={handleViewportBlur}
      >
        <ul
          className={styles.fileList}
          style={{ height: layout.total }}
          aria-label={t('changes.listLabel')}
        >
          {mountedIndices.map((index) => {
            const entry = entries[index];
            if (!entry) {
              return null;
            }
            return (
              <ChangesFileItem
                key={entry.file.path}
                entry={entry}
                index={index}
                totalCount={entries.length}
                top={layout.offsets[index] ?? 0}
                selected={entry.file.path === selectedPath}
                t={t}
                onSelect={onSelect}
                onToggleCheck={onToggleCheck}
                selectionDisabled={disabledPaths.has(entry.file.path)}
                onFocus={handleItemFocus}
                onKeyDown={handleItemKeyDown}
                onMeasure={handleMeasure}
                onButtonRef={handleButtonRef}
              />
            );
          })}
        </ul>
      </div>
    </section>
  );
});
