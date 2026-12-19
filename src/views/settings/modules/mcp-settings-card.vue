<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue';
import type { McpModuleKey, McpToolSummary } from '@/utils/mcp-bridge';
import { useMcpStore } from '@/store/modules/mcp';
import { useWorkDataStore } from '@/store/modules/work-data';
import { useSctI18n } from '@/hooks/common/sct-i18n';

defineOptions({ name: 'McpSettingsCard' });

interface Props {
  showDetails?: boolean;
}

const props = withDefaults(defineProps<Props>(), {
  showDetails: false
});

const mcpStore = useMcpStore();
const workStore = useWorkDataStore();
const { bi } = useSctI18n();

const SCOPE_TO_WORKSPACE_KEY: Record<string, Sct.OptionalModuleKey> = {
  calendar: 'calendar',
  archive: 'archive',
  structure: 'structure',
  'ledger.meetings': 'meetings',
  'ledger.development': 'development',
  'ledger.fees': 'fees',
  'ledger.talks': 'talks',
  'ledger.points': 'points',
  'ledger.volunteer': 'volunteer',
  'library.knowledge': 'knowledge',
  'library.policy': 'policy',
  'library.docs': 'docs',
  'library.birthday': 'birthday'
};

function isScopeWorkspaceEnabled(scope: string, backendFlag?: boolean): boolean {
  const wsMods = workStore.workspaceConfig.enabledModules;
  if (scope === 'library') {
    const anyLib = wsMods.knowledge || wsMods.policy || wsMods.docs || wsMods.birthday;
    return backendFlag === false ? false : anyLib;
  }
  const key = SCOPE_TO_WORKSPACE_KEY[scope];
  if (!key) return backendFlag !== false;
  return backendFlag !== false && wsMods[key] !== false;
}

const showToken = ref(false);
const showPromptPreview = ref(false);
const showManualConfig = ref(false);
const activeProtocolTab = ref<'http' | 'stdio'>('http');
const confirmPrivacyOffShow = ref(false);
const confirmSensitiveShow = ref(false);
const confirmDeleteShow = ref(false);
const expandedModules = reactive<Record<string, boolean>>({});
const expandedChildren = reactive<Record<string, boolean>>({});

const maskedToken = computed(() => {
  const tok = mcpStore.status?.token ?? '';
  if (!tok) return '—';
  if (showToken.value) return tok;
  if (tok.length <= 14) return '•'.repeat(Math.max(8, tok.length));
  return `${tok.slice(0, 8)}••••••••••••${tok.slice(-6)}`;
});

function maskSecretInText(text: string): string {
  const tok = mcpStore.status?.token ?? '';
  if (!text || !tok || showToken.value) return text;
  return text.split(tok).join(maskedToken.value);
}

const statusDotClass = computed(() => {
  if (!mcpStore.available || !mcpStore.enabled) return 'bg-[#94a3b8]';
  if (mcpStore.status?.appLockedNow) return 'bg-[#d97706]';
  return mcpStore.privacyProtection ? 'bg-[#16a34a]' : 'bg-[#d97706]';
});

const statusText = computed(() => {
  if (!mcpStore.available) return bi('仅桌面端可用', 'Desktop Only');
  if (!mcpStore.enabled) return bi('未开启', 'Off');
  if (mcpStore.status?.appLockedNow) return bi('应用锁暂停中', 'Paused (Locked)');
  if (!mcpStore.allowWrite) return bi('运行中 · 只读', 'Running · Read-only');
  return mcpStore.privacyProtection
    ? bi('运行中 · 隐私保护', 'Running · Privacy')
    : bi('运行中 · 完整模式', 'Running · Full');
});

function toggleModuleExpand(key: string) {
  expandedModules[key] = !expandedModules[key];
}

function toggleChildExpand(key: string) {
  expandedChildren[key] = !expandedChildren[key];
}

function handlePrivacySwitch(next: boolean) {
  if (mcpStore.mutating) return;
  if (!next) {
    confirmPrivacyOffShow.value = true;
    return;
  }
  void mcpStore.setPrivacyProtection(true);
}

async function confirmDisablePrivacy() {
  const ok = await mcpStore.setPrivacyProtection(false);
  if (ok) {
    confirmPrivacyOffShow.value = false;
  }
}

function handleSensitiveCheck(checked: boolean) {
  if (mcpStore.mutating) return;
  if (checked) {
    confirmSensitiveShow.value = true;
    return;
  }
  void mcpStore.setAllowSensitivePii(false);
}

async function confirmEnableSensitivePii() {
  const ok = await mcpStore.setAllowSensitivePii(true);
  if (ok) {
    confirmSensitiveShow.value = false;
  }
}

function handleDeleteSwitch(next: boolean) {
  if (mcpStore.mutating || !mcpStore.allowWrite) return;
  if (next) {
    confirmDeleteShow.value = true;
    return;
  }
  void mcpStore.setAllowDelete(false);
}

async function confirmEnableDelete() {
  const ok = await mcpStore.setAllowDelete(true);
  if (ok) {
    confirmDeleteShow.value = false;
  }
}

