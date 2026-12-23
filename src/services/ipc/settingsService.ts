import type {
  GetSettingsResponse,
  SettingsDto,
  UpdateSettingsRequest,
  UpdateSettingsResponse,
} from '../../types/ipc';
import {
  isGetSettingsResponse,
  isUpdateSettingsResponse,
} from '../../types/ipc';
import { invokeCommand } from './invoke';

export async function getSettings(): Promise<GetSettingsResponse> {
  return invokeCommand('settings_get', undefined, isGetSettingsResponse);
}

export async function updateSettings(
  settings: SettingsDto,
): Promise<UpdateSettingsResponse> {
  const request: UpdateSettingsRequest = { settings };
  return invokeCommand(
    'settings_update',
    { request },
    isUpdateSettingsResponse,
  );
}
