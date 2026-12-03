<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, watch } from 'vue';
import { NPopconfirm } from 'naive-ui';
import { MEMBER_TYPE_COLORS } from '@/constants/sanchitai';

defineOptions({ name: 'OrgMindmap' });

interface Props {
  members: Sct.Member[];
  committeeSlots: Sct.CommitteeRoleSlot[];
  partyGroupNames: string[];
}

const props = defineProps<Props>();

const emit = defineEmits<{
  openSlotDetail: [slot: Sct.CommitteeRoleSlot];
  addSlot: [];
  selectMember: [member: Sct.Member];
  addGroup: [];
  renameGroup: [groupName: string];
  deleteGroup: [groupName: string];
  commitGroupEdits: [updates: Array<{ memberId: string; group: string }>, onDone: (ok: boolean) => void];
}>();

const direction = ref<'horizontal' | 'vertical'>('horizontal');
const showGroups = ref(true);
const zoom = ref(100);

// ---------------- 支委会动态层级（书记常驻 + 0..N 副书记 + 0..N 委员） ----------------
const secretarySlot = computed<Sct.CommitteeRoleSlot>(
  () =>
    props.committeeSlots.find(s => s.level === 'secretary') ?? {
      id: 'slot-secretary',
      level: 'secretary',
      title: '书记',
      duty: '主持支部全面工作 · 召集支委会和党员大会',
      member_id: null
    }
);

const deputySlots = computed(() => props.committeeSlots.filter(s => s.level === 'deputy'));
const memberSlots = computed(() => props.committeeSlots.filter(s => s.level === 'committee'));

function memberById(id?: string | null): Sct.Member | undefined {
  if (!id) return undefined;
  return props.members.find(m => m.id === id);
}

// ---------------- 党小组编辑模式（草稿暂存 + 撤回一步 + 取消编辑） ----------------
const editGroupsMode = ref(false);
const stagedMemberGroups = ref<Record<string, string>>({});
const groupUndoStack = ref<Array<Record<string, string>>>([]);

const draggingMemberId = ref<string | null>(null);
const draggingMemberName = ref('');
const dragOverGroupId = ref<string | null>(null);
const dragPointer = reactive({ x: 0, y: 0 });
let groupDragOrigin: { x: number; y: number; member: Sct.Member } | null = null;
let suppressMemberClick = false;

function buildCurrentGroupMap(): Record<string, string> {
  const map: Record<string, string> = {};
  props.members.forEach(m => {
    map[m.id] = (m.group ?? '').trim();
  });
  return map;
}

const effectiveGroupOf = (member: Sct.Member): string => {
  if (editGroupsMode.value && Object.prototype.hasOwnProperty.call(stagedMemberGroups.value, member.id)) {
    return stagedMemberGroups.value[member.id];
  }
  return (member.group ?? '').trim();
};

const pendingGroupEditCount = computed(() => {
  if (!editGroupsMode.value) return 0;
  let count = 0;
  for (const m of props.members) {
    const orig = (m.group ?? '').trim();
    const cur = stagedMemberGroups.value[m.id] ?? orig;
    if (cur !== orig) count += 1;
  }
  return count;
});

function enterGroupEditMode() {
  stagedMemberGroups.value = buildCurrentGroupMap();
  groupUndoStack.value = [];
  editGroupsMode.value = true;
}

function undoLastGroupMove() {
  if (!groupUndoStack.value.length) return;
  const prev = groupUndoStack.value[groupUndoStack.value.length - 1];
  groupUndoStack.value = groupUndoStack.value.slice(0, -1);
  stagedMemberGroups.value = { ...prev };
}

function cancelGroupEditMode() {
  const hadChanges = pendingGroupEditCount.value > 0;
  cleanupGroupDrag();
  editGroupsMode.value = false;
  stagedMemberGroups.value = {};
  groupUndoStack.value = [];
  if (hadChanges) {
    window.$message?.info('已取消党小组编辑，未保存的调整已放弃');
  }
}

function finishGroupEditMode() {
  cleanupGroupDrag();
  const updates: Array<{ memberId: string; group: string }> = [];
  for (const m of props.members) {
    const orig = (m.group ?? '').trim();
    const next = (stagedMemberGroups.value[m.id] ?? orig).trim();
    if (next !== orig) {
      updates.push({ memberId: m.id, group: next });
    }
  }
  if (updates.length === 0) {
    editGroupsMode.value = false;
    stagedMemberGroups.value = {};
    groupUndoStack.value = [];
    return;
  }
  emit('commitGroupEdits', updates, ok => {
    if (ok) {
      editGroupsMode.value = false;
      stagedMemberGroups.value = {};
      groupUndoStack.value = [];
    }
  });
}