function handleModuleToggle(key: McpModuleKey | 'safety', val: boolean) {
  if (key === 'safety') return;
  void mcpStore.setModuleEnabled(key, val);
}

function toolModeLabel(tool: McpToolSummary): string {
  if (tool.destructive) return bi('需确认', 'Confirm');
  return tool.readOnly ? bi('只读', 'Read') : bi('读写', 'Write');
}

function toolModeTagType(tool: McpToolSummary): 'default' | 'info' | 'warning' {
  if (tool.destructive) return 'warning';
  return tool.readOnly ? 'default' : 'info';
}

function toolInactiveReason(tool: McpToolSummary, moduleEnabled: boolean, workspaceEnabled: boolean): string {
  if (!workspaceEnabled) return bi('软件模块未开启', 'Workspace module off');
  if (!mcpStore.allowWrite && !tool.readOnly) return bi('只读模式隐藏', 'Hidden in read-only');
  if (tool.name === 'delete_record_safe' && !mcpStore.allowDelete)
    return bi('需开启删除权限', 'Requires delete permission');
  if (!moduleEnabled) return bi('模块已关闭', 'Module off');
  if (tool.requiresPrivacyOff && mcpStore.privacyProtection) return bi('隐私保护隐藏', 'Hidden by privacy');
  return bi('未启用', 'Inactive');
}

function fallbackCopyText(text: string): boolean {
  if (typeof document === 'undefined') return false;
  const textarea = document.createElement('textarea');
  textarea.value = text;
  textarea.setAttribute('readonly', '');
  textarea.style.position = 'fixed';
  textarea.style.opacity = '0';
  textarea.style.pointerEvents = 'none';
  document.body.appendChild(textarea);
  textarea.select();
  try {
    return document.execCommand('copy');
  } catch {
    return false;
  } finally {
    document.body.removeChild(textarea);
  }
}

async function copyText(text: string, label: string) {
  if (!text) return;
  try {
    if (navigator.clipboard?.writeText) {
      await navigator.clipboard.writeText(text);
      window.$message?.success(`已复制${label}`);
      return;
    }
  } catch {
    /* fallback below */
  }
  if (fallbackCopyText(text)) {
    window.$message?.success(`已复制${label}`);
  } else {
    window.$message?.warning('剪贴板写入受限，请展开手动配置后复制');
  }
}

onMounted(() => {
  void mcpStore.refreshStatus();
});
</script>

