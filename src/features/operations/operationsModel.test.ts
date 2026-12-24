import { describe, expect, it } from 'vitest';

import { translate } from '../../i18n';
import type { AdmissionStateDto, ChangedFileDto } from '../../types/ipc';
import {
  admissionMessageKey,
  expandedUnstagePaths,
  isSelectableForWrite,
  isStageableFile,
  isStagedForCommit,
  isUnstageableFile,
} from './operationsModel';

function file(overrides: Partial<ChangedFileDto>): ChangedFileDto {
  return {
    path: 'file.txt',
    originalPath: null,
    indexStatus: 'none',
    worktreeStatus: 'none',
    ...overrides,
  };
}

describe('operationsModel', () => {
  it('classifies operation eligibility and rejects unmerged/type-changed paths', () => {
    const unstaged = file({ worktreeStatus: 'modified' });
    const staged = file({ indexStatus: 'modified' });
    const both = file({
      indexStatus: 'modified',
      worktreeStatus: 'modified',
    });
    const untracked = file({ worktreeStatus: 'untracked' });
    const unmerged = file({
      indexStatus: 'unmerged',
      worktreeStatus: 'unmerged',
    });
    const typeChanged = file({
      indexStatus: 'none',
      worktreeStatus: 'typeChanged',
    });
    expect(isStageableFile(unstaged)).toBe(true);
    expect(isUnstageableFile(unstaged)).toBe(false);
    expect(isStageableFile(staged)).toBe(false);
    expect(isUnstageableFile(staged)).toBe(true);
    expect(isStageableFile(both)).toBe(true);
    expect(isUnstageableFile(both)).toBe(true);
    expect(isSelectableForWrite(untracked)).toBe(true);
    expect(isSelectableForWrite(unmerged)).toBe(false);
    expect(isSelectableForWrite(typeChanged)).toBe(false);
    expect(isStagedForCommit(staged)).toBe(true);
    expect(isStagedForCommit(unmerged)).toBe(false);
  });

  it('expands staged rename pairs into both index paths', () => {
    const renamed = file({
      path: 'new name.txt',
      originalPath: 'old name.txt',
      indexStatus: 'renamed',
      worktreeStatus: 'none',
    });
    expect(isUnstageableFile(renamed)).toBe(true);
    expect(expandedUnstagePaths(renamed)).toEqual([
      'old name.txt',
      'new name.txt',
    ]);
  });

  it('maps every admission state to a human message without enum leakage', () => {
    const states: AdmissionStateDto[] = [
      'open',
      'blockedByUnconfirmed',
      'uncertainAdmission',
      'recovering',
      'starting',
      'closing',
    ];
    for (const locale of ['en', 'ru'] as const) {
      for (const state of states) {
        const message = translate(locale, admissionMessageKey(state));
        expect(message.length).toBeGreaterThan(0);
        expect(message).not.toContain('blockedByUnconfirmed');
        expect(message).not.toContain('uncertainAdmission');
        expect(message).not.toContain('UncertainAdmission');
        expect(message).not.toContain('BlockedByUnconfirmed');
        expect(message).not.toContain('Recovering');
        expect(message).not.toContain('Starting');
        expect(message).not.toContain('Closing');
      }
    }
  });
});