function stageMemberMove(memberId: string, targetGroupName: string) {
  const currentGroup = stagedMemberGroups.value[memberId] ?? (memberById(memberId)?.group ?? '').trim();
  const cleanTarget = targetGroupName.trim();
  if (currentGroup === cleanTarget) return;
  groupUndoStack.value = [...groupUndoStack.value, { ...stagedMemberGroups.value }];
  stagedMemberGroups.value = {
    ...stagedMemberGroups.value,
    [memberId]: cleanTarget
  };
}

/** 独立党小组分区数据：支持 0 个党小组（删空时不展示冗余的未分组大卡片） */
const hasAnyPartyGroups = computed(() => {
  if (props.partyGroupNames.some(n => n.trim().length > 0)) return true;
  return props.members.some(m => effectiveGroupOf(m).length > 0);
});

const partyGroupsView = computed(() => {
  if (!hasAnyPartyGroups.value) return [];

  const byGroup = new Map<string, Sct.Member[]>();
  props.partyGroupNames.forEach(name => {
    const clean = name.trim();
    if (clean && !byGroup.has(clean)) {
      byGroup.set(clean, []);
    }
  });
  const ungrouped: Sct.Member[] = [];
  props.members.forEach(m => {
    const key = effectiveGroupOf(m);
    if (!key) {
      ungrouped.push(m);
    } else {
      byGroup.set(key, [...(byGroup.get(key) ?? []), m]);
    }
  });

  const list = [...byGroup.entries()].map(([name, listMembers], index) => ({
    id: `group-${index}`,
    name,
    isUngrouped: false,
    members: listMembers
  }));
  if (ungrouped.length || editGroupsMode.value) {
    list.push({
      id: 'group-ungrouped',
      name: '未分组',
      isUngrouped: true,
      members: ungrouped
    });
  }
  return list;
});

watch(hasAnyPartyGroups, has => {
  if (!has && editGroupsMode.value) {
    editGroupsMode.value = false;
    stagedMemberGroups.value = {};
    groupUndoStack.value = [];
  }
});

watch(showGroups, visible => {
  if (!visible && editGroupsMode.value) {
    cleanupGroupDrag();
    editGroupsMode.value = false;
    stagedMemberGroups.value = {};
    groupUndoStack.value = [];
  }
});

// 编辑模式下支持 Ctrl/Cmd + Z 撤回一步
function onEditModeKeydown(e: KeyboardEvent) {
  if (!editGroupsMode.value || !showGroups.value) return;
  const tag = (e.target as HTMLElement | null)?.tagName;
  if (tag === 'INPUT' || tag === 'TEXTAREA') return;
  if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'z' && !e.shiftKey) {
    if (groupUndoStack.value.length > 0) {
      e.preventDefault();
      undoLastGroupMove();
    }
  }
}

function hitTestPartyGroup(x: number, y: number): { id: string; name: string; isUngrouped: boolean } | null {
  const el = document.elementFromPoint(x, y);
  const card = el?.closest?.('[data-party-group-id]') as HTMLElement | null;
  const gid = card?.dataset?.partyGroupId;
  if (!gid) return null;
  const found = partyGroupsView.value.find(g => g.id === gid);
  return found ? { id: found.id, name: found.name, isUngrouped: found.isUngrouped } : null;
}

function cleanupGroupDrag() {
  groupDragOrigin = null;
  draggingMemberId.value = null;
  draggingMemberName.value = '';
  dragOverGroupId.value = null;
  window.removeEventListener('pointermove', onGroupPointerMove);
  window.removeEventListener('pointerup', onGroupPointerUp);
  window.removeEventListener('pointercancel', cleanupGroupDrag);
  window.removeEventListener('keydown', onGroupDragKeydown);
}

function onGroupPointerMove(e: PointerEvent) {
  if (!groupDragOrigin) return;
  if (!draggingMemberId.value && Math.hypot(e.clientX - groupDragOrigin.x, e.clientY - groupDragOrigin.y) < 5) {
    return;
  }
  if (!draggingMemberId.value) {
    draggingMemberId.value = groupDragOrigin.member.id;
    draggingMemberName.value = groupDragOrigin.member.name;
    suppressMemberClick = true;
  }
  dragPointer.x = e.clientX;
  dragPointer.y = e.clientY;
  dragOverGroupId.value = hitTestPartyGroup(e.clientX, e.clientY)?.id ?? null;
}

function onGroupPointerUp(e: PointerEvent) {
  const memberId = draggingMemberId.value;
  const targetGrp = memberId ? hitTestPartyGroup(e.clientX, e.clientY) : null;
  cleanupGroupDrag();
  if (memberId && targetGrp) {
    stageMemberMove(memberId, targetGrp.isUngrouped ? '' : targetGrp.name);
  }
  if (suppressMemberClick) {
    setTimeout(() => {
      suppressMemberClick = false;
    }, 60);
  }
}

