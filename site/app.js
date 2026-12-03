/**
 * 三尺台 · SanChiTai 发布页脚本
 * - 默认 / 电子纸双主题实时切换（同步切换全部实机预览图）
 * - 11 页实机预览切换 + 点击放大 Lightbox
 * - 系统识别 + GitHub Latest Release 一键直连下载最新版
 */

const REPO = 'zzephyrxx/sanchitai';
const RELEASES_LATEST_URL = `https://github.com/${REPO}/releases/latest`;
const THEME_STORAGE_KEY = 'sct-site-theme';

const SCREENS = {
  calendar: {
    title: '三尺台 — 台历与本月必办',
    caption: '台历排期与本月必办拖拽联动，日程进度一目了然。'
  },
  archive: {
    title: '三尺台 — 本地档案柜',
    caption: '按学期与月份三级归档，文档速览与安全回收全留本机。'
  },
  dashboard: {
    title: '三尺台 — 统计总览',
    caption: '待办提醒、五维健康雷达与年度积分仪表盘自动汇算。'
  },
  seatmap: {
    title: '三尺台 — 人员与座位图',
    caption: '实验室工位与会议座次直观落座，异常状态角标直显。'
  },
  timeline: {
    title: '三尺台 — 25 步 S 型时间线',
    caption: '标准成长节点逐项留痕，阶段材料齐备度一键核验。'
  },
  meetings: {
    title: '三尺台 — 例会考勤',
    caption: '按规范频次一键生成学期排期，考勤到会率自动计算。'
  },
  points: {
    title: '三尺台 — 60+40 年度积分',
    caption: '跨模块同步考勤与志愿草稿，彩色分段直观呈现考核构成。'
  },
  volunteer: {
    title: '三尺台 — 志愿时长台账',
    caption: '粘贴微信群接龙自动识别单人时长，导出双表脱敏公示单。'
  },
  talks: {
    title: '三尺台 — 谈心谈话',
    caption: '年度覆盖矩阵与超期未谈提醒，点击名册卡片快捷录入。'
  },
  docs: {
    title: '三尺台 — 14 套标准公文',
    caption: '套用即排，导出原生 .docx，版式对齐 GB/T 9704 标准。'
  },
  birthday: {
    title: '三尺台 — 周年纪念贺卡',
    caption: '中式书卷版式，名册快选与 A4 双面拼版直接打印。'
  }
};

let currentTheme = 'default';
let currentScreen = 'calendar';

const screenSrc = (screen, theme) => `./assets/screens/${screen}-${theme}.webp`;

/* --------------------------------------------------------------------------
   1. 双主题切换（同步切换实机画面）
   -------------------------------------------------------------------------- */

const applyTheme = theme => {
  currentTheme = theme === 'epaper' ? 'epaper' : 'default';
  document.documentElement.setAttribute('data-theme', currentTheme);

  const meta = document.getElementById('meta-theme-color');
  if (meta) {
    meta.setAttribute('content', currentTheme === 'epaper' ? '#f4f2ec' : '#fbfbfc');
  }

  document.querySelectorAll('.theme-btn').forEach(btn => {
    const active = btn.dataset.themeValue === currentTheme;
    btn.classList.toggle('is-active', active);
    btn.setAttribute('aria-pressed', String(active));
  });

  const previewImg = document.getElementById('preview-img');
  if (previewImg) {
    previewImg.src = screenSrc(currentScreen, currentTheme);
  }

  try {
    localStorage.setItem(THEME_STORAGE_KEY, currentTheme);
  } catch {
    // 隐私模式忽略本地存储异常
  }
};

const initTheme = () => {
  const initial = document.documentElement.getAttribute('data-theme') || 'default';
  applyTheme(initial);

  document.querySelectorAll('.theme-btn').forEach(btn => {
    btn.addEventListener('click', () => applyTheme(btn.dataset.themeValue));
  });
};

/* --------------------------------------------------------------------------
   2. 11 页预览切换 & Lightbox 放大
   -------------------------------------------------------------------------- */

const initPreviewTabs = () => {
  const tabs = document.querySelectorAll('[data-screen]');
  const previewImg = document.getElementById('preview-img');
  const titleEl = document.getElementById('preview-window-title');
  const captionEl = document.getElementById('preview-caption');

  tabs.forEach(tab => {
    tab.addEventListener('click', () => {
      const key = tab.dataset.screen;
      const meta = key ? SCREENS[key] : null;
      if (!key || !meta) return;
      currentScreen = key;

      tabs.forEach(t => {
        const active = t.dataset.screen === key;
        t.classList.toggle('is-active', active);
        t.setAttribute('aria-selected', String(active));
      });

      if (previewImg) previewImg.src = screenSrc(key, currentTheme);
      if (titleEl) titleEl.textContent = meta.title;
      if (captionEl) captionEl.textContent = meta.caption;
    });
  });
};

