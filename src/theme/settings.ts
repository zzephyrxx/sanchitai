/** Default theme settings */
export const themeSettings: App.Theme.ThemeSetting = {
  themeScheme: 'light',
  grayscale: false,
  colourWeakness: false,
  recommendColor: false,
  // 全局默认主色统一为党建深红 #BC0000（深色模式在 theme store 中自动提亮为 #E03A3A）
  themePreset: 'default' as UnionKey.ThemePreset,
  themeColor: '#BC0000',
  themeRadius: 6,
  density: 'comfortable',
  fontConfig: {
    sans: 'system',
    heading: 'follow-sans',
    mono: 'ibm-plex',
    scale: 100
  },
  otherColor: {
    info: '#2080f0',
    success: '#52c41a',
    warning: '#faad14',
    error: '#d43030'
  },
  isInfoFollowPrimary: false,
  layout: {
    mode: 'vertical',
    scrollMode: 'content'
  },
  page: {
    // 简约优先：关闭页面切换动画（也避免非可见窗口/系统级 reduced motion 下过渡冻结）
    animate: false,
    animateMode: 'fade-slide'
  },
  header: {
    height: 56,
    breadcrumb: {
      visible: true,
      showIcon: true
    },
    multilingual: {
      visible: false
    },
    globalSearch: {
      visible: true
    },
    tools: {
      mcpStatus: true,
      openMode: false,
      branchBadge: true,
      identityBadge: true,
      fullscreen: false,
      themeSchema: true,
      themeConfig: false,
      changelog: false,
      appLock: true
    }
  },
  tab: {
    visible: false,
    cache: true,
    height: 44,
    mode: 'chrome',
    closeTabByMiddleClick: false
  },
  fixedHeaderAndTab: true,
  sider: {
    inverted: false,
    width: 220,
    collapsedWidth: 64,
    mixWidth: 90,
    mixCollapsedWidth: 64,
    mixChildMenuWidth: 200,
    autoSelectFirstMenu: false
  },
  footer: {
    visible: false,
    fixed: false,
    height: 48,
    right: true
  },
  watermark: {
    visible: false,
    text: '三尺台',
    enableUserName: false,
    enableTime: false,
    timeFormat: 'YYYY-MM-DD HH:mm'
  },
  tokens: {
    light: {
      colors: {
        container: 'rgb(255, 255, 255)',
        // 默认浅色背景参考 calendar-schedule：几乎纯白（原暖纸底移至纸感主题）
        layout: 'rgb(251, 251, 252)',
        inverted: 'rgb(26, 26, 28)',
        'base-text': 'rgb(43, 43, 43)'
      },
      boxShadow: {
        header: '0 1px 2px rgb(64, 40, 40, 0.05)',
        sider: '1px 0 4px 0 rgb(64, 40, 40, 0.04)',
        tab: '0 1px 2px rgb(64, 40, 40, 0.05)'
      }
    },
    dark: {
      colors: {
        // 深色参考 stylekit dashboard-charts：近黑蓝底 + 深灰蓝卡
        container: 'rgb(18, 22, 31)',
        layout: 'rgb(11, 14, 20)',
        inverted: 'rgb(22, 26, 36)',
        'base-text': 'rgb(232, 234, 240)'
      }
    }
  }
};

/**
 * Override theme settings
 *
 * If publish new version, use `overrideThemeSettings` to override certain theme settings
 */
export const overrideThemeSettings: Partial<App.Theme.ThemeSetting> = {};