function onGroupDragKeydown(e: KeyboardEvent) {
  if (e.key === 'Escape') cleanupGroupDrag();
}

function handleMemberPointerDown(e: PointerEvent, member: Sct.Member) {
  if (!editGroupsMode.value || e.button !== 0) return;
  e.preventDefault();
  groupDragOrigin = { x: e.clientX, y: e.clientY, member };
  window.addEventListener('pointermove', onGroupPointerMove);
  window.addEventListener('pointerup', onGroupPointerUp);
  window.addEventListener('pointercancel', cleanupGroupDrag);
  window.addEventListener('keydown', onGroupDragKeydown);
}

// ---------------- SVG 贝塞尔连线动态测量（支持 0..N 副书记与 0..N 委员） ----------------
const canvasRef = ref<HTMLElement | null>(null);

interface EdgePath {
  id: string;
  d: string;
  x1: number;
  y1: number;
  x2: number;
  y2: number;
}

const edges = ref<EdgePath[]>([]);
const svgSize = ref({ width: 900, height: 360 });

function buildBezier(x1: number, y1: number, x2: number, y2: number, dir: 'horizontal' | 'vertical'): string {
  if (dir === 'horizontal') {
    const mx = x1 + (x2 - x1) * 0.5;
    return `M ${x1} ${y1} C ${mx} ${y1}, ${mx} ${y2}, ${x2} ${y2}`;
  }
  const my = y1 + (y2 - y1) * 0.5;
  return `M ${x1} ${y1} C ${x1} ${my}, ${x2} ${my}, ${x2} ${y2}`;
}

function measureEdges() {
  const container = canvasRef.value;
  if (!container) return;

  const scale = zoom.value / 100;
  const cRect = container.getBoundingClientRect();
  svgSize.value = {
    width: Math.max(container.scrollWidth, Math.round(cRect.width / scale)),
    height: Math.max(container.scrollHeight, Math.round(cRect.height / scale))
  };

  function getAnchor(nodeId: string, side: 'start' | 'end'): { x: number; y: number } | null {
    const el = container!.querySelector<HTMLElement>(`[data-node-id="${nodeId}"]`);
    if (!el) return null;
    const r = el.getBoundingClientRect();
    const left = (r.left - cRect.left) / scale;
    const top = (r.top - cRect.top) / scale;
    const width = r.width / scale;
    const height = r.height / scale;

    if (direction.value === 'horizontal') {
      return side === 'start' ? { x: left + width, y: top + height / 2 } : { x: left, y: top + height / 2 };
    }
    return side === 'start' ? { x: left + width / 2, y: top + height } : { x: left + width / 2, y: top };
  }

  const nextEdges: EdgePath[] = [];
  const pRootOut = getAnchor(`slot-${secretarySlot.value.id}`, 'start');

  if (deputySlots.value.length > 0) {
    // 1. 书记 -> 各副书记
    if (pRootOut) {
      deputySlots.value.forEach(dep => {
        const pDepIn = getAnchor(`slot-${dep.id}`, 'end');
        if (pDepIn) {
          nextEdges.push({
            id: `e-root-${dep.id}`,
            d: buildBezier(pRootOut.x, pRootOut.y, pDepIn.x, pDepIn.y, direction.value),
            x1: pRootOut.x,
            y1: pRootOut.y,
            x2: pDepIn.x,
            y2: pDepIn.y
          });
        }
      });
    }

    // 2. 副书记 -> 各委员（单副书记从其出口出发；多副书记先由各副书记出口汇入共享汇流点再分叉连向各委员）
    if (memberSlots.value.length > 0) {
      const depOuts = deputySlots.value
        .map(dep => ({ id: dep.id, pt: getAnchor(`slot-${dep.id}`, 'start') }))
        .filter((item): item is { id: string; pt: { x: number; y: number } } => Boolean(item.pt));
      if (depOuts.length > 0) {
        let origin: { x: number; y: number };
        if (depOuts.length === 1) {
          origin = depOuts[0].pt;
        } else {
          const avgX = depOuts.reduce((s, item) => s + item.pt.x, 0) / depOuts.length;
          const avgY = depOuts.reduce((s, item) => s + item.pt.y, 0) / depOuts.length;
          origin =
            direction.value === 'horizontal'
              ? { x: Math.max(...depOuts.map(item => item.pt.x)) + 16, y: avgY }
              : { x: avgX, y: Math.max(...depOuts.map(item => item.pt.y)) + 14 };
          depOuts.forEach(item => {
            nextEdges.push({
              id: `e-dep-bus-${item.id}`,
              d: buildBezier(item.pt.x, item.pt.y, origin.x, origin.y, direction.value),
              x1: item.pt.x,
              y1: item.pt.y,
              x2: origin.x,
              y2: origin.y
            });
          });
        }
        memberSlots.value.forEach(slot => {
          const target = getAnchor(`slot-${slot.id}`, 'end');
          if (target) {
            nextEdges.push({
              id: `e-dep-${slot.id}`,
              d: buildBezier(origin.x, origin.y, target.x, target.y, direction.value),
              x1: origin.x,
              y1: origin.y,
              x2: target.x,
              y2: target.y
            });
          }
        });
      }
    }
  } else if (pRootOut && memberSlots.value.length > 0) {
    // 无副书记岗位时，书记直接连向各委员
    memberSlots.value.forEach(slot => {
      const target = getAnchor(`slot-${slot.id}`, 'end');
      if (target) {
        nextEdges.push({
          id: `e-root-${slot.id}`,
          d: buildBezier(pRootOut.x, pRootOut.y, target.x, target.y, direction.value),
          x1: pRootOut.x,
          y1: pRootOut.y,
          x2: target.x,
          y2: target.y
        });
      }
    });
  }

  edges.value = nextEdges;
}

