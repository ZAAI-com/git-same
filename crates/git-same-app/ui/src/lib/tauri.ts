import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { confirm, open } from '@tauri-apps/plugin-dialog';
import type {
  AppConfigDto,
  AppConfigInput,
  ExtensionStatus,
  FullDiskAccessDto,
  MonitorAgentStatusDto,
  MonitorLaunchAgentStatusDto,
  ProviderDiscoveryDto,
  RequirementCheckDto,
  StatusSnapshot,
  SyncProgressPayload,
  WorkspaceDetailDto,
  WorkspaceInput,
  WorkspaceProviderDto,
  WorkspaceStructureDto,
  WorkspaceSummary,
} from './types';

export function listWorkspaces(): Promise<WorkspaceSummary[]> {
  return invoke('list_workspaces');
}

export function readAppConfig(): Promise<AppConfigDto> {
  return invoke('read_app_config');
}

export function ensureConfig(): Promise<AppConfigDto> {
  return invoke('ensure_config');
}

export function saveAppConfig(input: AppConfigInput): Promise<AppConfigDto> {
  return invoke('save_app_config', { input });
}

export function readWorkspace(workspaceId: string): Promise<WorkspaceDetailDto> {
  return invoke('read_workspace', { workspaceId });
}

export function saveWorkspace(input: WorkspaceInput): Promise<WorkspaceDetailDto> {
  return invoke('save_workspace', { input });
}

export function deleteWorkspace(workspaceId: string): Promise<WorkspaceSummary[]> {
  return invoke('delete_workspace', { workspaceId });
}

export function setDefaultWorkspace(
  workspaceId: string | null,
): Promise<WorkspaceSummary[]> {
  return invoke('set_default_workspace', { workspaceId });
}

export function checkRequirements(): Promise<RequirementCheckDto[]> {
  return invoke('check_requirements');
}

export function monitorStatus(): Promise<MonitorAgentStatusDto> {
  return invoke('monitor_status');
}

export function startMonitor(): Promise<MonitorAgentStatusDto> {
  return invoke('start_monitor');
}

export function stopMonitor(): Promise<MonitorAgentStatusDto> {
  return invoke('stop_monitor');
}

export function restartMonitor(): Promise<MonitorAgentStatusDto> {
  return invoke('restart_monitor');
}

export function monitorLaunchAgentStatus(): Promise<MonitorLaunchAgentStatusDto> {
  return invoke('monitor_launch_agent_status');
}

export function installMonitorLaunchAgent(): Promise<MonitorLaunchAgentStatusDto> {
  return invoke('install_monitor_launch_agent');
}

export function restartMonitorLaunchAgent(): Promise<MonitorLaunchAgentStatusDto> {
  return invoke('restart_monitor_launch_agent');
}

/** Restart only an already-installed monitor; never installs one implicitly. */
export function restartMonitorIfAgentInstalled(): Promise<MonitorAgentStatusDto> {
  return invoke('restart_monitor_if_agent_installed');
}

export function discoverProviderOrgs(
  provider: WorkspaceProviderDto,
): Promise<ProviderDiscoveryDto> {
  return invoke('discover_provider_orgs', { provider });
}

export function readWorkspaceStructure(
  workspaceId: string,
): Promise<WorkspaceStructureDto> {
  return invoke('read_workspace_structure', { workspaceId });
}

export function readStatus(): Promise<StatusSnapshot> {
  return invoke('read_status');
}

export function startSync(workspaceId: string): Promise<StatusSnapshot> {
  return invoke('start_sync', { workspaceId });
}

export function readExtensionStatus(): Promise<ExtensionStatus> {
  return invoke('extension_status');
}

export function enableFinderExtension(): Promise<ExtensionStatus> {
  return invoke('enable_finder_extension');
}

export function disableFinderExtension(): Promise<ExtensionStatus> {
  return invoke('disable_finder_extension');
}

export function readFullDiskAccess(): Promise<FullDiskAccessDto> {
  return invoke('full_disk_access_status');
}

export function openUrl(url: string): Promise<void> {
  return invoke('open_url', { url });
}

export async function chooseFolder(defaultPath?: string): Promise<string | null> {
  const selected = await open({
    directory: true,
    multiple: false,
    defaultPath,
  });
  return typeof selected === 'string' ? selected : null;
}

/**
 * Asks before a workspace is removed. Not `window.confirm`: the dialog plugin
 * replaces it with an async version, whose promise is always truthy.
 */
export function confirmWorkspaceRemoval(): Promise<boolean> {
  return confirm('Remove this workspace from Git-Same? Repository folders stay on disk.', {
    title: 'Remove workspace',
    kind: 'warning',
    okLabel: 'Remove',
    cancelLabel: 'Cancel',
  });
}

export function onStatusUpdated(callback: (snapshot: StatusSnapshot) => void) {
  return listen<StatusSnapshot>('status-updated', (event) => callback(event.payload));
}

export function onMonitorAgentUpdated(callback: (status: MonitorAgentStatusDto) => void) {
  return listen<MonitorAgentStatusDto>('monitor-agent-updated', (event) =>
    callback(event.payload),
  );
}

export function onSyncProgress(callback: (payload: SyncProgressPayload) => void) {
  return listen<SyncProgressPayload>('sync-progress', (event) => callback(event.payload));
}
