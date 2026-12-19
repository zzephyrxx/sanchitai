<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue';
import { CHANGELOG_HISTORY, markChangelogSeen } from '@/constants/changelog';
import { useSctI18n } from '@/hooks/common/sct-i18n';

defineOptions({ name: 'ChangelogViewer' });

interface Props {
  /** 是否在弹窗中展示（弹窗可适当放宽滚动高度） */
  inModal?: boolean;
  /** 当外部打开时传入递增或布尔触发器重置到最新版本 */
  resetTrigger?: number | boolean;
}

const props = withDefaults(defineProps<Props>(), {
  inModal: false,
  resetTrigger: 0
});

const emit = defineEmits<{
  (e: 'close'): void;
}>();

const { bi } = useSctI18n();

/** 当前查看的版本索引：0 为最新版本，向右（+1）查看更早历史版本，向左（-1）回到更新版本 */
const currentIdx = ref(0);

onMounted(() => {
  markChangelogSeen();
});

watch(
  () => props.resetTrigger,
  () => {
    currentIdx.value = 0;
    markChangelogSeen();
  }
);

const currentRelease = computed(() => CHANGELOG_HISTORY[currentIdx.value] ?? CHANGELOG_HISTORY[0]);
const canPrevVersion = computed(() => currentIdx.value < CHANGELOG_HISTORY.length - 1);
const canNextVersion = computed(() => currentIdx.value > 0);

function goOlderVersion() {
  if (canPrevVersion.value) {
    currentIdx.value += 1;
  }
}

function goNewerVersion() {
  if (canNextVersion.value) {
    currentIdx.value -= 1;
  }
}
</script>

