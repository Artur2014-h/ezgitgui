import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';

import { I18nProvider } from '../../i18n';
import type { HistoryCommitDto, HistoryRefDto } from '../../types/ipc';
import { CommitDetails } from './CommitDetails';

const oid = (value: number) => value.toString(16).padStart(40, '0');

function commit(value: number, subject: string): HistoryCommitDto {
  return {
    oid: oid(value),
    parents: [],
    authorName: 'Alice',
    authorEmail: 'alice@example.com',
    authorTimestamp: 1700000000 + value,
    committerName: 'Bob',
    committerEmail: 'bob@example.com',
    committerTimestamp: 1700001000 + value,
    subject,
    body: '',
  };
}

function branchRef(shortName: string, targetOid: string): HistoryRefDto {
  return {
    fullName: `refs/heads/${shortName}`,
    shortName,
    kind: 'branch',
    targetOid,
  };
}

function renderDetails(
  selected: HistoryCommitDto,
  refs: HistoryRefDto[],
  headOid: string | null,
) {
  return render(
    <I18nProvider locale="en">
      <CommitDetails commit={selected} refs={refs} headOid={headOid} />
    </I18nProvider>,
  );
}

describe('CommitDetails refs and HEAD badge', () => {
  it('shows HEAD badge and local refs for the HEAD commit with local refs', () => {
    const head = commit(3, 'HEAD commit');
    const main = branchRef('main', head.oid);

    renderDetails(head, [main], head.oid);

    expect(screen.getByText('HEAD')).toBeVisible();
    expect(screen.getByText('Branch: main')).toBeVisible();
    expect(
      screen.queryByText('No local refs at this commit'),
    ).not.toBeInTheDocument();
  });

  it('shows HEAD badge and no-refs notice for a detached HEAD without local refs', () => {
    const head = commit(3, 'Detached HEAD commit');

    renderDetails(head, [], head.oid);

    expect(screen.getByText('HEAD')).toBeVisible();
    expect(screen.getByText('No local refs at this commit')).toBeVisible();
  });

  it('hides HEAD badge and shows no-refs notice for a non-HEAD commit without local refs', () => {
    const selected = commit(2, 'Older commit');
    const headOid = oid(3);

    renderDetails(selected, [], headOid);

    expect(screen.queryByText('HEAD')).not.toBeInTheDocument();
    expect(screen.getByText('No local refs at this commit')).toBeVisible();
  });

  it('hides HEAD badge and shows local refs for a non-HEAD commit with local refs', () => {
    const selected = commit(2, 'Feature commit');
    const feature = branchRef('feature', selected.oid);
    const headOid = oid(3);

    renderDetails(selected, [feature], headOid);

    expect(screen.queryByText('HEAD')).not.toBeInTheDocument();
    expect(screen.getByText('Branch: feature')).toBeVisible();
    expect(
      screen.queryByText('No local refs at this commit'),
    ).not.toBeInTheDocument();
  });
});
