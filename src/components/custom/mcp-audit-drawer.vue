<script setup lang="ts">
import { computed, ref } from 'vue';
import { useMcpStore } from '@/store/modules/mcp';
import { useSctI18n } from '@/hooks/common/sct-i18n';

defineOptions({ name: 'McpAuditDrawer' });

const mcpStore = useMcpStore();
const { bi } = useSctI18n();

const confirmPrivacyOffShow = ref(false);

const statusTagType = computed(() => {
  if (!mcpStore.enabled) return 'default';
  if (mcpStore.status?.appLockedNow) return 'warning';
  return !mcpStore.privacyProtection ? 'warning' : 'success';
});

const statusLabel = computed(() => {
  if (!mcpStore.enabled) return bi('已关闭', 'Stopped');
  if (mcpStore.status?.appLockedNow) return bi('应用锁暂停中', 'Paused (Locked)');
  if (!mcpStore.allowWrite) return bi('运行中 · 只读', 'Running · Read-Only');
  return mcpStore.privacyProtection
    ? bi('运行中 · 隐私保护', 'Running · Privacy')
    : bi('运行中 · 完整模式', 'Running · Full');
});

function handlePrivacySwitch(next: boolean) {
  if (!next) {
    confirmPrivacyOffShow.value = true;
    return;
  }
  void mcpStore.setPrivacyProtection(true);
}

async function confirmTurnOffPrivacy() {
  const ok = await mcpStore.setPrivacyProtection(false);
  if (ok) {
    confirmPrivacyOffShow.value = false;
  }
}

async function handleRefreshAudit() {
  await Promise.all([mcpStore.refreshStatus(), mcpStore.refreshAudit()]);
}

function transportLabel(transport: string): string {
  if (transport === 'http') return 'HTTP';
  if (transport === 'stdio') return 'Stdio';
  if (transport === 'stdio-offline') return bi('离线 Stdio', 'Offline Stdio');
  return transport;
}
</script>

