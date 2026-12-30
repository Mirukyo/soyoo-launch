import React, { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { getCurrentWindow } from '@tauri-apps/api/window';
import {
  ArrowUpToLine,
  Briefcase,
  ChevronLeft,
  ChevronRight,
  Copy,
  Eye,
  EyeOff,
  FolderOpen,
  FolderPlus,
  Gamepad2,
  MessageCircle,
  Mic,
  MicOff,
  Moon,
  Music,
  Pin,
  PinOff,
  Play,
  RefreshCw,
  Search,
  Settings,
  Shield,
  SlidersHorizontal,
  Sparkles,
  Tag,
  Trash2,
  Wrench,
  X,
  Zap,
} from 'lucide-react';
import type {
  AppCategory,
  AppEntry,
  AppSettings,
  CategoryFilter,
  DropAddResult,
  LaunchResult,
  VoiceRecognizeResult,
} from '../types';
import { SettingsDrawer } from './SettingsDrawer';
import { SplashScreen } from './SplashScreen';
import { StarfieldCanvas } from './StarfieldCanvas';

const DEFAULT_SETTINGS: AppSettings = {
  speech_engine: 'aliyun_bailian',
  aliyun_api_key: '',
  aliyun_endpoint: 'wss://dashscope.aliyuncs.com/api-ws/v1/inference',
  siliconflow_api_key: '',
  siliconflow_model: 'FunAudioLLM/SenseVoiceSmall',
  groq_api_key: '',
  groq_model: 'whisper-large-v3-turbo',
  openai_api_key: '',
  openai_base_url: 'https://api.openai.com/v1',
  openai_model: 'whisper-1',
  google_api_key: '',
  google_model: 'gemini-2.5-flash',
  auto_launch_voice: true,
  hide_after_launch: true,
  enable_starfield: true,
  double_click_desktop_toggle: true,
  glass_opacity: 0.9,
  custom_aliases: [],
  custom_scan_dirs: [],
  manual_apps: [],
  launcher_hotkey: 'Alt+Space',
  voice_hotkey_mode: 'alt_v',
  pinned_app_ids: [],
  hidden_app_ids: [],
  category_overrides: {},
};

function engineShortLabel(kind: AppSettings['speech_engine']): string {
  switch (kind) {
    case 'silicon_flow':
      return '硅基流动';
    case 'groq':
      return 'Groq 语音';
    case 'open_ai_compat':
      return 'OpenAI / 中转站';
    case 'google_gemini':
      return 'Google Gemini';
    default:
      return '阿里云百炼';
  }
}

const CATEGORY_TABS: { id: CategoryFilter; label: string }[] = [
  { id: 'all', label: '全部' },
  { id: 'social', label: '社交' },
  { id: 'media', label: '影音' },
  { id: 'game', label: '游戏' },
  { id: 'office', label: '办公' },
  { id: 'tool', label: '工具' },
  { id: 'system', label: '系统' },
  { id: 'action', label: '快捷' },
];

const ASSIGNABLE_CATEGORIES: { id: AppCategory; label: string }[] = [
  { id: 'social', label: '社交' },
  { id: 'media', label: '影音' },
  { id: 'game', label: '游戏' },
  { id: 'office', label: '办公' },
  { id: 'tool', label: '工具' },
  { id: 'system', label: '系统' },
];

function categoryLabel(cat: AppEntry['category']): string {
  switch (cat) {
    case 'social':
      return '社交';
    case 'media':
      return '影音';
    case 'game':
      return '游戏';
    case 'office':
      return '办公';
    case 'system':
      return '系统';
    case 'action':
      return '快捷';
    default:
      return '工具';
  }
}

function renderFallbackIcon(cat: AppEntry['category'], size = 18) {
  switch (cat) {
    case 'social':
      return <MessageCircle size={size} color="#ff9ecb" />;
    case 'media':
      return <Music size={size} color="#ffd76a" />;
    case 'game':
      return <Gamepad2 size={size} color="#d7b2ff" />;
    case 'office':
      return <Briefcase size={size} color="#9be0ff" />;
    case 'system':
      return <SlidersHorizontal size={size} color="#7ee0a3" />;
    case 'action':
      return <Zap size={size} color="#ffd76a" />;
    default:
      return <Wrench size={size} color="#dec4d8" />;
  }
}

function formatHHMM(d: Date): string {
  return `${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`;
}

const ClockPill = React.memo(function ClockPill({ active }: { active: boolean }) {
  const [label, setLabel] = useState(() => formatHHMM(new Date()));

  useEffect(() => {
    if (!active) return;
    const sync = () => {
      const next = formatHHMM(new Date());
      setLabel((prev) => (prev === next ? prev : next));
    };
    sync();
    const id = window.setInterval(sync, 15000);
    return () => window.clearInterval(id);
  }, [active]);

  return (
    <span className="ml-clock-pill">
      <span className="ml-clock-dot" />
      {label}
    </span>
  );
});

type VoicePhase = 'idle' | 'listening' | 'processing' | 'done' | 'need_api' | 'error';

export function LauncherApp() {
  const [apps, setApps] = useState<AppEntry[]>([]);
  const [iconMap, setIconMap] = useState<Record<string, string>>({});
  const [hotkeyWarning, setHotkeyWarning] = useState<string | null>(null);
  const [query, setQuery] = useState('');
  const [category, setCategory] = useState<CategoryFilter>('all');
  const [selectedIndex, setSelectedIndex] = useState(0);
  const [desktopVisible, setDesktopVisible] = useState(true);
  const [rescanning, setRescanning] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [settings, setSettings] = useState<AppSettings>(DEFAULT_SETTINGS);

  const [voicePhase, setVoicePhase] = useState<VoicePhase>('idle');
  const [voiceMessage, setVoiceMessage] = useState('');
  const [voiceLevel, setVoiceLevel] = useState(0.08);
  const [disambigCandidates, setDisambigCandidates] = useState<AppEntry[]>([]);
  const [isDragHover, setIsDragHover] = useState(false);
  const [contextMenu, setContextMenu] = useState<{
    app: AppEntry;
    rawX: number;
    rawY: number;
    x: number;
    y: number;
  } | null>(null);
  const [dockPage, setDockPage] = useState(0);
  const [dockExpanded, setDockExpanded] = useState(false);
  const dockWheelAtRef = useRef(0);
  const [aliasModalApp, setAliasModalApp] = useState<AppEntry | null>(null);
  const [quickAliasInput, setQuickAliasInput] = useState('');
  const [toast, setToast] = useState<{ text: string; tone: 'ok' | 'warn' | 'bad' } | null>(null);
  const [splashPhase, setSplashPhase] = useState<'showing' | 'exiting' | 'done'>('showing');
  const [scanReady, setScanReady] = useState(false);
  const [winVis, setWinVis] = useState<'visible' | 'hiding' | 'hidden'>('visible');

  const inputRef = useRef<HTMLInputElement | null>(null);
  const shellRef = useRef<HTMLDivElement | null>(null);
  const ctxMenuRef = useRef<HTMLDivElement | null>(null);
  const itemRefs = useRef<(HTMLDivElement | null)[]>([]);
  const toastTimer = useRef<number | null>(null);
  const hideAnimTimerRef = useRef<number | null>(null);
  const openAnimTimerRef = useRef<number | null>(null);
  const animSeqRef = useRef(0);
  const didMountSearchRef = useRef(false);
  const winVisRef = useRef<'visible' | 'hiding' | 'hidden'>('visible');
  winVisRef.current = winVis;
  const splashStartRef = useRef<number>(performance.now());
  const splashExitStartedRef = useRef(false);
  const voicePhaseRef = useRef<VoicePhase>('idle');
  voicePhaseRef.current = voicePhase;
  const settingsRef = useRef<AppSettings>(settings);
  settingsRef.current = settings;
  const queryRef = useRef(query);
  queryRef.current = query;
  const categoryRef = useRef<CategoryFilter>(category);
  categoryRef.current = category;

  const requestSmoothHide = useCallback(() => {
    const seq = ++animSeqRef.current;
    if (openAnimTimerRef.current) {
      window.clearTimeout(openAnimTimerRef.current);
      openAnimTimerRef.current = null;
    }
    if (hideAnimTimerRef.current) {
      window.clearTimeout(hideAnimTimerRef.current);
      hideAnimTimerRef.current = null;
    }
    setContextMenu(null);
    setWinVis('hiding');

    let done = false;
    const finishHide = () => {
      if (done || animSeqRef.current !== seq) return;
      done = true;
      if (hideAnimTimerRef.current) {
        window.clearTimeout(hideAnimTimerRef.current);
        hideAnimTimerRef.current = null;
      }
      shellRef.current?.getAnimations().forEach((a) => a.cancel());
      setWinVis('hidden');
      requestAnimationFrame(() => {
        requestAnimationFrame(() => {
          if (animSeqRef.current === seq) {
            invoke('hide_window').catch(() => {});
          }
        });
      });
    };

    const el = shellRef.current;
    if (el) {
      el.getAnimations().forEach((a) => a.cancel());
      const anim = el.animate(
        [
          { opacity: 1, transform: 'translate3d(0, 0, 0) scale(1)' },
          { opacity: 0, transform: 'translate3d(0, 14px, 0) scale(0.955)' },
        ],
        {
          duration: 185,
          easing: 'cubic-bezier(0.4, 0, 1, 1)',
          fill: 'forwards',
        }
      );
      anim.onfinish = finishHide;
    }
    hideAnimTimerRef.current = window.setTimeout(finishHide, 220);
  }, []);

  const beginSplashExit = useCallback(() => {
    if (splashExitStartedRef.current) return;
    splashExitStartedRef.current = true;
    const elapsed = performance.now() - splashStartRef.current;
    const minWait = Math.max(0, 1250 - elapsed);
    window.setTimeout(() => {
      setSplashPhase('exiting');
      window.setTimeout(() => {
        setSplashPhase('done');
        inputRef.current?.focus();
      }, 450);
    }, minWait);
  }, []);

  const showToast = useCallback((text: string, tone: 'ok' | 'warn' | 'bad' = 'ok', ms = 2600) => {
    setToast({ text, tone });
    if (toastTimer.current) window.clearTimeout(toastTimer.current);
    toastTimer.current = window.setTimeout(() => setToast(null), ms);
  }, []);

  const refreshIcons = useCallback(async () => {
    try {
      const map = await invoke<Record<string, string>>('get_app_icons');
      setIconMap(map);
    } catch {
      // ignore
    }
  }, []);

  // Apply glass opacity variable
  useEffect(() => {
    document.documentElement.style.setProperty('--ml-glass-alpha', String(settings.glass_opacity));
  }, [settings.glass_opacity]);

  // Initial data load (window renders splash immediately while backend scans in background)
  const loadInitial = useCallback(async () => {
    try {
      const [initialApps, savedSettings, iconsVis, ready, hkWarn] = await Promise.all([
        invoke<AppEntry[]>('get_apps'),
        invoke<AppSettings>('get_settings'),
        invoke<boolean>('get_desktop_icons_visible'),
        invoke<boolean>('is_scan_ready'),
        invoke<string | null>('get_hotkey_warning'),
      ]);
      if (initialApps.length > 0) {
        setApps(initialApps);
      }
      setSettings(savedSettings);
      setDesktopVisible(iconsVis);
      if (hkWarn) {
        setHotkeyWarning(hkWarn);
        showToast(hkWarn, 'warn', 4500);
      }
      if (ready) {
        refreshIcons();
        setScanReady(true);
        beginSplashExit();
      }
    } catch (err) {
      showToast(`读取软件列表失败：${String(err)}`, 'bad');
      setScanReady(true);
      beginSplashExit();
    }
  }, [beginSplashExit, refreshIcons, showToast]);

  useEffect(() => {
    loadInitial();
    const safety = window.setTimeout(() => {
      setScanReady(true);
      beginSplashExit();
    }, 4500);
    return () => window.clearTimeout(safety);
  }, [beginSplashExit, loadInitial]);

  // Search backend when query/category changes (skip initial mount since loadInitial/apps-ready handles it)
  useEffect(() => {
    if (!didMountSearchRef.current) {
      didMountSearchRef.current = true;
      return;
    }
    let cancelled = false;
    const catParam = category === 'all' ? null : category;
    invoke<AppEntry[]>('search_apps', { query, category: catParam })
      .then((res) => {
        if (!cancelled) {
          setApps(res);
          setSelectedIndex(0);
        }
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [query, category]);

  // Auto-scroll selected item into view
  useEffect(() => {
    itemRefs.current[selectedIndex]?.scrollIntoView({ block: 'nearest' });
  }, [selectedIndex]);

  const handleToggleVoice = useCallback(async () => {
    if (voicePhaseRef.current === 'listening') {
      setVoicePhase('processing');
      setVoiceMessage('正在听懂你说的话…');
      setVoiceLevel(0.15);
      try {
        const res = await invoke<VoiceRecognizeResult>('stop_voice_and_recognize');
        if (res.cleaned_query) {
          setQuery(res.cleaned_query);
        }
        if (res.ambiguous && res.candidates.length > 0) {
          setDisambigCandidates(res.candidates);
          setVoicePhase('done');
          setVoiceMessage(res.message);
          return;
        }
        setDisambigCandidates([]);
        if (res.launched) {
          setVoicePhase('done');
          setVoiceMessage(`✦ 听到「${res.raw_text || res.cleaned_query}」 → ${res.message}`);
          if (settingsRef.current.hide_after_launch && res.matched_app) {
            window.setTimeout(() => {
              requestSmoothHide();
            }, 650);
          }
        } else {
          setVoicePhase(res.matched_app ? 'done' : 'error');
          setVoiceMessage(res.message);
        }
      } catch (err) {
        const msg = String(err);
        setVoicePhase('error');
        setVoiceMessage(msg);
      }
      return;
    }

    if (voicePhaseRef.current === 'processing') return;

    try {
      setDisambigCandidates([]);
      await invoke('start_voice_recording');
      setVoicePhase('listening');
      setVoiceMessage('正在聆听…说“打开微信”或“隐藏桌面图标”，说完点一下结束');
      setVoiceLevel(0.12);
    } catch (err) {
      const msg = String(err);
      if (msg.startsWith('NEED_API_KEY:')) {
        const provider = msg.slice('NEED_API_KEY:'.length) || '语音';
        setVoicePhase('need_api');
        setVoiceMessage(`还没填写「${provider}」的密钥，点右边按钮去设置填好就能用`);
      } else {
        setVoicePhase('error');
        setVoiceMessage(msg);
      }
    }
  }, [requestSmoothHide]);

  const toggleVoiceRef = useRef(handleToggleVoice);
  toggleVoiceRef.current = handleToggleVoice;
  const showToastRef = useRef(showToast);
  showToastRef.current = showToast;
  const refreshIconsRef = useRef(refreshIcons);
  refreshIconsRef.current = refreshIcons;
  const beginSplashExitRef = useRef(beginSplashExit);
  beginSplashExitRef.current = beginSplashExit;

  // Backend event listeners — registered ONCE with leak-safe disposal
  useEffect(() => {
    let disposed = false;
    const unsubs: (() => void)[] = [];
    const register = (p: Promise<() => void>) => {
      p.then((fn) => {
        if (disposed) {
          fn();
        } else {
          unsubs.push(fn);
        }
      }).catch(() => {});
    };

    register(
      listen('launcher-opened', () => {
        const seq = ++animSeqRef.current;
        if (hideAnimTimerRef.current) {
          window.clearTimeout(hideAnimTimerRef.current);
          hideAnimTimerRef.current = null;
        }
        if (openAnimTimerRef.current) {
          window.clearTimeout(openAnimTimerRef.current);
          openAnimTimerRef.current = null;
        }
        if (winVisRef.current !== 'visible') {
          shellRef.current?.getAnimations().forEach((a) => a.cancel());
          setWinVis('hidden');
          // Wait briefly for WebView2 compositor to resume after SW_HIDE, then run WAAPI reveal
          openAnimTimerRef.current = window.setTimeout(() => {
            openAnimTimerRef.current = null;
            requestAnimationFrame(() => {
              if (animSeqRef.current !== seq) return;
              setWinVis('visible');
              const el = shellRef.current;
              if (el) {
                el.getAnimations().forEach((a) => a.cancel());
                const anim = el.animate(
                  [
                    { opacity: 0, transform: 'translate3d(0, 20px, 0) scale(0.94)' },
                    { opacity: 1, transform: 'translate3d(0, 0, 0) scale(1)' },
                  ],
                  {
                    duration: 280,
                    easing: 'cubic-bezier(0.16, 1, 0.3, 1)',
                    fill: 'both',
                  }
                );
                anim.onfinish = () => {
                  if (animSeqRef.current === seq) {
                    anim.cancel();
                  }
                };
              }
            });
          }, 24);
        }
        setTimeout(() => {
          inputRef.current?.focus();
          inputRef.current?.select();
        }, 55);
      })
    );

    register(
      listen('launcher-request-hide', () => {
        requestSmoothHide();
      })
    );

    register(
      listen('voice-hotkey-toggle', () => {
        toggleVoiceRef.current();
      })
    );

    register(
      listen<number>('voice-level', (ev) => {
        setVoiceLevel(ev.payload);
      })
    );

    register(
      listen<boolean>('desktop-icons-changed', (ev) => {
        setDesktopVisible(ev.payload);
        showToastRef.current(
          ev.payload ? '已恢复显示桌面图标' : '已隐藏桌面图标，桌面瞬间清爽！',
          'ok'
        );
      })
    );

    register(
      listen<AppEntry[]>('apps-updated', (ev) => {
        refreshIconsRef.current();
        const q = queryRef.current;
        const cat = categoryRef.current;
        if (q.trim() !== '' || cat !== 'all') {
          invoke<AppEntry[]>('search_apps', {
            query: q,
            category: cat === 'all' ? null : cat,
          })
            .then((filtered) => {
              if (!disposed) setApps(filtered);
            })
            .catch(() => {});
        } else {
          setApps(ev.payload);
        }
      })
    );

    register(
      listen<AppEntry[]>('apps-ready', (ev) => {
        setApps(ev.payload);
        refreshIconsRef.current();
        setScanReady(true);
        beginSplashExitRef.current();
      })
    );

    register(
      listen<string>('voice-need-setup', (ev) => {
        const msg = ev.payload;
        if (msg.startsWith('NEED_API_KEY:')) {
          const provider = msg.slice('NEED_API_KEY:'.length) || '语音';
          setVoicePhase('need_api');
          setVoiceMessage(`还没填写「${provider}」的密钥，点右边按钮去设置填好就能用`);
        } else {
          setVoicePhase('error');
          setVoiceMessage(msg);
        }
      })
    );

    register(
      listen<VoiceRecognizeResult>('voice-ambiguous-result', (ev) => {
        const res = ev.payload;
        if (res.cleaned_query) setQuery(res.cleaned_query);
        if (res.candidates && res.candidates.length > 0) {
          setDisambigCandidates(res.candidates);
        }
        setVoicePhase('done');
        setVoiceMessage(res.message);
      })
    );

    // Native drag-and-drop import for portable apps & folders
    register(
      getCurrentWindow().onDragDropEvent(async (event) => {
        const payload = event.payload;
        if (payload.type === 'enter' || payload.type === 'over') {
          setIsDragHover(true);
        } else if (payload.type === 'leave') {
          setIsDragHover(false);
        } else if (payload.type === 'drop') {
          setIsDragHover(false);
          if (payload.paths.length > 0) {
            try {
              const res = await invoke<DropAddResult>('add_dropped_paths', {
                paths: payload.paths,
              });
              showToastRef.current(
                res.message,
                res.added_apps.length > 0 || res.added_dirs.length > 0 ? 'ok' : 'warn',
                3400
              );
              const refreshed = await invoke<AppSettings>('get_settings');
              setSettings(refreshed);
            } catch (err) {
              showToastRef.current(`收录失败：${String(err)}`, 'bad');
            }
          }
        }
      })
    );

    return () => {
      disposed = true;
      if (openAnimTimerRef.current) {
        window.clearTimeout(openAnimTimerRef.current);
        openAnimTimerRef.current = null;
      }
      if (hideAnimTimerRef.current) {
        window.clearTimeout(hideAnimTimerRef.current);
        hideAnimTimerRef.current = null;
      }
      unsubs.forEach((fn) => fn());
    };
  }, [requestSmoothHide]);

  const handleRescan = useCallback(async () => {
    setRescanning(true);
    try {
      const updated = await invoke<AppEntry[]>('rescan_apps');
      setApps(updated);
      refreshIcons();
      setQuery('');
      setCategory('all');
      showToast(`扫描完成，共找到 ${updated.length} 项软件与快捷功能`, 'ok');
    } catch (err) {
      showToast(`刷新失败：${String(err)}`, 'bad');
    } finally {
      setRescanning(false);
    }
  }, [refreshIcons, showToast]);

  const handleLaunch = useCallback(
    async (entry: AppEntry) => {
      try {
        const res = await invoke<LaunchResult>('launch_app', { id: entry.id });
        if (res.desktop_icons_visible !== null) {
          setDesktopVisible(res.desktop_icons_visible);
        }
        if (res.trigger_rescan) {
          await handleRescan();
          return;
        }
        showToast(res.message, 'ok');
        if (settings.hide_after_launch && entry.category !== 'action') {
          window.setTimeout(() => {
            requestSmoothHide();
          }, 180);
        }
      } catch (err) {
        showToast(String(err), 'bad');
      }
    },
    [handleRescan, requestSmoothHide, settings.hide_after_launch, showToast]
  );

  const handleToggleDesktop = useCallback(async () => {
    try {
      const res = await invoke<LaunchResult>('toggle_desktop_icons');
      if (res.desktop_icons_visible !== null) {
        setDesktopVisible(res.desktop_icons_visible);
      }
      showToast(res.message, 'ok');
    } catch (err) {
      showToast(String(err), 'bad');
    }
  }, [showToast]);

  const handleSaveSettings = useCallback(
    async (next: AppSettings) => {
      const saved = await invoke<AppSettings>('save_settings', { settings: next });
      setSettings(saved);
      setHotkeyWarning(null);
      showToast('设置已保存', 'ok');
    },
    [showToast]
  );

  const handleKeyDown = (e: React.KeyboardEvent) => {
    if (aliasModalApp) {
      if (e.key === 'Escape') {
        e.preventDefault();
        setAliasModalApp(null);
      }
      return;
    }
    if (settingsOpen) {
      if (e.key === 'Escape') {
        e.preventDefault();
        setSettingsOpen(false);
      }
      return;
    }
    if (contextMenu && e.key === 'Escape') {
      e.preventDefault();
      setContextMenu(null);
      return;
    }
    // Quick digit selection when disambiguating duplicate/similar voice matches
    if (
      disambigCandidates.length > 0 &&
      ['1', '2', '3', '4'].includes(e.key)
    ) {
      const idx = parseInt(e.key, 10) - 1;
      const picked = disambigCandidates[idx];
      if (picked) {
        e.preventDefault();
        setDisambigCandidates([]);
        setVoicePhase('idle');
        setVoiceMessage('');
        handleLaunch(picked);
        return;
      }
    }
    if (e.key === 'ArrowDown') {
      e.preventDefault();
      setSelectedIndex((i) => Math.min(Math.max(apps.length - 1, 0), i + 1));
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      setSelectedIndex((i) => Math.max(0, i - 1));
    } else if (e.key === 'Enter') {
      e.preventDefault();
      const target = apps[selectedIndex];
      if (target) handleLaunch(target);
    } else if (e.key === 'Escape') {
      e.preventDefault();
      if (disambigCandidates.length > 0) {
        setDisambigCandidates([]);
        setVoicePhase('idle');
        setVoiceMessage('');
      } else if (voicePhase === 'listening') {
        invoke('cancel_voice_recording').catch(() => {});
        setVoicePhase('idle');
        setVoiceMessage('');
      } else if (query) {
        setQuery('');
      } else {
        requestSmoothHide();
      }
    }
  };

  // Close context menu on any outside click
  useEffect(() => {
    if (!contextMenu) return;
    const close = () => setContextMenu(null);
    window.addEventListener('click', close);
    window.addEventListener('blur', close);
    return () => {
      window.removeEventListener('click', close);
      window.removeEventListener('blur', close);
    };
  }, [contextMenu]);

  const openItemContextMenu = useCallback((e: React.MouseEvent, app: AppEntry) => {
    e.preventDefault();
    e.stopPropagation();
    setContextMenu({
      app,
      rawX: e.clientX,
      rawY: e.clientY,
      x: Math.min(Math.max(10, e.clientX), window.innerWidth - 216),
      y: Math.min(Math.max(10, e.clientY), window.innerHeight - 280),
    });
  }, []);

  // Measure actual rendered menu dimensions and flip/clamp strictly inside the window so it never clips
  useLayoutEffect(() => {
    if (!contextMenu || !ctxMenuRef.current) return;
    const rect = ctxMenuRef.current.getBoundingClientRect();
    const pad = 10;
    const maxW = window.innerWidth;
    const maxH = window.innerHeight;
    let nextX = contextMenu.rawX;
    let nextY = contextMenu.rawY;
    if (nextX + rect.width > maxW - pad) {
      nextX = maxW - rect.width - pad;
    }
    if (nextX < pad) nextX = pad;
    if (nextY + rect.height > maxH - pad) {
      // Flip upward above cursor first, then clamp if still overflowing
      nextY = contextMenu.rawY - rect.height;
    }
    if (nextY + rect.height > maxH - pad) {
      nextY = maxH - rect.height - pad;
    }
    if (nextY < pad) nextY = pad;
    if (Math.abs(nextX - contextMenu.x) > 1 || Math.abs(nextY - contextMenu.y) > 1) {
      setContextMenu((prev) => (prev ? { ...prev, x: nextX, y: nextY } : prev));
    }
  }, [contextMenu?.app.id, contextMenu?.rawX, contextMenu?.rawY]);

  const handleOpenLocation = useCallback(
    async (app: AppEntry) => {
      setContextMenu(null);
      try {
        const msg = await invoke<string>('open_app_location', { id: app.id });
        showToast(msg, 'ok');
      } catch (err) {
        showToast(String(err), 'bad');
      }
    },
    [showToast]
  );

  const handleLaunchAdmin = useCallback(
    async (app: AppEntry) => {
      setContextMenu(null);
      try {
        const res = await invoke<LaunchResult>('launch_app_admin', { id: app.id });
        showToast(res.message, 'ok');
      } catch (err) {
        showToast(String(err), 'bad');
      }
    },
    [showToast]
  );

  const handleCopyPath = useCallback(
    async (app: AppEntry) => {
      setContextMenu(null);
      try {
        const p = await invoke<string>('get_app_real_path', { id: app.id });
        await navigator.clipboard.writeText(p);
        showToast(`已复制「${app.name}」的文件路径`, 'ok');
      } catch (err) {
        showToast(String(err), 'bad');
      }
    },
    [showToast]
  );

  const handleTogglePin = useCallback(
    async (app: AppEntry) => {
      setContextMenu(null);
      try {
        const wasPinned = settings.pinned_app_ids.includes(app.id);
        const updated = await invoke<AppSettings>('toggle_pin_app', { id: app.id });
        setSettings(updated);
        if (!wasPinned) {
          setDockPage(0);
        }
        showToast(wasPinned ? `已取消固定「${app.name}」` : `已固定「${app.name}」到常用`, 'ok');
      } catch (err) {
        showToast(String(err), 'bad');
      }
    },
    [settings.pinned_app_ids, showToast]
  );

  const handleMovePinToFront = useCallback(
    async (app: AppEntry) => {
      setContextMenu(null);
      try {
        const updated = await invoke<AppSettings>('move_pin_to_front', { id: app.id });
        setSettings(updated);
        setDockPage(0);
        showToast(`已将「${app.name}」移到常用第一位`, 'ok');
      } catch (err) {
        showToast(String(err), 'bad');
      }
    },
    [showToast]
  );

  const handleSetCategory = useCallback(
    async (app: AppEntry, nextCat: AppCategory) => {
      setContextMenu(null);
      try {
        const updated = await invoke<AppSettings>('set_app_category', {
          id: app.id,
          category: nextCat,
        });
        setSettings(updated);
        showToast(`已将「${app.name}」归类到「${categoryLabel(nextCat)}」`, 'ok');
      } catch (err) {
        showToast(String(err), 'bad');
      }
    },
    [showToast]
  );

  const handleHideOrRemove = useCallback(
    async (app: AppEntry) => {
      setContextMenu(null);
      try {
        const [updated, msg] = await invoke<[AppSettings, string]>('hide_or_remove_app', {
          id: app.id,
        });
        setSettings(updated);
        showToast(msg, 'ok');
      } catch (err) {
        showToast(String(err), 'bad');
      }
    },
    [showToast]
  );

  const handleSubmitQuickAlias = useCallback(async () => {
    if (!aliasModalApp) return;
    const alias = quickAliasInput.trim();
    if (!alias) return;
    try {
      const updated = await invoke<AppSettings>('add_quick_alias', {
        targetName: aliasModalApp.name,
        alias,
      });
      setSettings(updated);
      showToast(`已为「${aliasModalApp.name}」添加外号「${alias}」`, 'ok');
      setAliasModalApp(null);
      setQuickAliasInput('');
    } catch (err) {
      showToast(String(err), 'bad');
    }
  }, [aliasModalApp, quickAliasInput, showToast]);

  // Scalable 常用 dock: desktop toggle + ALL pinned apps (never silently dropped)
  // Auto-fill with top frequent apps only until the user pins enough items.
  const DOCK_PAGE_SIZE = 4;
  const dockItems = useMemo(() => {
    const toggleItem = apps.find((a) => a.target === 'action:toggle_desktop_icons');
    const pinned = settings.pinned_app_ids
      .map((id) => apps.find((a) => a.id === id))
      .filter((a): a is AppEntry => Boolean(a && a.target !== 'action:toggle_desktop_icons'));
    const minAutoOthers = toggleItem ? 3 : 4;
    if (pinned.length >= minAutoOthers) {
      return toggleItem ? [toggleItem, ...pinned] : pinned;
    }
    const rest = apps
      .filter(
        (a) =>
          a.target !== 'action:toggle_desktop_icons' &&
          !pinned.some((p) => p.id === a.id)
      )
      .slice(0, minAutoOthers - pinned.length);
    const filled = [...pinned, ...rest];
    return toggleItem ? [toggleItem, ...filled] : filled;
  }, [apps, settings.pinned_app_ids]);

  const dockPageCount = Math.max(1, Math.ceil(dockItems.length / DOCK_PAGE_SIZE));
  const hasManyDockItems = dockItems.length > DOCK_PAGE_SIZE;

  useEffect(() => {
    if (dockPage >= dockPageCount) {
      setDockPage(Math.max(0, dockPageCount - 1));
    }
    if (dockItems.length <= DOCK_PAGE_SIZE && dockExpanded) {
      setDockExpanded(false);
    }
  }, [dockExpanded, dockItems.length, dockPage, dockPageCount]);

  const visibleDockItems = useMemo(() => {
    if (dockExpanded || !hasManyDockItems) return dockItems;
    const start = dockPage * DOCK_PAGE_SIZE;
    return dockItems.slice(start, start + DOCK_PAGE_SIZE);
  }, [dockExpanded, dockItems, dockPage, hasManyDockItems]);

  const handleDockWheel = useCallback(
    (e: React.WheelEvent) => {
      if (dockExpanded || dockPageCount <= 1) return;
      const delta = Math.abs(e.deltaX) > Math.abs(e.deltaY) ? e.deltaX : e.deltaY;
      if (Math.abs(delta) < 12) return;
      e.preventDefault();
      e.stopPropagation();
      const now = performance.now();
      if (now - dockWheelAtRef.current < 140) return;
      dockWheelAtRef.current = now;
      setDockPage((prev) => {
        if (delta > 0) return Math.min(dockPageCount - 1, prev + 1);
        return Math.max(0, prev - 1);
      });
    },
    [dockExpanded, dockPageCount]
  );

  const showDock = !query.trim() && category === 'all' && dockItems.length > 0;

  const waveHeights = [0.45, 0.9, 1.0, 0.72, 0.55].map((mult) =>
    Math.max(4, Math.min(20, Math.round(4 + voiceLevel * 18 * mult)))
  );

  const toneColors = ['tone-gold', 'tone-pink', 'tone-lav', 'tone-mint'];

  const startWindowDrag = (e: React.MouseEvent) => {
    if ((e.target as HTMLElement).closest('button, input')) return;
    getCurrentWindow().startDragging().catch(() => {});
  };

  return (
    <div className="ml-viewport" onKeyDown={handleKeyDown}>
      <div
        ref={shellRef}
        className={`ml-shell is-${winVis}`}
        onContextMenu={(e) => {
          const tag = (e.target as HTMLElement).tagName;
          if (tag !== 'INPUT' && tag !== 'TEXTAREA') e.preventDefault();
        }}
      >
        <StarfieldCanvas enabled={settings.enable_starfield && winVis !== 'hidden'} />

        <div className={`ml-content ${splashPhase === 'showing' ? 'is-waiting' : 'is-revealed'}`}>
          {/* 顶部栏（可按住拖动） */}
          <header className="ml-topbar" onMouseDown={startWindowDrag}>
            <div className="ml-brand">
              <div className="ml-moon-badge">
                <Moon size={16} />
              </div>
              <span className="ml-brand-text">Soyoo Launch</span>
              <ClockPill active={winVis !== 'hidden'} />
            </div>

            <div className="ml-top-actions">
              <button
                type="button"
                className={`ml-pill-btn ${!desktopVisible ? 'active' : ''}`}
                onClick={handleToggleDesktop}
                title="一键隐藏或恢复桌面图标"
              >
                {desktopVisible ? <EyeOff size={13} /> : <Eye size={13} />}
                <span>{desktopVisible ? '隐藏桌面图标' : '显示桌面图标'}</span>
              </button>
              <button
                type="button"
                className="ml-icon-btn"
                onClick={handleRescan}
                title="重新扫描电脑里的软件"
              >
                <RefreshCw size={14} className={rescanning ? 'ml-spin' : ''} />
              </button>
              <button
                type="button"
                className="ml-icon-btn"
                onClick={() => setSettingsOpen(true)}
                title="设置（切换语音引擎、外观、外号）"
              >
                <Settings size={14} />
              </button>
              <button
                type="button"
                className="ml-icon-btn"
                onClick={requestSmoothHide}
                title="收起窗口 (Esc)"
              >
                <X size={15} />
              </button>
            </div>
          </header>

          {/* 分类胶囊标签 */}
          <div className="ml-tabs">
            <div className="ml-tab-group">
              {CATEGORY_TABS.map((tab) => (
                <button
                  key={tab.id}
                  type="button"
                  className={`ml-tab ${category === tab.id ? 'active' : ''}`}
                  onClick={() => setCategory(tab.id)}
                >
                  {tab.label}
                </button>
              ))}
            </div>
            <span className="ml-count-tag">共 {apps.length} 项</span>
          </div>

          {/* 签名胶囊搜索 + 语音控制栏 */}
          <div className={`ml-search-bar ${voicePhase === 'listening' ? 'is-listening' : ''}`}>
            <span className="ml-search-ico">
              <Search size={18} />
            </span>
            <input
              ref={inputRef}
              className="ml-search-input"
              type="text"
              value={query}
              onChange={(e) => {
                setQuery(e.target.value);
                if (disambigCandidates.length > 0) setDisambigCandidates([]);
              }}
              placeholder="搜软件/拼音/同音词，拖入绿色软件即可收录，或点话筒说话…"
              autoFocus
            />
            {query && (
              <button
                type="button"
                className="ml-clear-btn"
                onClick={() => {
                  setQuery('');
                  inputRef.current?.focus();
                }}
                title="清空"
              >
                <X size={13} />
              </button>
            )}
            <button
              type="button"
              className={`ml-mic-btn ${voicePhase === 'listening' ? 'is-listening' : ''}`}
              onClick={handleToggleVoice}
              title="点击开始/结束说话 (Alt+V)"
            >
              {voicePhase === 'listening' ? <MicOff size={17} /> : <Mic size={17} />}
            </button>
            <button
              type="button"
              className="ml-go-btn"
              onClick={() => {
                if (apps[selectedIndex]) handleLaunch(apps[selectedIndex]);
              }}
            >
              打开
            </button>
          </div>

          {/* 语音状态 / 结果提示条 */}
          {voicePhase !== 'idle' && (
            <div
              className={`ml-status-strip ${
                voicePhase === 'done'
                  ? 'tone-ok'
                  : voicePhase === 'need_api'
                    ? 'tone-warn'
                    : voicePhase === 'error'
                      ? 'tone-bad'
                      : ''
              }`}
            >
              {voicePhase === 'listening' ? (
                <div className="ml-wave" aria-hidden="true">
                  {waveHeights.map((h, i) => (
                    <span key={i} style={{ height: `${h}px` }} />
                  ))}
                </div>
              ) : (
                <Sparkles
                  size={15}
                  color={
                    voicePhase === 'done'
                      ? '#7ee0a3'
                      : voicePhase === 'need_api'
                        ? '#ffd76a'
                        : voicePhase === 'error'
                          ? '#ff7b93'
                          : '#ff9ecb'
                  }
                />
              )}
              <span className="ml-status-msg">{voiceMessage}</span>
              <div className="ml-status-actions">
                {voicePhase === 'need_api' && (
                  <button
                    type="button"
                    className="ml-mini-cta"
                    onClick={() => setSettingsOpen(true)}
                  >
                    去设置填写密钥
                  </button>
                )}
                {voicePhase === 'listening' && (
                  <button type="button" className="ml-mini-cta" onClick={handleToggleVoice}>
                    说完啦
                  </button>
                )}
                {(voicePhase === 'done' || voicePhase === 'error') && (
                  <button
                    type="button"
                    className="ml-mini-ghost"
                    onClick={() => {
                      setVoicePhase('idle');
                      setVoiceMessage('');
                    }}
                  >
                    知道了
                  </button>
                )}
              </div>
            </div>
          )}

          {/* 重名 / 相似软件防误开选择面板 */}
          {disambigCandidates.length > 0 && (
            <div className="ml-disambig-panel">
              <div className="ml-disambig-head">
                <span>✦ 找到多个相似或重名的软件，避免开错请选一个（直接按数字键 1–{disambigCandidates.length}）</span>
                <button
                  type="button"
                  className="ml-mini-ghost"
                  onClick={() => {
                    setDisambigCandidates([]);
                    setVoicePhase('idle');
                    setVoiceMessage('');
                  }}
                >
                  取消
                </button>
              </div>
              <div className="ml-disambig-list">
                {disambigCandidates.map((cand, idx) => (
                  <button
                    key={cand.id}
                    type="button"
                    className="ml-disambig-item"
                    onClick={() => {
                      setDisambigCandidates([]);
                      setVoicePhase('idle');
                      setVoiceMessage('');
                      handleLaunch(cand);
                    }}
                  >
                    <span className="ml-num-badge">{idx + 1}</span>
                    <div className="ml-item-ico" style={{ width: 32, height: 32 }}>
                      {(iconMap[cand.id] ?? cand.icon_data_url) ? (
                        <img
                          src={iconMap[cand.id] ?? cand.icon_data_url!}
                          alt=""
                          style={{ width: 24, height: 24 }}
                        />
                      ) : (
                        renderFallbackIcon(cand.category, 16)
                      )}
                    </div>
                    <div className="ml-item-meta">
                      <div className="ml-item-title">{cand.name}</div>
                      <div className="ml-item-sub">{cand.subtitle}</div>
                    </div>
                    <span className={`ml-cat-badge cat-${cand.category}`}>
                      {categoryLabel(cand.category)}
                    </span>
                  </button>
                ))}
              </div>
            </div>
          )}

          {/* 普通操作提示 Toast */}
          {toast && voicePhase === 'idle' && (
            <div className={`ml-status-strip tone-${toast.tone}`}>
              <Sparkles
                size={14}
                color={
                  toast.tone === 'ok'
                    ? '#7ee0a3'
                    : toast.tone === 'warn'
                      ? '#ffd76a'
                      : '#ff7b93'
                }
              />
              <span className="ml-status-msg">{toast.text}</span>
            </div>
          )}

          {/* 主体内容区：4宫格快捷 + 全部列表 */}
          <div className="ml-scroll-area" onScroll={() => contextMenu && setContextMenu(null)}>
            {showDock && (
              <>
                <div className="ml-section-head">
                  <div className="ml-section-left">
                    <span className="ml-section-dot" />
                    <span>常用</span>
                    {hasManyDockItems && (
                      <span className="ml-dock-count">{dockItems.length}</span>
                    )}
                  </div>
                  {hasManyDockItems && (
                    <div className="ml-dock-controls">
                      {!dockExpanded && (
                        <div className="ml-dock-pager">
                          <button
                            type="button"
                            className="ml-dock-nav-btn"
                            disabled={dockPage <= 0}
                            onClick={() => setDockPage((p) => Math.max(0, p - 1))}
                            title="上一页（也可在常用栏滚动滚轮）"
                          >
                            <ChevronLeft size={13} />
                          </button>
                          <span className="ml-dock-page-num">
                            {dockPage + 1}/{dockPageCount}
                          </span>
                          <button
                            type="button"
                            className="ml-dock-nav-btn"
                            disabled={dockPage >= dockPageCount - 1}
                            onClick={() =>
                              setDockPage((p) => Math.min(dockPageCount - 1, p + 1))
                            }
                            title="下一页（也可在常用栏滚动滚轮）"
                          >
                            <ChevronRight size={13} />
                          </button>
                        </div>
                      )}
                      <button
                        type="button"
                        className="ml-dock-expand-btn"
                        onClick={() => setDockExpanded((v) => !v)}
                      >
                        {dockExpanded ? '收起' : '展开全部'}
                      </button>
                    </div>
                  )}
                </div>
                <div
                  className={`ml-dock ${dockExpanded ? 'is-expanded' : ''}`}
                  onWheel={handleDockWheel}
                >
                  {visibleDockItems.map((item, idx) => {
                    const isPinned = settings.pinned_app_ids.includes(item.id);
                    const iconSize = dockExpanded ? 18 : 20;
                    return (
                      <button
                        key={item.id}
                        type="button"
                        className="ml-dock-card"
                        onClick={() => handleLaunch(item)}
                        onContextMenu={(e) => openItemContextMenu(e, item)}
                        title={`${item.subtitle}（右键查看更多选项）`}
                      >
                        {isPinned && (
                          <span className="ml-dock-pin" title="已固定">
                            <Pin size={10} />
                          </span>
                        )}
                        <div className={`ml-dock-ico ${toneColors[idx % toneColors.length]}`}>
                          {item.target === 'action:toggle_desktop_icons' ? (
                            desktopVisible ? <EyeOff size={iconSize} /> : <Eye size={iconSize} />
                          ) : (iconMap[item.id] ?? item.icon_data_url) ? (
                            <img src={iconMap[item.id] ?? item.icon_data_url!} alt="" />
                          ) : (
                            renderFallbackIcon(item.category, iconSize)
                          )}
                        </div>
                        <span className="ml-dock-name">
                          {item.target === 'action:toggle_desktop_icons'
                            ? desktopVisible
                              ? '隐藏桌面图标'
                              : '显示桌面图标'
                            : item.name}
                        </span>
                      </button>
                    );
                  })}
                </div>
              </>
            )}

            <div className="ml-section-head">
              <div className="ml-section-left">
                <span className="ml-section-dot" />
                <span>{query ? `找到的相关软件` : `全部软件与快捷功能`}</span>
              </div>
            </div>

            {apps.length === 0 ? (
              <div className="ml-empty">
                没有找到「{query}」对应的软件，可以换个简称试试，或在右上角设置里给它起个外号
              </div>
            ) : (
              <div className="ml-list">
                {apps.map((item, idx) => {
                  const selected = idx === selectedIndex;
                  return (
                    <div
                      key={item.id}
                      ref={(el) => {
                        itemRefs.current[idx] = el;
                      }}
                      className={`ml-item ${selected ? 'selected' : ''}`}
                      onMouseEnter={() => setSelectedIndex(idx)}
                      onClick={() => handleLaunch(item)}
                      onContextMenu={(e) => openItemContextMenu(e, item)}
                    >
                      <div className="ml-item-ico">
                        {item.target === 'action:toggle_desktop_icons' ? (
                          desktopVisible ? (
                            <EyeOff size={18} color="#ffd76a" />
                          ) : (
                            <Eye size={18} color="#ffd76a" />
                          )
                        ) : (iconMap[item.id] ?? item.icon_data_url) ? (
                          <img src={iconMap[item.id] ?? item.icon_data_url!} alt="" />
                        ) : (
                          renderFallbackIcon(item.category, 18)
                        )}
                      </div>
                      <div className="ml-item-meta">
                        <div className="ml-item-title">
                          {item.name}
                          {settings.pinned_app_ids.includes(item.id) && (
                            <span className="ml-pin-mark" title="已固定到常用">
                              <Pin size={11} />
                            </span>
                          )}
                        </div>
                        <div className="ml-item-sub">{item.subtitle}</div>
                      </div>
                      <span className={`ml-cat-badge cat-${item.category}`}>
                        {categoryLabel(item.category)}
                      </span>
                      {selected && <span className="ml-enter-hint">回车打开</span>}
                    </div>
                  );
                })}
              </div>
            )}
          </div>

          {/* 底部极简提示 */}
          <footer className="ml-footer">
            <div className="ml-hints">
              <span className="ml-hint">
                <kbd className="ml-kbd">{settings.launcher_hotkey || 'Alt+Space'}</kbd> 呼出 / 收起
              </span>
              {settings.voice_hotkey_mode !== 'off' && (
                <span className="ml-hint">
                  <kbd className="ml-kbd">
                    {settings.voice_hotkey_mode === 'right_alt' ? '长按右Alt' : '长按Alt+V'}
                  </kbd>{' '}
                  语音说话
                </span>
              )}
              <span className="ml-hint">
                <kbd className="ml-kbd">↑↓</kbd> 选择
              </span>
              <span className="ml-hint">
                <kbd className="ml-kbd">Esc</kbd> 收起
              </span>
            </div>
            <span>语音：{engineShortLabel(settings.speech_engine)}</span>
          </footer>
        </div>

        {splashPhase !== 'done' && (
          <SplashScreen
            exiting={splashPhase === 'exiting'}
            ready={scanReady}
            appCount={apps.length}
          />
        )}

        {contextMenu && (
          <div
            ref={ctxMenuRef}
            className="ml-ctx-menu"
            style={{ left: contextMenu.x, top: contextMenu.y }}
            onClick={(e) => e.stopPropagation()}
          >
            <div className="ml-ctx-head">{contextMenu.app.name}</div>
            <button
              type="button"
              className="ml-ctx-item"
              onClick={() => {
                const target = contextMenu.app;
                setContextMenu(null);
                handleLaunch(target);
              }}
            >
              <Play size={14} color="#ff9ecb" />
              <span>打开软件</span>
            </button>

            {contextMenu.app.launch_kind === 'file' && (
              <>
                <button
                  type="button"
                  className="ml-ctx-item"
                  onClick={() => handleLaunchAdmin(contextMenu.app)}
                >
                  <Shield size={14} color="#ffd76a" />
                  <span>以管理员身份运行</span>
                </button>
                <button
                  type="button"
                  className="ml-ctx-item"
                  onClick={() => handleOpenLocation(contextMenu.app)}
                >
                  <FolderOpen size={14} color="#7ee0a3" />
                  <span>打开文件所在位置</span>
                </button>
                <button
                  type="button"
                  className="ml-ctx-item"
                  onClick={() => handleCopyPath(contextMenu.app)}
                >
                  <Copy size={14} color="#d7b2ff" />
                  <span>复制文件路径</span>
                </button>
              </>
            )}

            {contextMenu.app.target !== 'action:toggle_desktop_icons' && (
              <>
                <div className="ml-ctx-sep" />
                <button
                  type="button"
                  className="ml-ctx-item"
                  onClick={() => handleTogglePin(contextMenu.app)}
                >
                  {settings.pinned_app_ids.includes(contextMenu.app.id) ? (
                    <>
                      <PinOff size={14} color="#ffd76a" />
                      <span>取消固定</span>
                    </>
                  ) : (
                    <>
                      <Pin size={14} color="#ffd76a" />
                      <span>固定到常用</span>
                    </>
                  )}
                </button>
                {settings.pinned_app_ids.includes(contextMenu.app.id) &&
                  settings.pinned_app_ids[0] !== contextMenu.app.id && (
                    <button
                      type="button"
                      className="ml-ctx-item"
                      onClick={() => handleMovePinToFront(contextMenu.app)}
                    >
                      <ArrowUpToLine size={14} color="#ff9ecb" />
                      <span>移到常用第一位</span>
                    </button>
                  )}
                <button
                  type="button"
                  className="ml-ctx-item"
                  onClick={() => {
                    const target = contextMenu.app;
                    setContextMenu(null);
                    setAliasModalApp(target);
                    setQuickAliasInput('');
                  }}
                >
                  <Tag size={14} color="#ff9ecb" />
                  <span>给它起个外号</span>
                </button>
                <div className="ml-ctx-sep" />
                <div className="ml-ctx-cat-label">修改分类</div>
                <div className="ml-ctx-cat-grid">
                  {ASSIGNABLE_CATEGORIES.map((c) => (
                    <button
                      key={c.id}
                      type="button"
                      className={`ml-ctx-cat-pill ${contextMenu.app.category === c.id ? 'active' : ''}`}
                      onClick={() => handleSetCategory(contextMenu.app, c.id)}
                    >
                      {c.label}
                    </button>
                  ))}
                </div>
                <div className="ml-ctx-sep" />
                <button
                  type="button"
                  className="ml-ctx-item danger"
                  onClick={() => handleHideOrRemove(contextMenu.app)}
                >
                  <Trash2 size={14} />
                  <span>
                    {contextMenu.app.id.startsWith('manual:')
                      ? '移除此绿色软件'
                      : '从列表中隐藏'}
                  </span>
                </button>
              </>
            )}
          </div>
        )}

        {aliasModalApp && (
          <div className="ml-modal-backdrop" onClick={() => setAliasModalApp(null)}>
            <div className="ml-mini-modal" onClick={(e) => e.stopPropagation()}>
              <div className="ml-mini-modal-title">给「{aliasModalApp.name}」起个外号</div>
              <div className="ml-mini-modal-sub">
                起好以后，打字或说话喊这个外号也能直接打开它
              </div>
              <input
                className="ml-field-input"
                autoFocus
                placeholder="例如：摸鱼、画画、开黑"
                value={quickAliasInput}
                onChange={(e) => setQuickAliasInput(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === 'Enter') handleSubmitQuickAlias();
                  if (e.key === 'Escape') setAliasModalApp(null);
                }}
              />
              <div style={{ display: 'flex', justifyContent: 'flex-end', gap: 8 }}>
                <button
                  type="button"
                  className="ml-pill-btn"
                  onClick={() => setAliasModalApp(null)}
                >
                  取消
                </button>
                <button type="button" className="ml-go-btn" onClick={handleSubmitQuickAlias}>
                  确定添加
                </button>
              </div>
            </div>
          </div>
        )}

        {isDragHover && (
          <div className="ml-drop-overlay">
            <div className="ml-drop-inner">
              <FolderPlus size={44} color="#ffd76a" />
              <div className="ml-drop-title">松手收录到 Soyoo Launch</div>
              <div className="ml-drop-sub">支持免安装绿色软件、快捷方式，或整个软件/游戏文件夹</div>
            </div>
          </div>
        )}

        {settingsOpen && (
          <SettingsDrawer
            settings={settings}
            hotkeyWarning={hotkeyWarning}
            onChange={setSettings}
            onSave={handleSaveSettings}
            onClose={() => setSettingsOpen(false)}
          />
        )}
      </div>
    </div>
  );
}
