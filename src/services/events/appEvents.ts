import { listen, type UnlistenFn } from '@tauri-apps/api/event';

import type { SettingsUpdatedEvent } from '../../types/ipc';
import { isSettingsUpdatedEvent } from '../../types/ipc';

export const SETTINGS_UPDATED_EVENT = 'settings-updated';

export async function subscribeSettingsUpdated(
  handler: (payload: SettingsUpdatedEvent) => void,
): Promise<UnlistenFn> {
  let disposed = false;
  let unlisten: UnlistenFn | undefined;
  unlisten = await listen<unknown>(SETTINGS_UPDATED_EVENT, (event) => {
    if (!disposed && isSettingsUpdatedEvent(event.payload)) {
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