<template>
  <NDrawer v-model:show="mcpStore.drawerVisible" width="min(520px, 92vw)" placement="right">
    <NDrawerContent :native-scrollbar="false" closable>
      <template #header>
        <div class="flex items-center gap-8px">
          <span class="font-bold">{{ bi('MCP 调用记录', 'MCP Activity') }}</span>
          <NTag size="tiny" :type="statusTagType" :bordered="false" round>{{ statusLabel }}</NTag>
        </div>
      </template>

      <div class="flex flex-col gap-14px">
        <!-- 顶部实时状态与急停面板 -->
        <div class="rounded-10px border border-[var(--sct-border)] bg-[var(--sct-soft)] p-12px">
          <div class="flex flex-wrap items-center justify-between gap-10px">
            <div class="flex flex-col gap-4px">
              <div class="text-12px text-[var(--sct-muted)]">
                {{ bi('已开放接口', 'Active Interfaces') }}：
                <strong class="font-mono text-[var(--sct-ink)]">{{ mcpStore.activeToolCount }}</strong>
                <span class="text-[var(--sct-muted)]">/ {{ mcpStore.totalToolCount }}</span>
              </div>
              <div class="text-11.5px text-[var(--sct-muted)]">
                {{ bi('证件与手机号：', 'ID & Phone: ') }}
                <strong class="text-[var(--sct-ink)]">
                  {{ mcpStore.allowSensitivePii ? bi('已放行完整值', 'Unmasked') : bi('已脱敏保护', 'Masked') }}
                </strong>
              </div>
            </div>

            <div class="flex flex-wrap items-center gap-8px">
              <NButton
                v-if="mcpStore.enabled"
                size="small"
                type="error"
                secondary
                :loading="mcpStore.mutating"
                @click="mcpStore.setEnabled(false)"
              >
                {{ bi('暂停服务', 'Pause') }}
              </NButton>
              <NButton
                v-else
                size="small"
                type="primary"
                :loading="mcpStore.mutating"
                @click="mcpStore.setEnabled(true)"
              >
                {{ bi('开启服务', 'Start') }}
              </NButton>
            </div>
          </div>

          <!-- 隐私与写入快捷开关 -->
          <div
            class="mt-10px flex flex-wrap items-center justify-between gap-10px border-t border-dashed border-[var(--sct-border)] pt-10px"
          >
            <div class="flex items-center gap-8px">
              <span class="text-12px text-[var(--sct-muted)]">{{ bi('隐私保护', 'Privacy') }}</span>
              <NSwitch
                size="small"
                :value="mcpStore.privacyProtection"
                :disabled="mcpStore.mutating"
                @update:value="handlePrivacySwitch"
              />
            </div>
            <div class="flex items-center gap-8px">
              <span class="text-12px text-[var(--sct-muted)]">{{ bi('允许修改数据', 'Allow Writes') }}</span>
              <NSwitch
                size="small"
                :value="mcpStore.allowWrite"
                :disabled="mcpStore.mutating"
                @update:value="v => mcpStore.setAllowWrite(v)"
              />
            </div>
          </div>
        </div>

        <!-- 审计日志工具栏 -->
        <div class="flex items-center justify-between">
          <div class="flex items-center gap-6px text-13px font-semibold text-[var(--sct-ink)]">
            <span>{{ bi('近期调用记录', 'Recent Calls') }}</span>
            <NTag size="tiny" :bordered="false" round>{{ mcpStore.auditEntries.length }}</NTag>
          </div>
          <div class="flex items-center gap-6px">
            <NButton
              size="tiny"
              secondary
              :loading="mcpStore.auditLoading || mcpStore.loading"
              @click="handleRefreshAudit"
            >
              {{ bi('刷新', 'Refresh') }}
            </NButton>
            <NPopconfirm v-if="mcpStore.auditEntries.length > 0" @positive-click="mcpStore.clearAudit()">
              <template #trigger>
                <NButton size="tiny" quaternary :disabled="mcpStore.mutating">{{ bi('清空', 'Clear') }}</NButton>
              </template>
              {{
                bi(
                  '确认清空历史调用记录？（不影响已保存的本地快照）',
                  'Clear call history? Local snapshots are preserved.'
                )
              }}
            </NPopconfirm>
          </div>
        </div>

        <!-- 日志列表 -->
        <div v-if="mcpStore.auditEntries.length === 0" class="py-36px text-center text-12.5px text-[var(--sct-muted)]">
          <div>{{ bi('暂无 MCP 调用记录', 'No MCP calls recorded yet') }}</div>
        </div>

        <div v-else class="flex flex-col gap-8px">
          <div
            v-for="item in mcpStore.auditEntries"
            :key="item.id"
            class="rounded-8px border border-[var(--sct-border)] bg-[var(--sct-card)] p-10px transition-colors"
          >
            <div class="flex items-start justify-between gap-8px">
              <div class="min-w-0 flex-1">
                <div class="flex flex-wrap items-center gap-5px">
                  <span
                    class="inline-block h-7px w-7px shrink-0 rounded-full"
                    :class="item.ok ? 'bg-[#16a34a]' : 'bg-[#dc2626]'"
                  />
                  <span class="font-mono text-12px font-semibold text-[var(--sct-ink)]">{{ item.toolName }}</span>
                  <NTag size="tiny" :bordered="false" :type="item.tier === 'advanced' ? 'warning' : 'success'">
                    {{ item.tier === 'advanced' ? bi('完整模式', 'Full') : bi('隐私保护', 'Privacy') }}
                  </NTag>
                  <NTag size="tiny" :bordered="false">{{ transportLabel(item.transport) }}</NTag>
                  <NTag v-if="item.mutated" size="tiny" type="info" :bordered="false">
                    {{ bi('已写入', 'Modified') }}
                  </NTag>
                </div>
                <div class="mt-5px text-12.5px leading-relaxed text-[var(--sct-ink)]">
                  {{ item.summary }}
                </div>
                <div v-if="item.error" class="mt-4px text-11.5px text-[#dc2626]">
                  {{ item.error }}
                </div>
                <div class="mt-5px flex flex-wrap items-center gap-10px text-11px text-[var(--sct-muted)]">
                  <span>{{ item.isoTime }}</span>
                  <span>{{ item.durationMs }} ms</span>
                </div>
              </div>

              <NPopconfirm v-if="item.snapshotKey" @positive-click="mcpStore.rollbackSnapshot(item.snapshotKey)">
                <template #trigger>
                  <NButton
                    size="tiny"
                    type="warning"
                    secondary
                    :disabled="Boolean(mcpStore.rollingBackKey) && mcpStore.rollingBackKey !== item.snapshotKey"
                    :loading="mcpStore.rollingBackKey === item.snapshotKey"
                  >
                    {{ bi('回滚', 'Rollback') }}
                  </NButton>
                </template>
                {{
                  bi(
                    '确认将全部台账数据回滚至该操作执行前的本地快照？（系统会自动再保留一份回滚前留底）',
                    'Rollback ledger data to the automatic snapshot taken right before this call?'
                  )
                }}
              </NPopconfirm>
            </div>
          </div>
        </div>
      </div>
    </NDrawerContent>
  </NDrawer>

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
            '关闭隐私保护后，外部 MCP 客户端将可读写成员姓名、党员发展个人材料、考勤/党费/谈话/积分/志愿/转接明细，以及提取档案柜文档文本。',
            'Disabling privacy protection lets connected AI tools access member names, personal ledgers, and archive text.'
          )
        }}
      </NAlert>
      <ul class="m-0 list-disc pl-18px text-12.5px text-[var(--sct-muted)]">
        <li>
          {{
            bi(
              '身份证号与手机号默认仍脱敏保护，不会暴露原始号码',
              'ID cards and phone numbers remain masked by default'
            )
          }}
        </li>
        <li>
          {{
            bi(
              '清空数据、清空回收站、硬删有台账成员始终禁止',
              'Destructive wipe, empty-trash, and hard-delete remain permanently blocked'
            )
          }}
        </li>
        <li>
          {{
            bi(
              '每次写入前自动生成本地快照，可随时一键回滚',
              'Every write creates a local rollback snapshot automatically'
            )
          }}
        </li>
      </ul>
    </div>
    <template #footer>
      <div class="flex justify-end gap-8px">
        <NButton size="small" @click="confirmPrivacyOffShow = false">{{ bi('取消', 'Cancel') }}</NButton>
        <NButton size="small" type="warning" :loading="mcpStore.mutating" @click="confirmTurnOffPrivacy">
          {{ bi('确认关闭隐私保护', 'Confirm') }}
        </NButton>
      </div>
    </template>
  </NModal>
</template>
