import type { I18nKey } from '../../i18n/en';
import type { AdmissionStateDto, ChangedFileDto } from '../../types/ipc';

function hasUnsupportedStatus(file: ChangedFileDto): boolean {
  return (
    file.indexStatus === 'unmerged' ||
    file.worktreeStatus === 'unmerged' ||
    file.indexStatus === 'typeChanged' ||
    file.worktreeStatus === 'typeChanged'
  );
}

export function isStageableFile(file: ChangedFileDto): boolean {
  if (hasUnsupportedStatus(file)) {
    return false;
  }
  return (
    file.worktreeStatus === 'modified' ||
    file.worktreeStatus === 'deleted' ||
    file.worktreeStatus === 'untracked'
  );
}

export function isUnstageableFile(file: ChangedFileDto): boolean {
  if (hasUnsupportedStatus(file)) {
    return false;
  }
  const staged =
    file.indexStatus === 'modified' ||
    file.indexStatus === 'added' ||
    file.indexStatus === 'deleted' ||
    file.indexStatus === 'renamed';
  if (!staged) {
    return false;
  }
  if (file.indexStatus === 'renamed') {
    return Boolean(
      file.originalPath && file.originalPath !== file.path,
    );
  }
  return true;
}

export function isSelectableForWrite(file: ChangedFileDto): boolean {
  return isStageableFile(file) || isUnstageableFile(file);
}

export function isStagedForCommit(file: ChangedFileDto): boolean {
  return (
    file.indexStatus !== 'none' &&
    file.indexStatus !== 'unmerged' &&
    file.indexStatus !== 'typeChanged'
  );
}

export function expandedUnstagePaths(file: ChangedFileDto): string[] {
  if (!isUnstageableFile(file)) {
    return [];
  }
  if (
    file.indexStatus === 'renamed' &&
    file.originalPath &&
    file.originalPath !== file.path
  ) {
    return [file.originalPath, file.path];
  }
  return [file.path];
}

export function admissionMessageKey(state: AdmissionStateDto): I18nKey {
  switch (state) {
    case 'blockedByUnconfirmed':
      return 'operations.admission.blocked';
    case 'uncertainAdmission':
      return 'operations.admission.uncertain';
    case 'recovering':
      return 'operations.admission.recovering';
    case 'starting':
      return 'operations.admission.starting';
    case 'closing':
      return 'operations.admission.closing';
    case 'open':
      return 'operations.admission.open';
  }
}
