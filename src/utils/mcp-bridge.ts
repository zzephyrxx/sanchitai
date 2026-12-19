/**
 * MCP 外部 AI 控制桥接客户端
 *
 * 自动路由至 Tauri 原生 IPC（桌面端）或本机 127.0.0.1 微服务（浏览器模式）。
 */
import { getLocalBridgeHeaders, invokeTauriCommand, useDesktopBridge } from '@/utils/desktop-bridge';

export interface McpEnabledModules {
  calendar: boolean;
  dashboard: boolean;
  ledger: boolean;
  ledgerMembers: boolean;
  ledgerMeetings: boolean;
  ledgerDevelopment: boolean;
  ledgerFees: boolean;
  ledgerTalks: boolean;
  ledgerPoints: boolean;
  ledgerVolunteer: boolean;
  ledgerTransfers: boolean;
  library: boolean;
  libraryKnowledge: boolean;
  libraryPolicy: boolean;
  libraryDocs: boolean;
  libraryBirthday: boolean;
  archive: boolean;
  structure: boolean;
}

export type McpModuleKey = keyof McpEnabledModules;

export interface McpToolSummary {
  name: string;
  title: string;
  summary: string;
  readOnly: boolean;
  destructive: boolean;
  requiresPrivacyOff: boolean;
  active: boolean;
}

interface McpModuleChildNode {
  key: McpModuleKey;
  scope: string;
  label: string;
  desc: string;
  enabled: boolean;
  workspaceEnabled: boolean;
  activeTools: number;
  totalTools: number;
  tools: McpToolSummary[];
}

export interface McpModuleNode {
  key: McpModuleKey | 'safety';
  scope: string;
  label: string;
  desc: string;
  enabled: boolean;
  workspaceEnabled: boolean;
  systemControlled?: boolean;
  activeTools: number;
  totalTools: number;
  tools: McpToolSummary[];
  children: McpModuleChildNode[];
}

export interface McpAuditEntry {
  id: string;
  timestamp: number;
  isoTime: string;
  transport: string;
  tier: string;
  toolName: string;
  summary: string;
  ok: boolean;
  mutated: boolean;
  snapshotKey?: string;
  error?: string;
  durationMs: number;
}

interface McpClientSnippets {
  httpUrl: string;
  executablePath: string;
  stdioArgs: string[];
  aiSetupPrompt: string;
  streamableHttpJson: string;
  streamableHttpCli: string;
  stdioJson: string;
  stdioCli: string;
}

export interface McpStatusInfo {
  ok: boolean;
  enabled: boolean;
  privacyProtection: boolean;
  allowSensitivePii: boolean;
  allowWrite: boolean;
  allowDelete: boolean;
  enabledModules: McpEnabledModules;
  token: string;
  appLockEnabled: boolean;
  appLockedNow: boolean;
  port: number;
  endpoint: string;
  protocolVersion: string;
  activeSseClients: number;
  toolCounts: {
    default: number;
    advanced: number;
    total: number;
    active: number;
  };
  moduleCatalog: McpModuleNode[];
  syncUpdatedAt: number;
  latestAuditId: string;
  recentAudit: McpAuditEntry[];
  snippets: McpClientSnippets;
}

export function isMcpBackendAvailable(): boolean {
  const { runtimeMode } = useDesktopBridge();
  return runtimeMode.value === 'tauri-desktop' || runtimeMode.value === 'tauri-browser';
}

