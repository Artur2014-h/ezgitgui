import { listen, type UnlistenFn } from '@tauri-apps/api/event';

import type { GitOperationUpdatedEvent } from '../../types/ipc';
import { isGitOperationUpdatedEvent } from '../../types/ipc';

export const GIT_OPERATION_UPDATED_EVENT = 'git-operation-updated';

export async function subscribeGitOperationUpdated(
  handler: (payload: GitOperationUpdatedEvent) => void,
): Promise<UnlistenFn> {
  let disposed = false;
  let unlisten: UnlistenFn | undefined;
  unlisten = await listen<unknown>(GIT_OPERATION_UPDATED_EVENT, (event) => {
    if (!disposed && isGitOperationUpdatedEvent(event.payload)) {
      handler(event.payload);
    }
  });
  if (disposed) {
    unlisten();
    return () => undefined;
  }
  return () => {
    disposed = true;
    unlisten?.();
    unlisten = undefined;
  };
}