<template>
  <div class="flex flex-col gap-10px">
    <!-- 顶栏：当前版本 + 左右切换历史版本按钮 -->
    <div class="flex items-center justify-between border-b border-[var(--sct-border)] pb-8px">
      <div class="flex flex-wrap items-center gap-6px">
        <SvgIcon icon="lucide:sparkles" class="text-16px text-[var(--sct-accent)]" />
        <span class="text-14px font-bold text-[var(--sct-ink)]">{{ bi('更新内容', "What's New") }}</span>
        <NTag size="tiny" :type="currentIdx === 0 ? 'error' : 'default'" :bordered="false">
          {{ currentRelease.version }}
        </NTag>
        <NTag v-if="currentIdx === 0" size="tiny" type="success" :bordered="false" round class="text-10px">
          {{ bi('当前', 'Latest') }}
        </NTag>
        <span class="text-11px text-[var(--sct-muted)]">{{ currentRelease.date }}</span>
      </div>

      <div class="flex shrink-0 items-center gap-4px">
        <NButton
          size="tiny"
          quaternary
          :disabled="!canPrevVersion"
          :title="bi('查看上一版本', 'Older version')"
          @click="goOlderVersion"
        >
          <template #icon><SvgIcon icon="lucide:chevron-left" class="text-14px" /></template>
        </NButton>
        <span class="min-w-28px text-center font-mono text-11px text-[var(--sct-muted)]">
          {{ CHANGELOG_HISTORY.length - currentIdx }}/{{ CHANGELOG_HISTORY.length }}
        </span>
        <NButton
          size="tiny"
          quaternary
          :disabled="!canNextVersion"
          :title="bi('查看下一版本', 'Newer version')"
          @click="goNewerVersion"
        >
          <template #icon><SvgIcon icon="lucide:chevron-right" class="text-14px" /></template>
        </NButton>
      </div>
    </div>

    <!-- 版本更新条目 -->
    <div class="changelog-scroll flex flex-col gap-12px" :class="props.inModal ? 'changelog-scroll--modal' : ''">
      <div v-for="(sec, sIdx) in currentRelease.sections" :key="sec.titleZh || sIdx" class="flex flex-col gap-5px">
        <div
          v-if="sec.titleZh || sec.titleEn"
          class="flex items-center gap-5px text-12px font-semibold text-[var(--sct-ink)]"
        >
          <SvgIcon v-if="sec.icon" :icon="sec.icon" class="text-13px text-[var(--sct-accent)]" />
          <span>{{ bi(sec.titleZh || '', sec.titleEn || '') }}</span>
        </div>
        <ul
          class="m-0 flex flex-col text-12px leading-snug text-gray-600 dark:text-gray-300"
          :class="[
            sec.items.some(i => i.icon) ? 'list-none pl-4px' : 'pl-18px',
            sec.items.some(i => i.titleZh) ? 'gap-8px' : 'gap-5px'
          ]"
        >
          <li v-for="(item, idx) in sec.items" :key="idx" :class="item.icon ? 'flex items-start gap-7px' : ''">
            <SvgIcon
              v-if="item.icon"
              :icon="item.icon"
              class="mt-3px shrink-0 text-13px text-[var(--sct-accent)] opacity-85"
            />
            <div v-if="item.titleZh" class="min-w-0 flex-1">
              <div class="flex flex-wrap items-center gap-5px leading-snug">
                <strong class="text-12.5px font-semibold text-[var(--sct-ink)]">
                  {{ bi(item.titleZh, item.titleEn || item.titleZh) }}
                </strong>
                <NTag v-if="item.badge" size="tiny" type="warning" :bordered="false" round class="text-10px">
                  {{ item.badge }}
                </NTag>
              </div>
              <div class="mt-2px text-11.5px leading-relaxed text-[var(--sct-muted)]">
                <span class="align-middle">{{ bi(item.zh, item.en) }}</span>
                <NTooltip v-if="item.detailZh" trigger="hover" placement="top" :style="{ maxWidth: '320px' }">
                  <template #trigger>
                    <span class="changelog-more-pill ml-5px align-middle">
                      {{ bi('更多', 'More') }}
                    </span>
                  </template>
                  <div class="text-12px leading-relaxed">
                    {{ bi(item.detailZh, item.detailEn || item.detailZh) }}
                  </div>
                </NTooltip>
              </div>
            </div>
            <span v-else class="flex-1 leading-relaxed">
              <span class="align-middle">{{ bi(item.zh, item.en) }}</span>
              <NTag
                v-if="item.badge"
                size="tiny"
                type="warning"
                :bordered="false"
                round
                class="ml-5px align-middle text-10px"
              >
                {{ item.badge }}
              </NTag>
              <NTooltip v-if="item.detailZh" trigger="hover" placement="top" :style="{ maxWidth: '320px' }">
                <template #trigger>
                  <span class="changelog-more-pill ml-5px align-middle">
                    {{ bi('更多', 'More') }}
                  </span>
                </template>
                <div class="text-12px leading-relaxed">
                  {{ bi(item.detailZh, item.detailEn || item.detailZh) }}
                </div>
              </NTooltip>
            </span>
          </li>
        </ul>
      </div>
    </div>

    <!-- 底栏：快速跳回最新 + 关闭 -->
    <div class="flex items-center justify-between border-t border-[var(--sct-border)] pt-8px">
      <span class="text-11px text-[var(--sct-muted)]">
        {{
          currentIdx === 0
            ? bi('点击右上角 ‹ 可翻阅历史版本更新', 'Click ‹ to browse previous releases')
            : bi(`正在浏览历史版本 ${currentRelease.version}`, `Viewing historical release ${currentRelease.version}`)
        }}
      </span>
      <div class="flex items-center gap-6px">
        <NButton v-if="currentIdx !== 0" size="tiny" quaternary @click="currentIdx = 0">
          {{ bi('回到最新', 'Back to Latest') }}
        </NButton>
        <NButton size="tiny" type="primary" secondary @click="emit('close')">
          {{ bi('我知道了', 'Got it') }}
        </NButton>
      </div>
    </div>
  </div>
</template>

<style scoped>
.changelog-scroll {
  max-height: 420px;
  overflow-y: auto;
  padding-right: 4px;
}

.changelog-scroll--modal {
  max-height: 58vh;
}

.changelog-more-pill {
  display: inline-flex;
  align-items: center;
  padding: 0 5px;
  border-radius: 999px;
  font-size: 10px;
  font-weight: 500;
  color: var(--sct-accent, #a81c24);
  background: transparent;
  border: 1px dashed rgba(168, 28, 36, 0.38);
  cursor: help;
  transition: all 0.15s ease;
  white-space: nowrap;
}

.changelog-more-pill:hover {
  background: rgba(168, 28, 36, 0.08);
  border-style: solid;
}

:global(.dark) .changelog-more-pill {
  color: #fca5a5;
  border-color: rgba(248, 113, 113, 0.45);
}

:global(.dark) .changelog-more-pill:hover {
  background: rgba(239, 68, 68, 0.14);
}
</style>
