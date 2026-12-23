import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';

import { getSettings, updateSettings } from '../services/ipc/settingsService';
import type {
  AppError,
  GetSettingsResponse,
  SettingsDto,
  UpdateSettingsResponse,
} from '../types/ipc';
import { queryKeys } from './queryKeys';

export function useSettings() {
  return useQuery<GetSettingsResponse, AppError>({
    queryKey: queryKeys.settings,
    queryFn: getSettings,
    staleTime: 0,
    refetchOnMount: 'always',
    refetchOnWindowFocus: true,
    retry: false,
  });
}

export function useUpdateSettings() {
  const queryClient = useQueryClient();
  return useMutation<UpdateSettingsResponse, AppError, SettingsDto>({
    mutationFn: updateSettings,
    onSuccess: (response) => {
      const cached: GetSettingsResponse = { settings: response.settings };
      queryClient.setQueryData(queryKeys.settings, cached);
    },
  });
}
