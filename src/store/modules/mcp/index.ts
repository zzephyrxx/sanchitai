/**
 * MCP 外部 AI 控制全局状态 store
 *
 * - 统一管理 MCP 开关、隐私保护、写入/删除权限、敏感证件子开关、Bearer Token 与审计日志
 * - 监听 Tauri 后端 sct-mcp-event 实时更新顶栏状态胶囊与审计抽屉
 * - 浏览器模式下提供轻量轮询，保证与桌面端实时同步
 */
import { computed, onScopeDispose, ref } from 'vue';
import { defineStore } from 'pinia';
import { getLastSyncedAt, listenTauriEvent, pullFromBridge, useDesktopBridge } from '@/utils/desktop-bridge';
import {
  clearMcpAudit,
  fetchMcpAudit,
  fetchMcpStatus,
  isMcpBackendAvailable,
  rollbackMcpSnapshot,
  rotateMcpToken,
  updateMcpConfig
} from '@/utils/mcp-bridge';
import type { McpAuditEntry, McpModuleKey, McpModuleNode, McpStatusInfo } from '@/utils/mcp-bridge';
import { SetupStoreId } from '@/enum';

export const useMcpStore = defineStore(SetupStoreId.Mcp, () => {
  const status = ref<McpStatusInfo | null>(null);
  const auditEntries = ref<McpAuditEntry[]>([]);
  const drawerVisible = ref(false);
  const loading = ref(false);
  const auditLoading = ref(false);
  const mutatingCount = ref(0);
  const rollingBackKey = ref<string | null>(null);

  let initialized = false;
  let disposed = false;
  let unlistenMcp: (() => void) | null = null;
  let browserPollTimer: number | null = null;
  let pollInFlight = false;
  let lastSeenAuditId = '';
  let statusSeq = 0;
  let mutationTail: Promise<void> = Promise.resolve();
  let pendingModulePatch: Partial<Record<McpModuleKey, boolean>> = {};
  let moduleFlushPromise: Promise<boolean> | null = null;

  const available = computed(() => isMcpBackendAvailable());
  const mutating = computed(() => mutatingCount.value > 0);
  const enabled = computed(() => Boolean(status.value?.enabled));
  const privacyProtection = computed(() => status.value?.privacyProtection ?? true);
  const allowWrite = computed(() => status.value?.allowWrite ?? true);
  const allowDelete = computed(() => Boolean(status.value?.allowDelete));
  const allowSensitivePii = computed(() => Boolean(status.value?.allowSensitivePii));
  const moduleCatalog = computed<McpModuleNode[]>(() => status.value?.moduleCatalog ?? []);
  const activeToolCount = computed(() => status.value?.toolCounts.active ?? 0);
  const totalToolCount = computed(() => status.value?.toolCounts.total ?? status.value?.toolCounts.advanced ?? 0);

  function commitStatus(info: McpStatusInfo) {
    statusSeq += 1;
    status.value = info;
    if (!info.latestAuditId) {
      auditEntries.value = [];
      lastSeenAuditId = '';
    } else {
      lastSeenAuditId = info.latestAuditId;
    }
  }

  function applyExternalStatus(info: McpStatusInfo) {
    commitStatus(info);
  }

  function enqueueMutation<T>(task: () => Promise<T>): Promise<T> {
    mutatingCount.value += 1;
    const run = mutationTail.then(task, task);
    mutationTail = run.then(
      () => undefined,
      () => undefined
    );
    return run.finally(() => {
      mutatingCount.value = Math.max(0, mutatingCount.value - 1);
    });
  }

  async function refreshStatus(): Promise<boolean> {
    if (!isMcpBackendAvailable()) return false;
    loading.value = true;
    const readSeq = statusSeq;
    try {
      const info = await fetchMcpStatus();
      if (disposed || readSeq !== statusSeq) return false;
      status.value = info;
      lastSeenAuditId = info.latestAuditId;
      return true;
    } catch {
      return false;
    } finally {
      loading.value = false;
    }
  }

  async function refreshAudit(limit = 120): Promise<boolean> {
    if (!isMcpBackendAvailable()) return false;
    auditLoading.value = true;
    try {
      const entries = await fetchMcpAudit(limit);
      if (disposed) return false;
      auditEntries.value = entries;
      lastSeenAuditId = entries[0]?.id ?? '';
      return true;
    } catch {
      return false;
    } finally {
      auditLoading.value = false;
    }
  }

  async function setEnabled(next: boolean): Promise<boolean> {
    if (mutating.value) return false;
    return enqueueMutation(async () => {
      try {
        commitStatus(await updateMcpConfig({ enabled: next }));
        window.$message?.success(next ? '已开启 MCP 服务' : '已关闭 MCP 服务');
        return true;
      } catch (err) {
        window.$message?.error((err as Error).message || '更新 MCP 开关失败');
        return false;
      }
    });
  }

  async function setPrivacyProtection(next: boolean): Promise<boolean> {
    if (mutating.value) return false;
    return enqueueMutation(async () => {
      try {
        commitStatus(await updateMcpConfig({ privacyProtection: next }));
        window.$message?.success(
          next
            ? '已开启隐私保护：自动隐藏成员姓名、证件、电话与私密正文'
            : '已关闭隐私保护：已开放成员姓名与个人台账协作（证件与手机号默认仍脱敏）'
        );
        return true;
      } catch (err) {
        window.$message?.error((err as Error).message || '更新隐私保护设置失败');
        return false;
      }
    });
  }

  async function setAllowWrite(next: boolean): Promise<boolean> {
    if (mutating.value) return false;
    return enqueueMutation(async () => {
      try {
        commitStatus(await updateMcpConfig({ allowWrite: next }));
        window.$message?.success(
          next ? '已允许 MCP 新增与修改数据（自动留底快照）' : '已切换为只读模式：MCP 仅可查询，无法修改或删除数据'
        );
        return true;
      } catch (err) {
        window.$message?.error((err as Error).message || '更新写入权限失败');
        return false;
      }
    });
  }

  async function setAllowDelete(next: boolean): Promise<boolean> {
    if (mutating.value) return false;
    return enqueueMutation(async () => {
      try {
        commitStatus(await updateMcpConfig({ allowDelete: next }));
        window.$message?.warning(
          next
            ? '已允许 MCP 执行安全删除（删除前仍会自动留底快照，随时可一键回滚）'
            : '已关闭 MCP 删除权限：外部 AI 无法删除台账或组织记录'
        );
        return true;
      } catch (err) {
        window.$message?.error((err as Error).message || '更新删除权限失败');
        return false;
      }
    });
  }

  function setModuleEnabled(key: McpModuleKey, next: boolean): Promise<boolean> {
    pendingModulePatch[key] = next;
    if (moduleFlushPromise) return moduleFlushPromise;
    moduleFlushPromise = enqueueMutation(async () => {
      let allOk = true;
      try {
        while (Object.keys(pendingModulePatch).length > 0) {
          const batch = pendingModulePatch;
          pendingModulePatch = {};
          try {
            commitStatus(await updateMcpConfig({ enabledModules: batch }));
          } catch (err) {
            allOk = false;
            window.$message?.error((err as Error).message || '更新功能模块开关失败');
          }
        }
      } finally {
        moduleFlushPromise = null;
      }
      return allOk;
    });
    return moduleFlushPromise;
  }

  async function setAllowSensitivePii(allow: boolean): Promise<boolean> {
    if (mutating.value) return false;
    return enqueueMutation(async () => {
      try {
        commitStatus(await updateMcpConfig({ allowSensitivePii: allow }));
        window.$message?.warning(
          allow ? '已放行读取完整身份证号与手机号，请注意所连 MCP 客户端的隐私范围' : '已恢复脱敏保护身份证号与手机号'
        );
        return true;
      } catch (err) {
        window.$message?.error((err as Error).message || '更新敏感字段开关失败');
        return false;
      }
    });
  }

  async function rotateToken(): Promise<boolean> {
    if (mutating.value) return false;
    return enqueueMutation(async () => {
      try {
        commitStatus(await rotateMcpToken());
        window.$message?.success('已重置 MCP 访问令牌（旧配置需同步更新新 Token）');
        return true;
      } catch (err) {
        window.$message?.error((err as Error).message || '重置 Token 失败');
        return false;
      }
    });
  }

  async function clearAudit(): Promise<boolean> {
    if (mutating.value) return false;
    return enqueueMutation(async () => {
      try {
        await clearMcpAudit();
        auditEntries.value = [];
        lastSeenAuditId = '';
        await refreshStatus();
        window.$message?.success('已清空 MCP 调用审计日志');
        return true;
      } catch (err) {
        window.$message?.error((err as Error).message || '清空审计日志失败');
        return false;
      }
    });
  }

  async function rollbackSnapshot(snapshotKey: string): Promise<boolean> {
    if (rollingBackKey.value) return false;
    rollingBackKey.value = snapshotKey;
    try {
      await rollbackMcpSnapshot(snapshotKey);
      const pulled = await pullFromBridge(true);
      await refreshStatus();
      await refreshAudit();
      window.dispatchEvent(new CustomEvent('sct-snapshots-updated'));
      if (pulled) {
        window.$message?.success('已回滚至该 MCP 操作执行前的本地快照，界面数据已即时恢复');
      } else {
        window.$message?.warning('本地快照文件已回滚，但界面数据刷新未完成，请手动刷新页面确认');
      }
      return true;
    } catch (err) {
      window.$message?.error((err as Error).message || '回滚快照失败');
      return false;
    } finally {
      rollingBackKey.value = null;
    }
  }

  function openAuditDrawer() {
    drawerVisible.value = true;
    void refreshStatus();
    void refreshAudit();
  }

  async function init() {
    if (initialized || disposed) return;
    initialized = true;

    const { runtimeMode } = useDesktopBridge();
    if (!isMcpBackendAvailable()) return;

    await refreshStatus();
    if (disposed) return;
    await refreshAudit();
    if (disposed) return;

    if (runtimeMode.value === 'tauri-desktop') {
      const unlisten = await listenTauriEvent<{ kind?: string; entry?: McpAuditEntry; status?: McpStatusInfo }>(
        'sct-mcp-event',
        payload => {
          if (payload.kind === 'config' && payload.status) {
            applyExternalStatus(payload.status);
          } else if (payload.kind === 'audit' && payload.entry) {
            const next = [payload.entry, ...auditEntries.value.filter(e => e.id !== payload.entry!.id)].slice(0, 120);
            auditEntries.value = next;
            lastSeenAuditId = payload.entry.id;
            if (payload.entry.mutated && payload.entry.ok) {
              window.$message?.info(`MCP 已执行：${payload.entry.summary}`, { duration: 3500 });
            }
          }
        }
      );
      if (disposed) {
        unlisten();
        return;
      }
      unlistenMcp = unlisten;
    } else if (runtimeMode.value === 'tauri-browser') {
      browserPollTimer = window.setInterval(() => {
        if (document.visibilityState !== 'visible' || pollInFlight || mutating.value) return;
        pollInFlight = true;
        const pollSeq = statusSeq;
        void (async () => {
          try {
            const info = await fetchMcpStatus();
            if (disposed || pollSeq !== statusSeq || mutating.value) return;
            status.value = info;
            if (info.syncUpdatedAt > getLastSyncedAt()) {
              await pullFromBridge(false);
            }
            if (!info.latestAuditId) {
              if (lastSeenAuditId || auditEntries.value.length > 0) {
                auditEntries.value = [];
                lastSeenAuditId = '';
              }
            } else if (info.latestAuditId !== lastSeenAuditId) {
              const ok = await refreshAudit();
              if (ok) {
                lastSeenAuditId = info.latestAuditId;
              }
            }
          } catch {
            /* ignore */
          } finally {
            pollInFlight = false;
          }
        })();
      }, 2500);
    }
  }

  onScopeDispose(() => {
    disposed = true;
    initialized = false;
    unlistenMcp?.();
    unlistenMcp = null;
    if (browserPollTimer !== null) {
      window.clearInterval(browserPollTimer);
      browserPollTimer = null;
    }
  });

  return {
    status,
    auditEntries,
    drawerVisible,
    loading,
    auditLoading,
    mutating,
    rollingBackKey,
    available,
    enabled,
    privacyProtection,
    allowWrite,
    allowDelete,
    allowSensitivePii,
    moduleCatalog,
    activeToolCount,
    totalToolCount,
    init,
    applyExternalStatus,
    refreshStatus,
    refreshAudit,
    setEnabled,
    setPrivacyProtection,
    setAllowWrite,
    setAllowDelete,
    setModuleEnabled,
    setAllowSensitivePii,
    rotateToken,
    clearAudit,
    rollbackSnapshot,
    openAuditDrawer
  };
});
