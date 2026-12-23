import type { GetAppInfoResponse } from '../../types/ipc';
import { isGetAppInfoResponse } from '../../types/ipc';
import { invokeCommand } from './invoke';

export async function getAppInfo(): Promise<GetAppInfoResponse> {
  return invokeCommand('app_get_info', undefined, isGetAppInfoResponse);
}