const initLightbox = () => {
  const box = document.getElementById('lightbox');
  const boxImg = document.getElementById('lightbox-img');
  if (!box || !boxImg) return;

  const close = () => {
    box.hidden = true;
    boxImg.src = '';
  };

  document.querySelectorAll('.is-zoomable').forEach(img => {
    img.addEventListener('click', () => {
      boxImg.src = img.currentSrc || img.src;
      boxImg.alt = img.alt;
      box.hidden = false;
    });
  });

  box.addEventListener('click', close);
  document.addEventListener('keydown', e => {
    if (e.key === 'Escape' && !box.hidden) close();
  });
};

/* --------------------------------------------------------------------------
   3. 系统识别 + GitHub Latest Release 一键直连下载最新版
   -------------------------------------------------------------------------- */

const detectPlatform = () => {
  const ua = navigator.userAgent.toLowerCase();
  if (ua.includes('mac os') || ua.includes('macintosh')) return 'mac';
  if (ua.includes('win')) return 'win';
  return 'other';
};

const fetchWithTimeout = async (url, options = {}, ms = 4000) => {
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), ms);
  try {
    return await fetch(url, { ...options, signal: controller.signal });
  } finally {
    clearTimeout(timer);
  }
};

const pickLatestRelease = async () => {
  const headers = { Accept: 'application/vnd.github+json' };
  const latestRes = await fetchWithTimeout(`https://api.github.com/repos/${REPO}/releases/latest`, { headers });
  if (latestRes.ok) return latestRes.json();

  const listRes = await fetchWithTimeout(`https://api.github.com/repos/${REPO}/releases?per_page=1`, { headers });
  if (listRes.ok) {
    const list = await listRes.json();
    if (Array.isArray(list) && list.length > 0) return list[0];
  }
  return null;
};

const applyDownloads = ({ version, macAsset, winAsset }) => {
  document.querySelectorAll('[data-dl-mac]').forEach(link => {
    link.href = macAsset?.browser_download_url || RELEASES_LATEST_URL;
  });

  document.querySelectorAll('[data-dl-win]').forEach(link => {
    link.href = winAsset?.browser_download_url || RELEASES_LATEST_URL;
  });

  const macVer = version ? `Apple Silicon · 最新 ${version}` : 'Apple Silicon · 最新版';
  const winVer = version ? `Windows x64 · 最新 ${version}` : 'Windows x64 · 最新版';

  document.querySelectorAll('[data-ver-mac]').forEach(el => {
    el.textContent = macVer;
  });
  document.querySelectorAll('[data-ver-win]').forEach(el => {
    el.textContent = winVer;
  });

  document.querySelectorAll('[data-ver-mac-full]').forEach(el => {
    el.textContent = version
      ? `最新版 ${version}${macAsset ? ` · ${macAsset.name}` : ''}`
      : '最新版 · 直连 GitHub Releases';
  });
  document.querySelectorAll('[data-ver-win-full]').forEach(el => {
    el.textContent = version
      ? `最新版 ${version}${winAsset ? ` · ${winAsset.name}` : ''}`
      : '最新版 · 直连 GitHub Releases';
  });
};

const initDownloads = () => {
  const platform = detectPlatform();
  const macCard = document.getElementById('card-macos');
  const winCard = document.getElementById('card-windows');
  const macBadge = document.getElementById('badge-mac');
  const winBadge = document.getElementById('badge-win');

  if (platform === 'mac') {
    macCard?.classList.add('is-detected');
    if (macBadge) macBadge.hidden = false;
  } else if (platform === 'win') {
    winCard?.classList.add('is-detected');
    if (winBadge) winBadge.hidden = false;
    document.querySelectorAll('[data-dl-mac]').forEach(el => {
      el.classList.replace('btn-primary', 'btn-secondary');
    });
    document.querySelectorAll('[data-dl-win]').forEach(el => {
      el.classList.replace('btn-secondary', 'btn-primary');
    });
  }

  const copyBtn = document.getElementById('copy-xattr-btn');
  const cmdEl = document.getElementById('xattr-cmd');
  copyBtn?.addEventListener('click', async () => {
    const text = cmdEl?.textContent || '';
    try {
      await navigator.clipboard.writeText(text);
      copyBtn.textContent = '已复制';
      setTimeout(() => {
        copyBtn.textContent = '复制';
      }, 1800);
    } catch {
      copyBtn.textContent = '请手动复制';
    }
  });

  pickLatestRelease()
    .then(data => {
      if (!data) {
        applyDownloads({ version: '', macAsset: null, winAsset: null });
        return;
      }
      const assets = Array.isArray(data.assets) ? data.assets : [];
      const macAsset = assets.find(a => /\.dmg$/i.test(a.name));
      const winAsset =
        assets.find(a => /setup\.exe$/i.test(a.name)) ||
        assets.find(a => /\.exe$/i.test(a.name)) ||
        assets.find(a => /\.msi$/i.test(a.name));

      applyDownloads({ version: data.tag_name || '', macAsset, winAsset });
    })
    .catch(() => {
      applyDownloads({ version: '', macAsset: null, winAsset: null });
    });
};

initTheme();
initPreviewTabs();
initLightbox();
initDownloads();
