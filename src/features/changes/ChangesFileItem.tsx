import {
  memo,
  useCallback,
  useEffect,
  useRef,
  type KeyboardEvent,
} from 'react';

import type { Translate } from '../../i18n';
import type { ChangedFileDto } from '../../types/ipc';
import type { FileStatusBadge } from './changesModel';
import {
  scopeLabelKey,
  statusLabelKey,
  statusShortLabel,
} from './changesModel';
import styles from './Changes.module.css';

export interface ChangesFileListEntry {
  file: ChangedFileDto;
  name: string;
  badges: FileStatusBadge[];
  checked: boolean;
}

export interface ChangesFileItemProps {
  entry: ChangesFileListEntry;
  index: number;
  totalCount: number;
  top: number;
  selected: boolean;
  t: Translate;
  onSelect: (file: ChangedFileDto) => void;
  onToggleCheck?: (path: string) => void;
  selectionDisabled?: boolean;
  onFocus: (path: string) => void;
  onKeyDown: (event: KeyboardEvent<HTMLButtonElement>, index: number) => void;
  onMeasure: (path: string, height: number) => void;
  onButtonRef: (path: string, node: HTMLButtonElement | null) => void;
}

export const ChangesFileItem = memo(function ChangesFileItem({
  entry,
  index,
  totalCount,
  top,
  selected,
  t,
  onSelect,
  onToggleCheck,
  selectionDisabled = false,
  onFocus,
  onKeyDown,
  onMeasure,
  onButtonRef,
}: ChangesFileItemProps) {
  const { file, name, badges, checked } = entry;
  const itemRef = useRef<HTMLLIElement | null>(null);

  useEffect(() => {
    const node = itemRef.current;
    if (!node) {
      return;
    }
    let active = true;
    const measure = () => {
      if (!active || !itemRef.current) {
        return;
      }
      const height = itemRef.current.getBoundingClientRect().height;
      if (Number.isFinite(height) && height > 0) {
        onMeasure(file.path, height);
      }
    };

    queueMicrotask(measure);
    if (typeof ResizeObserver === 'undefined') {
      return () => {
        active = false;
      };
    }
    const observer = new ResizeObserver(measure);
    observer.observe(node);
    return () => {
      active = false;
      observer.disconnect();
    };
  }, [file.path, onMeasure]);

  const setButtonNode = useCallback(
    (node: HTMLButtonElement | null) => {
      onButtonRef(file.path, node);
    },
    [file.path, onButtonRef],
  );

  return (
    <li
      ref={itemRef}
      className={styles.fileListItem}
      style={{ top }}
      aria-setsize={totalCount}
      aria-posinset={index + 1}
    >
      <input
        type="checkbox"
        className={styles.fileCheckbox}
        checked={checked}
        disabled={selectionDisabled}
        onChange={() => onToggleCheck?.(file.path)}
        aria-label={t('changes.selectForAction', { path: file.path })}
      />
      <button
        ref={setButtonNode}
        type="button"
        className={`${styles.fileButton} ${
          selected ? styles.fileButtonSelected : ''
        }`}
        aria-pressed={selected}
        onClick={() => onSelect(file)}
        onFocus={() => onFocus(file.path)}
        onKeyDown={(event) => onKeyDown(event, index)}
        title={file.path}
      >
        <span className={styles.fileTopRow}>
          <span className={styles.fileName}>{name}</span>
          <span className={styles.badgeList}>
            {badges.map((badge) => (
              <span
                key={`${badge.scope}-${badge.status}`}
                className={styles.statusBadge}
                data-scope={badge.scope}
                data-status={badge.status}
              >
                <span className={styles.statusSymbol} aria-hidden="true">
                  {statusShortLabel(badge.status)}
                </span>
                {t('changes.fileStatus', {
                  scope: t(scopeLabelKey(badge.scope)),
                  status: t(statusLabelKey(badge.status)),
                })}
              </span>
            ))}
          </span>
        </span>
        <span className={styles.filePath}>{file.path}</span>
        {file.originalPath ? (
          <span className={styles.fileOldPath}>
            {file.originalPath} → {file.path}
          </span>
        ) : null}
      </button>
    </li>
  );
});