let resizeObserver: ResizeObserver | null = null;
let rafId: number | null = null;

function scheduleMeasure() {
  void nextTick(() => {
    if (rafId !== null) {
      cancelAnimationFrame(rafId);
    }
    rafId = requestAnimationFrame(() => {
      rafId = null;
      measureEdges();
    });
  });
}

onMounted(() => {
  scheduleMeasure();
  if (typeof ResizeObserver !== 'undefined' && canvasRef.value) {
    resizeObserver = new ResizeObserver(() => {
      measureEdges();
    });
    resizeObserver.observe(canvasRef.value);
  }
  window.addEventListener('resize', measureEdges);
  window.addEventListener('keydown', onEditModeKeydown);
});

onBeforeUnmount(() => {
  cleanupGroupDrag();
  if (rafId !== null) {
    cancelAnimationFrame(rafId);
    rafId = null;
  }
  resizeObserver?.disconnect();
  window.removeEventListener('resize', measureEdges);
  window.removeEventListener('keydown', onEditModeKeydown);
});

watch(
  [() => props.members, () => props.committeeSlots, direction, zoom],
  () => {
    scheduleMeasure();
  },
  { deep: true }
);
</script>

<template>
  <div class="mindmap-wrapper">
    <!-- 组织架构控制栏 -->
    <div
      class="mb-14px flex flex-wrap items-center justify-between gap-10px rounded-10px bg-[var(--sct-soft)] px-12px py-8px"
    >
      <div class="flex flex-wrap items-center gap-10px">
        <span class="flex items-center gap-6px text-12px font-bold text-[var(--sct-ink)]">
          <SvgIcon icon="lucide:git-fork" class="text-14px text-[var(--sct-accent)]" />
          排列方向
        </span>
        <div class="flex items-center gap-6px">
          <NButton
            size="tiny"
            :type="direction === 'horizontal' ? 'primary' : 'default'"
            :secondary="direction !== 'horizontal'"
            @click="direction = 'horizontal'"
          >
            <template #icon><SvgIcon icon="lucide:align-horizontal-space-around" /></template>
            横向展开
          </NButton>
          <NButton
            size="tiny"
            :type="direction === 'vertical' ? 'primary' : 'default'"
            :secondary="direction !== 'vertical'"
            @click="direction = 'vertical'"
          >
            <template #icon><SvgIcon icon="lucide:align-vertical-space-around" /></template>
            纵向展开
          </NButton>
        </div>
        <NDivider vertical />
        <NButton size="tiny" secondary type="primary" @click="emit('addSlot')">
          <template #icon><SvgIcon icon="lucide:user-plus" /></template>
          添加委员
        </NButton>
        <NDivider vertical />
        <span class="flex items-center gap-6px text-12px text-[var(--sct-muted)]">
          显示党小组
          <NSwitch v-model:value="showGroups" size="small" />
        </span>
      </div>

      <div class="flex items-center gap-10px">
        <span class="hidden text-12px text-[var(--sct-muted)] lg:inline">点击岗位卡片管理任职与职责</span>
        <div class="flex items-center gap-6px">
          <NButton size="tiny" secondary @click="zoom = Math.max(70, zoom - 10)">
            <template #icon><SvgIcon icon="lucide:zoom-out" /></template>
          </NButton>
          <NButton size="tiny" secondary @click="zoom = 100">{{ zoom }}%</NButton>
          <NButton size="tiny" secondary @click="zoom = Math.min(130, zoom + 10)">
            <template #icon><SvgIcon icon="lucide:zoom-in" /></template>
          </NButton>
        </div>
      </div>
    </div>

    <!-- 上半区：支委会组织架构树（书记 → 0..N 副书记 → 0..N 委员；所有操作收进点击卡片详情弹窗） -->
    <div class="mindmap-viewport">
      <div
        ref="canvasRef"
        class="mindmap-canvas"
        :class="direction === 'horizontal' ? 'mindmap-canvas--horizontal' : 'mindmap-canvas--vertical'"
        :style="{ transform: `scale(${zoom / 100})`, transformOrigin: 'top left' }"
      >
        <!-- SVG 贝塞尔连线底层 -->
        <svg
          class="mindmap-svg"
          :width="svgSize.width"
          :height="svgSize.height"
          :viewBox="`0 0 ${svgSize.width} ${svgSize.height}`"
        >
          <g v-for="edge in edges" :key="edge.id">
            <path
              :d="edge.d"
              fill="none"
              stroke="var(--sct-accent, #A81C24)"
              stroke-width="2"
              stroke-linecap="round"
              opacity="0.65"
            />
            <circle :cx="edge.x1" :cy="edge.y1" r="3.5" fill="var(--sct-accent, #A81C24)" />
            <circle :cx="edge.x2" :cy="edge.y2" r="3.5" fill="var(--sct-accent, #A81C24)" />
          </g>
        </svg>

        <!-- L1: 党支部书记（常驻） -->
        <div class="mindmap-level">
          <div
            :data-node-id="`slot-${secretarySlot.id}`"
            class="mm-node mm-node--root"
            :class="{ 'mm-node--empty': !memberById(secretarySlot.member_id) }"
            title="点击查看或管理岗位与任职人"
            @click="emit('openSlotDetail', secretarySlot)"
          >
            <div class="flex items-center gap-10px">
              <NAvatar
                round
                :size="40"
                :style="{ backgroundColor: 'var(--sct-accent, #A81C24)', color: '#fff', flexShrink: 0 }"
              >
                <span class="text-15px font-bold">
                  {{ memberById(secretarySlot.member_id)?.name.slice(0, 1) ?? '书' }}
                </span>
              </NAvatar>
              <div class="min-w-0 flex-1">
                <div class="flex flex-wrap items-center gap-6px">
                  <span class="text-14px font-bold text-[var(--sct-ink)]">
                    {{ memberById(secretarySlot.member_id)?.name ?? '待指派' }}
                  </span>
                  <NTag
                    size="tiny"
                    round
                    :color="{ color: 'var(--sct-accent, #A81C24)', textColor: '#fff' }"
                    :bordered="false"
                  >
                    {{ secretarySlot.title === '书记' ? '党支部书记' : secretarySlot.title }}
                  </NTag>
                </div>
                <div class="mt-3px text-11px leading-snug text-[var(--sct-muted)]">
                  {{ secretarySlot.duty || '点击配置岗位职责' }}
                </div>
              </div>
            </div>
            <div
              class="mt-8px flex items-center justify-between border-t border-[var(--sct-border)] pt-6px text-11px text-[var(--sct-muted)]"
            >
              <span>在册共 {{ members.length }} 人</span>
              <span>支委共 {{ committeeSlots.length }} 席</span>
            </div>
          </div>
        </div>

        <!-- L2: 副书记（按需显示，0 个时自动省略此列并由书记直连各委员） -->
        <div v-if="deputySlots.length > 0" class="mindmap-level mindmap-level--committee">
          <div
            v-for="slot in deputySlots"
            :key="slot.id"
            :data-node-id="`slot-${slot.id}`"
            class="mm-node"
            :class="{ 'mm-node--empty': !memberById(slot.member_id) }"
            title="点击查看或管理岗位与任职人"
            @click="emit('openSlotDetail', slot)"
          >
            <div class="flex items-center gap-10px">
              <NAvatar
                round
                :size="36"
                :style="{ backgroundColor: 'var(--sct-soft)', color: 'var(--sct-ink)', flexShrink: 0 }"
              >
                <span class="text-14px font-bold">
                  {{ memberById(slot.member_id)?.name.slice(0, 1) ?? '＋' }}
                </span>
              </NAvatar>
              <div class="min-w-0 flex-1">
                <div class="flex flex-wrap items-center gap-6px">
                  <span class="text-13px font-bold text-[var(--sct-ink)]">
                    {{ memberById(slot.member_id)?.name ?? '待指派' }}
                  </span>
                  <NTag size="tiny" :bordered="false">{{ slot.title }}</NTag>
                </div>
                <div class="mt-2px text-11px leading-snug text-[var(--sct-muted)]">
                  {{ slot.duty || '点击配置岗位职责' }}
                </div>
              </div>
            </div>
          </div>
        </div>

        <!-- L3: 各委员（有几个显示几个，完全动态增删） -->
        <div v-if="memberSlots.length > 0" class="mindmap-level mindmap-level--committee">
          <div
            v-for="slot in memberSlots"
            :key="slot.id"
            :data-node-id="`slot-${slot.id}`"
            class="mm-node mm-node--committee"
            :class="{ 'mm-node--empty': !memberById(slot.member_id) }"
            title="点击查看或管理岗位与任职人"
            @click="emit('openSlotDetail', slot)"
          >
            <div class="flex items-center gap-10px">
              <NAvatar
                round
                :size="32"
                :style="{ backgroundColor: 'var(--sct-soft)', color: 'var(--sct-ink)', flexShrink: 0 }"
              >
                <span class="text-13px font-bold">
                  {{ memberById(slot.member_id)?.name.slice(0, 1) ?? '＋' }}
                </span>
              </NAvatar>
              <div class="min-w-0 flex-1">
                <div class="flex flex-wrap items-center gap-5px">
                  <span class="text-13px font-bold text-[var(--sct-ink)]">
                    {{ memberById(slot.member_id)?.name ?? '待指派' }}
                  </span>
                  <NTag size="tiny" :bordered="false">{{ slot.title }}</NTag>
                </div>
                <div class="mt-2px text-11px leading-snug text-[var(--sct-muted)]">
                  {{ slot.duty || '点击配置岗位职责' }}
                </div>
              </div>
            </div>
          </div>
        </div>
      </div>
    </div>

    <!-- 下半独立分区：支部党小组（允许 0 个；编辑模式支持撤回一步、取消编辑与批量保存） -->
    <div
      v-if="showGroups"
      class="mt-16px rounded-12px border border-[var(--sct-border)] bg-[var(--sct-container)] p-14px"
    >
      <div
        class="flex flex-wrap items-center justify-between gap-8px"
        :class="hasAnyPartyGroups ? 'mb-12px border-b border-dashed border-[var(--sct-border)] pb-10px' : ''"
      >
        <div class="flex flex-wrap items-center gap-8px">
          <SvgIcon icon="lucide:users-round" class="text-15px text-[var(--sct-accent)]" />
          <span class="text-14px font-bold text-[var(--sct-ink)]">支部党小组</span>
          <NTag size="tiny" :bordered="false" round>
            {{
              hasAnyPartyGroups ? `共 ${partyGroupsView.filter(g => !g.isUngrouped).length} 个党小组` : '未设立党小组'
            }}
          </NTag>
          <span v-if="hasAnyPartyGroups" class="hidden text-12px text-[var(--sct-muted)] md:inline">
            {{
              editGroupsMode
                ? '拖拽人员标签到目标党小组调整分组，完成后点击保存（支持撤回与取消）'
                : '独立分区展示 · 点击组名右侧铅笔可改名，开启「编辑模式」可拖拽调整成员分组'
            }}
          </span>
        </div>

        <div class="flex flex-wrap items-center gap-6px">
          <template v-if="hasAnyPartyGroups && editGroupsMode">
            <NButton
              size="tiny"
              secondary
              :disabled="groupUndoStack.length === 0"
              title="撤回上一步拖动调整 (Ctrl/Cmd+Z)"
              @click="undoLastGroupMove"
            >
              <template #icon><SvgIcon icon="lucide:undo-2" /></template>
              撤回{{ groupUndoStack.length > 0 ? ` (${groupUndoStack.length})` : '' }}
            </NButton>
            <NButton size="tiny" quaternary @click="cancelGroupEditMode">
              <template #icon><SvgIcon icon="lucide:x" /></template>
              取消编辑
            </NButton>
            <NButton size="tiny" type="primary" @click="finishGroupEditMode">
              <template #icon><SvgIcon icon="lucide:check" /></template>
              完成编辑{{ pendingGroupEditCount > 0 ? ` (${pendingGroupEditCount})` : '' }}
            </NButton>
          </template>
          <template v-else>
            <NButton v-if="hasAnyPartyGroups" size="tiny" secondary @click="enterGroupEditMode">
              <template #icon><SvgIcon icon="lucide:arrow-left-right" /></template>
              编辑模式
            </NButton>
            <NButton size="tiny" secondary type="primary" @click="emit('addGroup')">
              <template #icon><SvgIcon icon="lucide:plus" /></template>
              新增党小组
            </NButton>
          </template>
        </div>
      </div>

      <!-- 0 个党小组：极简一行空状态说明，不铺满未分组人员卡片 -->
      <div
        v-if="!hasAnyPartyGroups"
        class="mt-10px flex items-center justify-between gap-10px rounded-8px bg-[var(--sct-soft)]/70 px-12px py-9px text-12px text-[var(--sct-muted)]"
      >
        <span>当前支部未设立党小组（按需设立，非必填）。如需按党小组划分成员，点击右上角「新增党小组」即可创建。</span>
      </div>

      <template v-else>
        <div
          v-if="editGroupsMode"
          class="mb-12px flex items-center gap-8px rounded-8px border border-dashed border-[var(--sct-accent)] bg-[var(--sct-soft)] px-12px py-7px text-12px text-[var(--sct-ink)]"
        >
          <SvgIcon icon="lucide:hand" class="shrink-0 text-14px text-[var(--sct-accent)]" />
          <span>
            已进入分组拖拽编辑模式：拖动人员卡片到目标党小组（含「未分组」）可实时预览，支持「撤回」上一步或「取消编辑」放弃改动，点击「完成编辑」统一保存。
          </span>
        </div>

        <div class="grid grid-cols-1 gap-12px sm:grid-cols-2 lg:grid-cols-3">
          <div
            v-for="grp in partyGroupsView"
            :key="grp.id"
            :data-party-group-id="grp.id"
            class="mm-group-card"
            :class="{
              'mm-group-card--editing': editGroupsMode,
              'mm-group-card--drop-active': editGroupsMode && dragOverGroupId === grp.id
            }"
          >
            <div class="mm-group-card__header">
              <span class="flex min-w-0 items-center gap-6px text-13px font-bold text-[var(--sct-ink)]">
                <span
                  class="inline-block size-7px shrink-0 rounded-full"
                  :style="{ background: grp.isUngrouped ? '#94a3b8' : 'var(--sct-accent, #A81C24)' }"
                />
                <span class="truncate">{{ grp.name }}</span>
              </span>
              <div class="flex shrink-0 items-center gap-4px">
                <NTag
                  v-if="editGroupsMode && dragOverGroupId === grp.id"
                  size="tiny"
                  type="primary"
                  :bordered="false"
                  round
                >
                  松手移入
                </NTag>
                <NTag size="tiny" :bordered="false" round>{{ grp.members.length }} 人</NTag>
                <NButton
                  v-if="!grp.isUngrouped && !editGroupsMode"
                  size="tiny"
                  quaternary
                  title="重命名党小组"
                  @click="emit('renameGroup', grp.name)"
                >
                  <template #icon><SvgIcon icon="lucide:pencil" class="text-12px" /></template>
                </NButton>
                <NPopconfirm v-if="!grp.isUngrouped && !editGroupsMode" @positive-click="emit('deleteGroup', grp.name)">
                  <template #trigger>
                    <NButton size="tiny" quaternary type="error" title="删除党小组">
                      <template #icon><SvgIcon icon="lucide:trash-2" class="text-12px" /></template>
                    </NButton>
                  </template>
                  确认删除「{{ grp.name }}」吗？（组内成员将移入「未分组」，不会删除人员）
                </NPopconfirm>
              </div>
            </div>

            <div v-if="!grp.members.length" class="py-10px text-center text-12px text-[var(--sct-muted)]">
              {{
                editGroupsMode
                  ? '将人员卡片拖动到此处即可加入该组'
                  : '暂无成员（可开启「编辑模式」拖拽分配或在人员页修改）'
              }}
            </div>
            <div v-else class="mm-group-card__members">
              <div
                v-for="m in grp.members"
                :key="m.id"
                class="mm-member-chip"
                :class="{
                  'mm-member-chip--draggable': editGroupsMode,
                  'mm-member-chip--dragging': draggingMemberId === m.id
                }"
                :title="
                  editGroupsMode
                    ? `按住拖动「${m.name}」到目标党小组`
                    : `${m.name}（${m.type}${m.role ? ` · ${m.role}` : ''}）`
                "
                @pointerdown="handleMemberPointerDown($event, m)"
                @click="!editGroupsMode && !suppressMemberClick && emit('selectMember', m)"
              >
                <SvgIcon v-if="editGroupsMode" icon="lucide:grip-vertical" class="text-12px text-[var(--sct-muted)]" />
                <span
                  class="inline-block size-7px flex-shrink-0 rounded-full"
                  :style="{ backgroundColor: MEMBER_TYPE_COLORS[m.type] ?? '#8a8f99' }"
                />
                <span class="font-semibold text-[var(--sct-ink)]">{{ m.name }}</span>
                <span v-if="m.role" class="text-10px font-semibold text-[var(--sct-accent)]">{{ m.role }}</span>
                <span v-else class="text-10px text-[var(--sct-muted)]">
                  {{ m.type.replace('入党', '').replace('党员', '') }}
                </span>
              </div>
            </div>
          </div>
        </div>
      </template>
    </div>

    <Teleport to="body">
      <div
        v-if="draggingMemberId"
        class="pointer-events-none fixed z-9999 inline-flex items-center gap-6px rounded-8px border border-[var(--sct-accent)] bg-[var(--sct-container)] px-12px py-6px text-12px font-bold text-[var(--sct-ink)] shadow-lg"
        :style="{ left: `${dragPointer.x + 12}px`, top: `${dragPointer.y + 12}px` }"
      >
        <SvgIcon icon="lucide:grip-vertical" class="text-13px text-[var(--sct-accent)]" />
        <span>{{ draggingMemberName }}</span>
        <span class="text-11px font-normal text-[var(--sct-muted)]">拖入目标党小组松手</span>
      </div>
    </Teleport>
  </div>