async function callMcpApi<T extends { ok?: boolean; error?: string }>(
  tauriCmd: string,
  httpPath: string,
  method: 'GET' | 'POST',
  tauriArgs?: Record<string, unknown>,
  httpBody?: Record<string, unknown>,
  timeoutMs = 8000
): Promise<T> {
  const { runtimeMode, bridgeUrl } = useDesktopBridge();

  if (runtimeMode.value === 'tauri-desktop') {
    let res: T | null;
    try {
      res = await invokeTauriCommand<T>(tauriCmd, tauriArgs);
    } catch (err) {
      if (err instanceof Error) throw err;
      throw new Error(typeof err === 'string' && err.trim() ? err : 'MCP 操作失败', { cause: err });
    }
    if (!res) {
      throw new Error('桌面端 MCP 服务未就绪');
    }
    if (res.ok === false) {
      throw new Error(res.error || 'MCP 操作失败');
    }
    return res;
  }

  if (runtimeMode.value === 'tauri-browser' && bridgeUrl.value) {
    const controller = new AbortController();
    const timer = setTimeout(() => controller.abort(), timeoutMs);
    try {
      const init: RequestInit =
        method === 'POST'
          ? {
              method: 'POST',
              headers: getLocalBridgeHeaders(true),
              body: JSON.stringify(httpBody ?? {}),
              signal: controller.signal
            }
          : {
              method: 'GET',
              headers: getLocalBridgeHeaders(false),
              signal: controller.signal
            };
      const resp = await fetch(`${bridgeUrl.value}${httpPath}`, init);
      const json = (await resp.json().catch(() => null)) as T | null;
      if (!resp.ok || !json || json.ok === false) {
        throw new Error(json?.error || `MCP 管理请求失败（HTTP ${resp.status}）`);
      }
      return json;
    } catch (err) {
      if (err instanceof DOMException && err.name === 'AbortError') {
        throw new Error('MCP 服务请求超时，请确认三尺台桌面端运行正常', { cause: err });
      }
      throw err;
    } finally {
      clearTimeout(timer);
    }
  }

  throw new Error('当前为纯网页预览模式，MCP 外部 AI 控制需通过三尺台桌面版运行');
}

export async function fetchMcpStatus(): Promise<McpStatusInfo> {
  return callMcpApi<McpStatusInfo & { error?: string }>('mcp_get_status', '/__sct_api/mcp/status', 'GET');
}

export async function updateMcpConfig(patch: {
  enabled?: boolean;
  privacyProtection?: boolean;
  allowSensitivePii?: boolean;
  allowWrite?: boolean;
  allowDelete?: boolean;
  enabledModules?: Partial<McpEnabledModules>;
}): Promise<McpStatusInfo> {
  return callMcpApi<McpStatusInfo & { error?: string }>(
    'mcp_update_config',
    '/__sct_api/mcp/config',
    'POST',
    { patch },
    patch
  );
}

export async function rotateMcpToken(): Promise<McpStatusInfo> {
  return callMcpApi<McpStatusInfo & { error?: string }>(
    'mcp_rotate_token',
    '/__sct_api/mcp/rotate-token',
    'POST',
    undefined,
    {}
  );
}

export async function fetchMcpAudit(limit = 120): Promise<McpAuditEntry[]> {
  const safeLimit = Math.max(1, Math.min(300, Math.floor(limit) || 120));
  const res = await callMcpApi<{ ok?: boolean; entries?: McpAuditEntry[]; error?: string }>(
    'mcp_list_audit',
    `/__sct_api/mcp/audit?limit=${encodeURIComponent(String(safeLimit))}`,
    'GET',
    { limit: safeLimit }
  );
  return Array.isArray(res.entries) ? res.entries : [];
}

export async function clearMcpAudit(): Promise<void> {
  await callMcpApi<{ ok?: boolean; error?: string }>(
    'mcp_clear_audit',
    '/__sct_api/mcp/audit/clear',
    'POST',
    undefined,
    {}
  );
}

export async function rollbackMcpSnapshot(snapshotKey: string): Promise<number> {
  const res = await callMcpApi<{ ok?: boolean; updatedAt?: number; error?: string }>(
    'mcp_rollback_snapshot',
    '/__sct_api/mcp/rollback',
    'POST',
    { snapshotKey },
    { snapshotKey }
  );
  return res.updatedAt ?? 0;
}

export async function syncAppLockToBackend(
  enabled: boolean,
  locked: boolean,
  explicitDisable = false
): Promise<McpStatusInfo | null> {
  if (!isMcpBackendAvailable()) return null;
  try {
    return await callMcpApi<McpStatusInfo & { error?: string }>(
      'sync_applock_state',
      '/__sct_api/applock',
      'POST',
      { enabled, locked, explicitDisable },
      { enabled, locked, explicitDisable },
      2000
    );
  } catch {
    /* 应用锁同步失败不阻断界面解锁 */
    return null;
  }
}
