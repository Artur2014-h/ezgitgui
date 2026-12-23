import { useEffect } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import type { UnlistenFn } from '@tauri-apps/api/event';

import { subscribeSettingsUpdated } from '../services/events/appEvents';
import { reportDiagnostic } from '../services/ipc/diagnosticsService';
import { queryKeys } from './queryKeys';

export function useAppEvents(): void {
  const queryClient = useQueryClient();

  useEffect(() => {
    let active = true;
    let unlisten: UnlistenFn | undefined;

    subscribeSettingsUpdated(() => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.settings });
    })
      .then((cleanup) => {
        if (active) {
          unlisten = cleanup;
        } else {
          cleanup();
        }
      })
      .catch((error: unknown) => {
        if (!active) {
          return;
        }
        void reportDiagnostic({
          level: 'warn',
          component: 'events',
          operation: 'settings-updated.subscribe',
          message:
            error instanceof Error
              ? error.message
              : 'Failed to subscribe to settings-updated',
          errorCode: 'FRONTEND_EVENT_ERROR',
        });
      });

    return () => {
      active = false;
      unlisten?.();
      unlisten = undefined;
    };
  }, [queryClient]);
}