</template>

<style scoped>
.mindmap-viewport {
  width: 100%;
  overflow: auto;
  padding: 20px 16px;
  background: radial-gradient(var(--sct-border) 1px, transparent 1px);
  background-size: 18px 18px;
  border: 1px solid var(--sct-border);
  border-radius: var(--sct-radius, 12px);
  min-height: 300px;
}

.mindmap-canvas {
  position: relative;
  display: flex;
  min-width: max-content;
}

.mindmap-canvas--horizontal {
  flex-direction: row;
  align-items: center;
  gap: 64px;
  padding: 16px 24px;
}

.mindmap-canvas--vertical {
  flex-direction: column;
  align-items: center;
  gap: 50px;
  padding: 20px 16px;
}

.mindmap-svg {
  position: absolute;
  top: 0;
  left: 0;
  pointer-events: none;
  z-index: 0;
  overflow: visible;
}

.mindmap-level {
  position: relative;
  z-index: 1;
  display: flex;
  align-items: center;
  justify-content: center;
}

.mindmap-canvas--horizontal .mindmap-level--committee {
  flex-direction: column;
  align-items: stretch;
  gap: 14px;
}

.mindmap-canvas--vertical .mindmap-level--committee {
  flex-direction: row;
  flex-wrap: wrap;
  align-items: flex-start;
  justify-content: center;
  gap: 16px;
}

