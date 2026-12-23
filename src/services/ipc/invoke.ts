import { invoke } from '@tauri-apps/api/core';

import {
  createAppError,
  normalizeAppError,
} from '../../types/ipc';

export type ResponseGuard<T> = (value: unknown) => value is T;

export async function invokeCommand<T>(
  command: string,
  args: Record<string, unknown> | undefined,
  guard: ResponseGuard<T>,
): Promise<T> {
  try {
    const response = await invoke<unknown>(command, args);
    if (!guard(response)) {
      throw createAppError(
        'Internal',
        'INTERNAL_ERROR',
        'Received an invalid response from the backend.',
      );
    }
    return response;
  } catch (error) {
    throw normalizeAppError(error);
  }
}
