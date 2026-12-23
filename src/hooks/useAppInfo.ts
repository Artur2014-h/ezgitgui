import { useQuery } from '@tanstack/react-query';

import { getAppInfo } from '../services/ipc/appService';
import type { AppError, GetAppInfoResponse } from '../types/ipc';
import { queryKeys } from './queryKeys';

export function useAppInfo() {
  return useQuery<GetAppInfoResponse, AppError>({
    queryKey: queryKeys.appInfo,
    queryFn: getAppInfo,
    staleTime: Number.POSITIVE_INFINITY,
    retry: false,
  });
}