.mm-node {
  position: relative;
  z-index: 1;
  width: 244px;
  padding: 12px 14px;
  background: var(--sct-container);
  border: 1.5px solid var(--sct-border);
  border-radius: var(--sct-radius, 10px);
  box-shadow: 0 3px 12px rgba(0, 0, 0, 0.05);
  cursor: pointer;
  transition:
    transform 0.15s ease,
    box-shadow 0.15s ease,
    border-color 0.15s ease;
}

.mm-node:hover {
  transform: translateY(-2px);
  border-color: var(--sct-accent, #a81c24);
  box-shadow: 0 6px 18px color-mix(in srgb, var(--sct-accent, #a81c24) 14%, transparent);
}

.mm-node--root {
  width: 256px;
  border-color: var(--sct-accent, #a81c24);
  border-width: 2px;
}

.mm-node--committee {
  width: 258px;
}

.mm-node--empty {
  border-style: dashed;
}

.mm-group-card {
  padding: 12px 14px;
  background: var(--sct-soft);
  border: 1px solid var(--sct-border);
  border-radius: var(--sct-radius, 10px);
  transition:
    border-color 0.16s ease,
    background-color 0.16s ease,
    box-shadow 0.16s ease;
}

.mm-group-card--editing {
  border-style: dashed;
}

.mm-group-card--drop-active {
  border-color: var(--sct-accent, #a81c24);
  border-style: solid;
  background: var(--sct-container);
  box-shadow: 0 0 0 2px color-mix(in srgb, var(--sct-accent, #a81c24) 22%, transparent);
}

.mm-group-card__header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  margin-bottom: 10px;
  padding-bottom: 7px;
  border-bottom: 1px dashed var(--sct-border);
}

.mm-group-card__members {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.mm-member-chip {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 4px 9px;
  font-size: 12px;
  background: var(--sct-container);
  border: 1px solid var(--sct-border);
  border-radius: 6px;
  cursor: pointer;
  transition:
    border-color 0.15s ease,
    transform 0.15s ease,
    opacity 0.15s ease;
}

.mm-member-chip:hover {
  border-color: var(--sct-accent, #a81c24);
  transform: translateY(-1px);
}

.mm-member-chip--draggable {
  cursor: grab;
  user-select: none;
  border-style: dashed;
}

.mm-member-chip--draggable:active {
  cursor: grabbing;
}

.mm-member-chip--dragging {
  opacity: 0.42;
}
</style>
