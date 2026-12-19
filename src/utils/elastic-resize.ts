/**
 * 通用弹性阻尼拖拽与松手回弹工具
 *
 * - 拖出 [min, max] 安全区间时，提供渐进橡皮筋阻尼感（不会死硬卡住，也不会无限拉穿布局）
 * - 松手后通过弹簧曲线平滑回弹至支持的最小/最大安全宽度
 */

export const ELASTIC_SPRING_TRANSITION = 'width 280ms cubic-bezier(0.22, 1.28, 0.36, 1)';

export function clampBounds(value: number, min: number, max: number): number {
  const safeMax = Math.max(min, max);
  if (!Number.isFinite(value)) return Math.round(min);
  return Math.round(Math.min(safeMax, Math.max(min, value)));
}

export function isOutOfBounds(value: number, min: number, max: number): boolean {
  const safeMax = Math.max(min, max);
  if (!Number.isFinite(value)) return true;
  return value < min || value > safeMax;
}

/**
 * 渐进橡皮筋阻尼映射：区间内 1:1 跟随，越界后以指数衰减产生弹性拉伸手感
 */
export function applyElasticBounds(raw: number, min: number, max: number, maxOverdraw = 42): number {
  if (!Number.isFinite(raw)) return Math.round(min);
  const safeMax = Math.max(min, max);
  const safeOverdraw = Number.isFinite(maxOverdraw) ? Math.max(0, maxOverdraw) : 0;
  if (raw < min) {
    const downOverdraw = Math.min(safeOverdraw, Math.max(0, min - 1));
    if (downOverdraw <= 0) return Math.round(min);
    const over = min - raw;
    const damped = downOverdraw * (1 - Math.exp(-over / (downOverdraw * 1.6)));
    return Math.round(min - damped);
  }
  if (raw > safeMax) {
    if (safeOverdraw <= 0) return Math.round(safeMax);
    const over = raw - safeMax;
    const damped = safeOverdraw * (1 - Math.exp(-over / (safeOverdraw * 1.6)));
    return Math.round(safeMax + damped);
  }
  return Math.round(raw);
}

/**
 * 弹簧过冲缓动函数（轻微回弹后落位）
 */
function easeOutBack(t: number): number {
  const c1 = 1.45;
  const c3 = c1 + 1;
  return 1 + c3 * (t - 1) ** 3 + c1 * (t - 1) ** 2;
}

/**
 * 驱动数值平滑弹性回弹（适用于响应式列宽等不依赖 CSS transition 的场景）
 */
export function animateNumericSnap(
  from: number,
  to: number,
  onFrame: (val: number) => void,
  onDone?: () => void,
  durationMs = 240
): () => void {
  const target = Math.round(to);
  const prefersReducedMotion =
    typeof window !== 'undefined' &&
    typeof window.matchMedia === 'function' &&
    window.matchMedia('(prefers-reduced-motion: reduce)').matches;

  if (
    !Number.isFinite(from) ||
    !Number.isFinite(to) ||
    Math.round(from) === target ||
    typeof window === 'undefined' ||
    !Number.isFinite(durationMs) ||
    durationMs <= 0 ||
    prefersReducedMotion
  ) {
    onFrame(target);
    onDone?.();
    return () => {};
  }

  let rafId = 0;
  let cancelled = false;
  const start = performance.now();

  const tick = (now: number) => {
    if (cancelled) return;
    const progress = Math.min(1, Math.max(0, (now - start) / durationMs));
    const eased = progress >= 1 ? 1 : easeOutBack(progress);
    const val = Math.round(from + (target - from) * eased);
    onFrame(val);
    if (progress < 1) {
      rafId = window.requestAnimationFrame(tick);
    } else {
      onFrame(target);
      onDone?.();
    }
  };

  rafId = window.requestAnimationFrame(tick);
  return () => {
    cancelled = true;
    if (rafId) window.cancelAnimationFrame(rafId);
  };
}