<template>
  <div class="flex flex-col gap-16px" data-tour="settings-mcp">
    <!-- 顶部主开关卡 -->
    <NCard :bordered="false" class="settings-card">
      <div class="flex flex-wrap items-center justify-between gap-12px">
        <div class="min-w-0 flex-1">
          <div class="flex flex-wrap items-center gap-8px">
            <span class="text-15px font-semibold text-[var(--sct-ink)]">MCP</span>
            <span
              class="inline-flex items-center gap-5px rounded-full bg-[var(--sct-soft)] px-8px py-2px text-11.5px text-[var(--sct-muted)]"
            >
              <span class="h-6px w-6px rounded-full" :class="statusDotClass" />
              <span>{{ statusText }}</span>
            </span>
          </div>
          <div v-if="props.showDetails" class="mt-4px text-12px text-[var(--sct-muted)]">
            {{
              bi(
                '允许 WorkBuddy、Cursor、Claude 等外部 AI 工具协作本地工作台',
                'Connect WorkBuddy, Cursor, Claude, and other MCP tools locally'
              )
            }}
          </div>
        </div>

        <div class="flex shrink-0 items-center gap-10px">
          <NButton v-if="mcpStore.available" size="small" secondary @click="mcpStore.openAuditDrawer()">
            <template #icon><SvgIcon icon="lucide:history" /></template>
            {{ bi('调用记录', 'Activity Log') }}
          </NButton>
          <NSwitch
            v-if="mcpStore.available"
            :value="mcpStore.enabled"
            :loading="mcpStore.mutating"
            @update:value="v => mcpStore.setEnabled(v)"
          />
        </div>
      </div>

      <NAlert v-if="!mcpStore.available" type="info" :show-icon="false" class="mt-12px">
        {{
          bi(
            '当前为纯网页预览模式，需使用三尺台桌面版（macOS / Windows）才能开启本地 MCP 服务。',
            'Standalone web preview does not host a local MCP server. Use the desktop app to enable MCP.'
          )
        }}
      </NAlert>
    </NCard>

    <template v-if="mcpStore.available">
      <!-- 连接配置区（开启后显示） -->
      <NCard v-if="mcpStore.enabled && mcpStore.status" :bordered="false" class="settings-card">
        <div class="flex flex-col gap-12px">
          <!-- 一键让 AI 自动配置 -->
          <div class="flex flex-wrap items-center justify-between gap-12px">
            <div class="min-w-0 flex-1">
              <div class="text-14px font-semibold text-[var(--sct-ink)]">
                {{ bi('快速连接', 'Quick Setup') }}
              </div>
            </div>
            <NButton
              type="primary"
              size="small"
              @click="copyText(mcpStore.status.snippets.aiSetupPrompt, '给 AI 自动配置的提示词')"
            >
              <template #icon><SvgIcon icon="lucide:copy" /></template>
              {{ bi('一键复制给 AI 自动配置', 'Copy AI Setup Prompt') }}
            </NButton>
          </div>

          <div class="flex flex-wrap items-center gap-14px text-12px">
            <button
              type="button"
              class="cursor-pointer border-0 bg-transparent p-0 text-[var(--sct-muted)] transition-colors hover:text-[var(--sct-ink)]"
              @click="showPromptPreview = !showPromptPreview"
            >
              {{
                showPromptPreview ? bi('收起提示词预览', 'Hide prompt preview') : bi('预览提示词内容', 'Preview prompt')
              }}
            </button>
            <button
              type="button"
              class="cursor-pointer border-0 bg-transparent p-0 text-[var(--sct-muted)] transition-colors hover:text-[var(--sct-ink)]"
              @click="showManualConfig = !showManualConfig"
            >
              {{
                showManualConfig
                  ? bi('收起手动配置', 'Hide manual config')
                  : bi('手动配置（按 MCP 协议规范）', 'Manual configuration (by MCP spec)')
              }}
            </button>
          </div>

          <!-- 提示词预览（默认令牌打码） -->
          <div
            v-if="showPromptPreview"
            class="rounded-8px border border-[var(--sct-border)] bg-[var(--sct-soft)] p-10px"
          >
            <div class="mb-6px flex items-center justify-between text-11.5px text-[var(--sct-muted)]">
              <span>
                {{
                  bi(
                    '提示词预览（访问令牌已打码，复制时自动包含完整令牌）',
                    'Preview (token masked; Copy includes full token)'
                  )
                }}
              </span>
            </div>
            <pre
              class="m-0 max-h-220px overflow-auto whitespace-pre-wrap break-words font-mono text-11.5px leading-relaxed text-[var(--sct-ink)]"
              >{{ maskSecretInText(mcpStore.status.snippets.aiSetupPrompt) }}</pre>
          </div>

          <!-- 手动配置（折叠区，按 MCP 协议规范分类） -->
          <div
            v-if="showManualConfig"
            class="mt-2px flex flex-col gap-12px border-t border-[var(--sct-border)] pt-12px"
          >
            <NTabs v-model:value="activeProtocolTab" size="small" type="segment" animated>
              <NTabPane name="http" :tab="bi('Streamable HTTP（推荐）', 'Streamable HTTP')">
                <div class="mt-10px flex flex-col gap-10px">
                  <div class="text-12px leading-relaxed text-[var(--sct-muted)]">
                    {{
                      bi(
                        '实时联动桌面界面。适合腾讯 WorkBuddy、Cherry Studio、Trae、Qoder、Cursor、Antigravity、Claude Code 等支持 HTTP 协议的 AI 工具。',
                        'Live UI sync. Works with WorkBuddy, Cherry Studio, Trae, Qoder, Cursor, Antigravity, Claude Code, etc.'
                      )
                    }}
                  </div>

                  <div class="grid grid-cols-1 gap-8px sm:grid-cols-2">
                    <div class="rounded-8px border border-[var(--sct-border)] bg-[var(--sct-soft)] px-10px py-8px">
                      <div class="mb-4px text-11.5px text-[var(--sct-muted)]">{{ bi('服务地址', 'Endpoint URL') }}</div>
                      <div class="flex items-center gap-6px">
                        <code class="min-w-0 flex-1 truncate font-mono text-12px text-[var(--sct-ink)]">
                          {{ mcpStore.status.endpoint }}
                        </code>
                        <NButton size="tiny" quaternary @click="copyText(mcpStore.status.endpoint, '服务地址')">
                          {{ bi('复制', 'Copy') }}
                        </NButton>
                      </div>
                    </div>

                    <div class="rounded-8px border border-[var(--sct-border)] bg-[var(--sct-soft)] px-10px py-8px">
                      <div class="mb-4px text-11.5px text-[var(--sct-muted)]">
                        {{ bi('访问令牌 (Bearer Token)', 'Access Token') }}
                      </div>
                      <div class="flex items-center gap-4px">
                        <code class="min-w-0 flex-1 truncate font-mono text-12px text-[var(--sct-ink)]">
                          {{ maskedToken }}
                        </code>
                        <NButton size="tiny" quaternary @click="showToken = !showToken">
                          {{ showToken ? bi('隐藏', 'Hide') : bi('显示', 'Show') }}
                        </NButton>
                        <NButton size="tiny" quaternary @click="copyText(mcpStore.status.token, '访问令牌')">
                          {{ bi('复制', 'Copy') }}
                        </NButton>
                        <NPopconfirm @positive-click="mcpStore.rotateToken()">
                          <template #trigger>
                            <NButton size="tiny" quaternary :disabled="mcpStore.mutating">
                              {{ bi('重置', 'Rotate') }}
                            </NButton>
                          </template>
                          {{
                            bi(
                              '重置后旧令牌将立即失效，已配置的 AI 工具需同步更新。确认重置？',
                              'Rotate token? Existing clients must update.'
                            )
                          }}
                        </NPopconfirm>
                      </div>
                    </div>
                  </div>

                  <div>
                    <div class="mb-4px flex items-center justify-between text-12px text-[var(--sct-muted)]">
                      <span>{{ bi('通用 JSON 配置', 'Standard JSON') }}</span>
                      <NButton
                        size="tiny"
                        secondary
                        @click="copyText(mcpStore.status.snippets.streamableHttpJson, 'Streamable HTTP JSON 配置')"
                      >
                        <template #icon><SvgIcon icon="lucide:copy" /></template>
                        {{ bi('复制 JSON', 'Copy JSON') }}
                      </NButton>
                    </div>
                    <pre
                      class="m-0 overflow-x-auto rounded-8px border border-[var(--sct-border)] bg-[var(--sct-soft)] p-10px font-mono text-11.5px leading-relaxed text-[var(--sct-ink)]"
                      >{{ maskSecretInText(mcpStore.status.snippets.streamableHttpJson) }}</pre>
                  </div>

                  <div>
                    <div class="mb-4px flex items-center justify-between text-12px text-[var(--sct-muted)]">
                      <span>{{ bi('CLI 一行添加命令（如 Claude Code）', 'CLI Command') }}</span>
                      <NButton
                        size="tiny"
                        secondary
                        @click="copyText(mcpStore.status.snippets.streamableHttpCli, 'HTTP CLI 命令')"
                      >
                        <template #icon><SvgIcon icon="lucide:copy" /></template>
                        {{ bi('复制命令', 'Copy') }}
                      </NButton>
                    </div>
                    <pre
                      class="m-0 overflow-x-auto rounded-8px border border-[var(--sct-border)] bg-[var(--sct-soft)] p-9px font-mono text-11.5px text-[var(--sct-ink)]"
                      >{{ maskSecretInText(mcpStore.status.snippets.streamableHttpCli) }}</pre>
                  </div>
                </div>
              </NTabPane>

              <NTabPane name="stdio" :tab="bi('Stdio 本地命令（支持离线）', 'Stdio (Local CLI)')">
                <div class="mt-10px flex flex-col gap-10px">
                  <div class="text-12px leading-relaxed text-[var(--sct-muted)]">
                    {{
                      bi(
                        '桌面端运行时自动联动界面；未启动桌面端时也能离线直连本地数据（开启应用锁时需先解锁）。适合 Claude Desktop、腾讯 WorkBuddy（本地连接器）、Cherry Studio、Cursor、Trae 等支持本地命令行的 AI 工具。',
                        'Works online or offline when the desktop app is closed (respects App Lock). Compatible with Claude Desktop, WorkBuddy local connector, Cherry Studio, Cursor, Trae, etc.'
                      )
                    }}
                  </div>

                  <div>
                    <div class="mb-4px flex items-center justify-between text-12px text-[var(--sct-muted)]">
                      <span>{{ bi('通用 JSON 配置', 'Standard JSON') }}</span>
                      <NButton
                        size="tiny"
                        secondary
                        @click="copyText(mcpStore.status.snippets.stdioJson, 'Stdio JSON 配置')"
                      >
                        <template #icon><SvgIcon icon="lucide:copy" /></template>
                        {{ bi('复制 JSON', 'Copy JSON') }}
                      </NButton>
                    </div>
                    <pre
                      class="m-0 overflow-x-auto rounded-8px border border-[var(--sct-border)] bg-[var(--sct-soft)] p-10px font-mono text-11.5px leading-relaxed text-[var(--sct-ink)]"
                      >{{ mcpStore.status.snippets.stdioJson }}</pre>
                  </div>

                  <div>
                    <div class="mb-4px flex items-center justify-between text-12px text-[var(--sct-muted)]">
                      <span>{{ bi('CLI 一行添加命令', 'CLI Command') }}</span>
                      <NButton
                        size="tiny"
                        secondary
                        @click="copyText(mcpStore.status.snippets.stdioCli, 'Stdio CLI 命令')"
                      >
                        <template #icon><SvgIcon icon="lucide:copy" /></template>
                        {{ bi('复制命令', 'Copy') }}
                      </NButton>
                    </div>
                    <pre
                      class="m-0 overflow-x-auto rounded-8px border border-[var(--sct-border)] bg-[var(--sct-soft)] p-9px font-mono text-11.5px text-[var(--sct-ink)]"
                      >{{ mcpStore.status.snippets.stdioCli }}</pre>
                  </div>
                </div>
              </NTabPane>
            </NTabs>
          </div>
        </div>
      </NCard>

      <!-- 权限与安全开关 -->
      <NCard :bordered="false" class="settings-card">
        <div class="mb-10px text-14px font-semibold text-[var(--sct-ink)]">
          {{ bi('隐私与操作权限', 'Privacy & Permissions') }}
        </div>

        <div class="flex flex-col divide-y divide-[var(--sct-border)]">
          <!-- 隐私保护 -->
          <div class="pb-12px">
            <div class="flex items-center justify-between gap-12px">
              <div class="min-w-0 flex-1">
                <div class="text-13.5px font-medium text-[var(--sct-ink)]">
                  {{ bi('隐私保护', 'Privacy Protection') }}
                </div>
                <div v-if="props.showDetails" class="mt-2px text-12px text-[var(--sct-muted)]">
                  {{
                    bi(
                      '隐藏姓名、证件、电话、谈话与档案正文，仅返回汇总',
                      'Hides names, IDs, phones, talks & files; returns aggregates'
                    )
                  }}
                </div>
              </div>
              <NSwitch
                :value="mcpStore.privacyProtection"
                :loading="mcpStore.mutating"
                size="small"
                @update:value="handlePrivacySwitch"
              />
            </div>

            <!-- 关闭隐私保护后的高敏子勾选项 -->
            <div
              v-if="!mcpStore.privacyProtection"
              class="mt-10px flex flex-col gap-3px rounded-8px bg-[var(--sct-soft)] px-12px py-8px"
            >
              <NCheckbox
                :checked="mcpStore.allowSensitivePii"
                :disabled="mcpStore.mutating"
                @update:checked="handleSensitiveCheck"
              >
                <span class="text-12.5px text-[var(--sct-ink)]">
                  {{ bi('同时放行完整身份证号与手机号', 'Also allow unmasked ID card & phone numbers') }}
                </span>
              </NCheckbox>
              <div v-if="props.showDetails" class="pl-22px text-11.5px text-[var(--sct-muted)]">
                {{
                  bi(
                    '默认打码，仅建议在本地离线模型下临时勾选',
                    'Masked by default; use only with local offline models'
                  )
                }}
              </div>
            </div>
          </div>

          <!-- 允许修改数据 -->
          <div class="py-12px">
            <div class="flex items-center justify-between gap-12px">
              <div class="min-w-0 flex-1">
                <div class="text-13.5px font-medium text-[var(--sct-ink)]">
                  {{ bi('允许修改数据', 'Allow Data Modifications') }}
                </div>
                <div v-if="props.showDetails" class="mt-2px text-12px text-[var(--sct-muted)]">
                  {{
                    bi(
                      '关闭即只读；写入均自动快照并附带客户端确认提示',
                      'Off = read-only; writes auto-snapshot with client confirmation hints'
                    )
                  }}
                </div>
              </div>
              <NSwitch
                :value="mcpStore.allowWrite"
                :loading="mcpStore.mutating"
                size="small"
                @update:value="v => mcpStore.setAllowWrite(v)"
              />
            </div>
          </div>

          <!-- 允许删除数据（独立开关，默认关闭） -->
          <div class="pt-12px">
            <div class="flex items-center justify-between gap-12px">
              <div class="min-w-0 flex-1">
                <div class="flex flex-wrap items-center gap-6px">
                  <span class="text-13.5px font-medium text-[var(--sct-ink)]">
                    {{ bi('允许删除数据', 'Allow Safe Deletions') }}
                  </span>
                  <NTag v-if="!mcpStore.allowWrite" size="tiny" :bordered="false" round>
                    {{ bi('需先开启修改权限', 'Requires write permission') }}
                  </NTag>
                </div>
                <div v-if="props.showDetails" class="mt-2px text-12px text-[var(--sct-muted)]">
                  {{
                    bi(
                      '默认关闭；开启后才开放「通用安全删除」与移除党小组（删除前自动快照，硬删/清空仍永久禁止）',
                      'Off by default; gates safe record deletion & group removal (auto-snapshot still applies; wipes remain blocked)'
                    )
                  }}
                </div>
              </div>
              <NSwitch
                :value="mcpStore.allowWrite && mcpStore.allowDelete"
                :disabled="!mcpStore.allowWrite || mcpStore.mutating"
                :loading="mcpStore.mutating"
                size="small"
                @update:value="handleDeleteSwitch"
              />
            </div>
          </div>
        </div>
      </NCard>

      <!-- 菜单功能模块开关与接口一览 -->
      <NCard :bordered="false" class="settings-card">
        <div class="mb-10px flex flex-wrap items-center justify-between gap-8px">
          <div class="text-14px font-semibold text-[var(--sct-ink)]">
            {{ bi('开放功能', 'Enabled Modules') }}
          </div>
          <span v-if="mcpStore.status" class="font-mono text-12px text-[var(--sct-muted)]">
            <strong class="text-[var(--sct-ink)]">{{ mcpStore.activeToolCount }}</strong>
            / {{ mcpStore.totalToolCount }}
          </span>
        </div>

        <div
          v-if="!mcpStore.status"
          class="flex flex-wrap items-center justify-between gap-10px py-12px text-12.5px text-[var(--sct-muted)]"
        >
          <span>
            {{
              mcpStore.loading
                ? bi('正在读取本地 MCP 状态…', 'Loading local MCP status...')
                : bi('未能获取本地 MCP 状态', 'Failed to fetch local MCP status')
            }}
          </span>
          <NButton v-if="!mcpStore.loading" size="tiny" secondary @click="mcpStore.refreshStatus()">
            <template #icon><SvgIcon icon="lucide:refresh-cw" /></template>
            {{ bi('重试', 'Retry') }}
          </NButton>
        </div>

        <div v-else class="flex flex-col divide-y divide-[var(--sct-border)]">
          <div
            v-for="mod in mcpStore.moduleCatalog"
            :key="mod.key"
            class="py-9px first:pt-2px last:pb-2px"
            :class="{ 'opacity-60': !isScopeWorkspaceEnabled(mod.scope, mod.workspaceEnabled) }"
          >
            <!-- 一级模块行 -->
            <div class="flex items-center justify-between gap-10px">
              <button
                type="button"
                class="flex min-w-0 flex-1 cursor-pointer items-start gap-8px border-0 bg-transparent p-0 text-left"
                @click="toggleModuleExpand(mod.key)"
              >
                <SvgIcon
                  :icon="expandedModules[mod.key] ? 'lucide:chevron-down' : 'lucide:chevron-right'"
                  class="mt-3px shrink-0 text-14px text-[var(--sct-muted)]"
                />
                <div class="min-w-0 flex-1">
                  <div class="flex flex-wrap items-center gap-8px">
                    <span class="text-13.5px font-medium text-[var(--sct-ink)]">{{ mod.label }}</span>
                    <span class="font-mono text-11.5px text-[var(--sct-muted)]">
                      {{ isScopeWorkspaceEnabled(mod.scope, mod.workspaceEnabled) ? mod.activeTools : 0 }}/{{
                        mod.totalTools
                      }}
                    </span>
                    <NTag
                      v-if="!isScopeWorkspaceEnabled(mod.scope, mod.workspaceEnabled)"
                      size="tiny"
                      :bordered="false"
                      round
                    >
                      {{ bi('模块未开启', 'Module Off') }}
                    </NTag>
                  </div>
                  <div v-if="props.showDetails" class="mt-2px text-12px text-[var(--sct-muted)]">
                    {{
                      isScopeWorkspaceEnabled(mod.scope, mod.workspaceEnabled)
                        ? mod.desc
                        : bi('已在左下角「模块管理」关闭，不对外开放', 'Disabled in Module Manager; hidden from MCP')
                    }}
                  </div>
                </div>
              </button>

              <NTag
                v-if="mod.systemControlled"
                size="tiny"
                :type="mcpStore.allowWrite && mcpStore.allowDelete ? 'warning' : 'default'"
                :bordered="false"
                round
              >
                {{
                  mcpStore.allowWrite && mcpStore.allowDelete
                    ? bi('删除权限已开', 'Delete On')
                    : bi('由删除开关控制', 'Delete Switch')
                }}
              </NTag>
              <NSwitch
                v-else
                size="small"
                :value="isScopeWorkspaceEnabled(mod.scope, mod.workspaceEnabled) && mod.enabled"
                :disabled="!isScopeWorkspaceEnabled(mod.scope, mod.workspaceEnabled)"
                @update:value="v => handleModuleToggle(mod.key, v)"
              />
            </div>

            <!-- 展开内容：带子菜单（党务台账 / 党务资源） -->
            <div
              v-if="expandedModules[mod.key] && mod.children.length > 0"
              class="mt-8px ml-20px flex flex-col gap-6px border-l border-[var(--sct-border)] pl-12px"
            >
              <div
                v-for="child in mod.children"
                :key="child.key"
                class="rounded-8px bg-[var(--sct-soft)] px-10px py-7px"
                :class="{ 'opacity-60': !mod.enabled || !isScopeWorkspaceEnabled(child.scope, child.workspaceEnabled) }"
              >
                <div class="flex items-center justify-between gap-10px">
                  <button
                    type="button"
                    class="flex min-w-0 flex-1 cursor-pointer items-start gap-6px border-0 bg-transparent p-0 text-left"
                    @click="toggleChildExpand(child.key)"
                  >
                    <SvgIcon
                      :icon="expandedChildren[child.key] ? 'lucide:chevron-down' : 'lucide:chevron-right'"
                      class="mt-3px shrink-0 text-13px text-[var(--sct-muted)]"
                    />
                    <div class="min-w-0 flex-1">
                      <div class="flex flex-wrap items-center gap-6px">
                        <span class="text-12.5px font-medium text-[var(--sct-ink)]">{{ child.label }}</span>
                        <span class="font-mono text-11px text-[var(--sct-muted)]">
                          {{
                            mod.enabled && isScopeWorkspaceEnabled(child.scope, child.workspaceEnabled)
                              ? child.activeTools
                              : 0
                          }}/{{ child.totalTools }}
                        </span>
                        <NTag
                          v-if="!isScopeWorkspaceEnabled(child.scope, child.workspaceEnabled)"
                          size="tiny"
                          :bordered="false"
                          round
                        >
                          {{ bi('模块未开启', 'Module Off') }}
                        </NTag>
                        <NTag v-else-if="!mod.enabled" size="tiny" :bordered="false" round>
                          {{ bi('父模块已关闭', 'Parent Off') }}
                        </NTag>
                      </div>
                      <div v-if="props.showDetails" class="mt-1px text-11.5px text-[var(--sct-muted)]">
                        {{
                          isScopeWorkspaceEnabled(child.scope, child.workspaceEnabled)
                            ? child.desc
                            : bi('已在「模块管理」关闭，不对外开放', 'Disabled in Module Manager')
                        }}
                      </div>
                    </div>
                  </button>
                  <NSwitch
                    size="small"
                    :value="
                      mod.enabled && isScopeWorkspaceEnabled(child.scope, child.workspaceEnabled) && child.enabled
                    "
                    :disabled="!mod.enabled || !isScopeWorkspaceEnabled(child.scope, child.workspaceEnabled)"
                    @update:value="v => handleModuleToggle(child.key, v)"
                  />
                </div>

                <!-- 子菜单下的具体接口清单 -->
                <div
                  v-if="expandedChildren[child.key]"
                  class="mt-7px flex flex-col gap-5px border-t border-dashed border-[var(--sct-border)] pt-7px"
                >
                  <div
                    v-for="tool in child.tools"
                    :key="tool.name"
                    class="flex items-start justify-between gap-8px text-12px"
                    :class="
                      tool.active && isScopeWorkspaceEnabled(child.scope, child.workspaceEnabled)
                        ? 'text-[var(--sct-ink)]'
                        : 'opacity-55'
                    "
                  >
                    <div class="min-w-0 flex-1">
                      <div class="flex flex-wrap items-center gap-6px">
                        <span class="font-medium">{{ tool.title }}</span>
                        <NTag size="tiny" :bordered="false" :type="toolModeTagType(tool)">
                          {{ toolModeLabel(tool) }}
                        </NTag>
                        <span
                          v-if="!tool.active || !isScopeWorkspaceEnabled(child.scope, child.workspaceEnabled)"
                          class="text-11px text-[var(--sct-muted)]"
                        >
                          ·
                          {{
                            toolInactiveReason(
                              tool,
                              mod.enabled && child.enabled,
                              isScopeWorkspaceEnabled(child.scope, child.workspaceEnabled)
                            )
                          }}
                        </span>
                      </div>
                      <div v-if="props.showDetails" class="mt-1px text-11.5px text-[var(--sct-muted)]">
                        {{ tool.summary }}
                      </div>
                    </div>
                    <code v-if="props.showDetails" class="shrink-0 font-mono text-10.5px text-[var(--sct-muted)]">
                      {{ tool.name }}
                    </code>
                  </div>
                </div>
              </div>
            </div>

            <!-- 展开内容：无子菜单（台历 / 统计总览 / 档案柜 / 组织与流程） -->
            <div
              v-else-if="expandedModules[mod.key] && mod.tools.length > 0"
              class="mt-8px ml-20px flex flex-col gap-5px border-l border-[var(--sct-border)] pl-12px"
            >
              <div
                v-for="tool in mod.tools"
                :key="tool.name"
                class="flex items-start justify-between gap-8px rounded-6px bg-[var(--sct-soft)] px-10px py-6px text-12px"
                :class="
                  tool.active && isScopeWorkspaceEnabled(mod.scope, mod.workspaceEnabled)
                    ? 'text-[var(--sct-ink)]'
                    : 'opacity-55'
                "
              >
                <div class="min-w-0 flex-1">
                  <div class="flex flex-wrap items-center gap-6px">
                    <span class="font-medium">{{ tool.title }}</span>
                    <NTag size="tiny" :bordered="false" :type="toolModeTagType(tool)">
                      {{ toolModeLabel(tool) }}
                    </NTag>
                    <span
                      v-if="!tool.active || !isScopeWorkspaceEnabled(mod.scope, mod.workspaceEnabled)"
                      class="text-11px text-[var(--sct-muted)]"
                    >
                      ·
                      {{
                        toolInactiveReason(tool, mod.enabled, isScopeWorkspaceEnabled(mod.scope, mod.workspaceEnabled))
                      }}
                    </span>
                  </div>
                  <div v-if="props.showDetails" class="mt-1px text-11.5px text-[var(--sct-muted)]">
                    {{ tool.summary }}
                  </div>
                </div>
                <code v-if="props.showDetails" class="shrink-0 font-mono text-10.5px text-[var(--sct-muted)]">
                  {{ tool.name }}
                </code>
              </div>
            </div>
          </div>
        </div>

        <div
          v-if="props.showDetails"
          class="mt-10px border-t border-dashed border-[var(--sct-border)] pt-9px text-11.5px text-[var(--sct-muted)]"
        >
          {{
            bi(
              '写入前自动快照可回滚；清空数据、清空回收站与硬删成员永久禁止。',
              'Writes auto-snapshot; destructive wipes & hard-deletes remain permanently blocked.'
            )
          }}
        </div>
      </NCard>
    </template>
  </div>

  <!-- 关闭隐私保护确认弹窗 -->
  <NModal
    v-model:show="confirmPrivacyOffShow"
    preset="card"
    :title="bi('确认关闭隐私保护', 'Disable Privacy Protection')"
    class="max-w-92vw w-460px"
  >
    <div class="flex flex-col gap-10px text-13px leading-relaxed text-[var(--sct-ink)]">
      <NAlert type="warning" :bordered="false">
        {{
          bi(
            '关闭隐私保护后，已连接的 AI 工具将可读写成员姓名、党员发展个人材料、考勤/党费/谈话/积分/志愿/转接明细，以及提取档案柜文档文本。',
            'Disabling privacy protection grants connected AI tools access to member names, personal ledgers, and archive text.'
          )
        }}
      </NAlert>
      <ul class="m-0 list-disc pl-18px text-12.5px text-[var(--sct-muted)]">
        <li>
          {{
            bi('身份证号与手机号默认仍自动打码，不会暴露原文', 'ID cards and phone numbers remain masked by default')
          }}
        </li>
        <li>
          {{
            bi(
              '清空数据、清空回收站、硬删有台账成员始终禁止',
              'Destructive wipes and hard-deletes remain permanently blocked'
            )
          }}
        </li>
        <li>
          {{
            bi(
              '每次写入前自动留底快照，随时可在「调用记录」一键回滚',
              'Automatic pre-write snapshots allow one-click rollback anytime'
            )
          }}
        </li>
      </ul>
    </div>
    <template #footer>
      <div class="flex justify-end gap-8px">
        <NButton size="small" @click="confirmPrivacyOffShow = false">{{ bi('取消', 'Cancel') }}</NButton>
        <NButton size="small" type="warning" :loading="mcpStore.mutating" @click="confirmDisablePrivacy">
          {{ bi('确认关闭隐私保护', 'Confirm') }}
        </NButton>
      </div>
    </template>
  </NModal>

  <!-- 放行完整身份证号与手机号确认弹窗 -->
  <NModal
    v-model:show="confirmSensitiveShow"
    preset="card"
    :title="bi('确认放行完整身份证号与手机号', 'Allow Unmasked ID & Phone')"
    class="max-w-92vw w-460px"
  >
    <NAlert type="error" :bordered="false">
      {{
        bi(
          '勾选后，外部 AI 工具在查询花名册、导出全量报表或读取档案柜文本时，将可能获取到成员完整的身份证号与手机号原文。如非使用本机离线模型办理报送，建议保持关闭。',
          'Once checked, connected AI tools may read full ID numbers and phone numbers. Keep unchecked unless using a local offline model.'
        )
      }}
    </NAlert>
    <template #footer>
      <div class="flex justify-end gap-8px">
        <NButton size="small" @click="confirmSensitiveShow = false">{{ bi('保持脱敏', 'Keep Masked') }}</NButton>
        <NButton size="small" type="error" :loading="mcpStore.mutating" @click="confirmEnableSensitivePii">
          {{ bi('确认放行', 'Allow Unmasked') }}
        </NButton>
      </div>
    </template>
  </NModal>

  <!-- 开启删除权限确认弹窗 -->
  <NModal
    v-model:show="confirmDeleteShow"
    preset="card"
    :title="bi('确认允许 MCP 删除数据', 'Allow MCP to Delete Data')"
    class="max-w-92vw w-460px"
  >
    <div class="flex flex-col gap-10px text-13px leading-relaxed text-[var(--sct-ink)]">
      <NAlert type="warning" :bordered="false">
        {{
          bi(
            '开启后，外部 MCP 客户端将可调用「通用安全删除」删除单条台账记录，或在组织架构中移除党小组。',
            'When enabled, connected MCP clients can invoke safe single-record deletion and remove party groups.'
          )
        }}
      </NAlert>
      <ul class="m-0 list-disc pl-18px text-12.5px text-[var(--sct-muted)]">
        <li>
          {{
            bi(
              '每次删除前仍会自动生成本地快照，可随时在「调用记录」一键回滚',
              'Pre-delete local snapshots are created automatically for one-click rollback'
            )
          }}
        </li>
        <li>
          {{
            bi(
              '清空数据、清空回收站、硬删有台账成员仍永久禁止',
              'Wipes, empty-trash, and hard-deleting members with records remain permanently blocked'
            )
          }}
        </li>
        <li>
          {{
            bi(
              '关闭「允许修改数据」时会自动一并关闭删除权限',
              'Turning off data modifications automatically turns off delete permission too'
            )
          }}
        </li>
      </ul>
    </div>
    <template #footer>
      <div class="flex justify-end gap-8px">
        <NButton size="small" @click="confirmDeleteShow = false">{{ bi('保持关闭', 'Keep Off') }}</NButton>
        <NButton size="small" type="warning" :loading="mcpStore.mutating" @click="confirmEnableDelete">
          {{ bi('确认允许删除', 'Allow Deletions') }}
        </NButton>
      </div>
    </template>
  </NModal>
</template>
