import { useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { FolderPlus, Mic, Plus, Sparkles, X } from 'lucide-react';
import type { AppSettings, ManualApp, SpeechEngineKind } from '../types';

interface SettingsDrawerProps {
  settings: AppSettings;
  hotkeyWarning?: string | null;
  onChange: (next: AppSettings) => void;
  onSave: (next: AppSettings) => Promise<void>;
  onClose: () => void;
}

const LAUNCHER_HOTKEYS = ['Alt+Space', 'Ctrl+Space', 'Alt+Q', 'Ctrl+Alt+Space', 'Alt+Z'];

const ENGINES: { id: SpeechEngineKind; name: string; desc: string }[] = [
  {
    id: 'aliyun_bailian',
    name: '阿里云百炼',
    desc: '国内推荐 · 按秒计费 · 中英混说极准',
  },
  {
    id: 'silicon_flow',
    name: '硅基流动',
    desc: '国内直连 · 性价比高 · 开箱即用',
  },
  {
    id: 'groq',
    name: 'Groq',
    desc: '海外极速 · 免费额度高 · 响应超快',
  },
  {
    id: 'open_ai_compat',
    name: 'OpenAI / 中转站',
    desc: '通用兼容 · 可填任意自建或第三方地址',
  },
  {
    id: 'google_gemini',
    name: 'Google Gemini',
    desc: '海外大模型识别 · 需海外网络',
  },
];

export function SettingsDrawer({
  settings,
  hotkeyWarning,
  onChange,
  onSave,
  onClose,
}: SettingsDrawerProps) {
  const [aliasText, setAliasText] = useState('');
  const [aliasTarget, setAliasTarget] = useState('');
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);

  const patch = (partial: Partial<AppSettings>) => {
    setSaveError(null);
    onChange({ ...settings, ...partial });
  };

  const handleSave = async () => {
    setSaving(true);
    setSaveError(null);
    try {
      await onSave(settings);
      onClose();
    } catch (err) {
      setSaveError(String(err));
    } finally {
      setSaving(false);
    }
  };

  const addAlias = () => {
    const a = aliasText.trim();
    const t = aliasTarget.trim();
    if (!a || !t) return;
    patch({ custom_aliases: [...settings.custom_aliases, { alias: a, target_name: t }] });
    setAliasText('');
    setAliasTarget('');
  };

  const removeAlias = (idx: number) => {
    patch({ custom_aliases: settings.custom_aliases.filter((_, i) => i !== idx) });
  };

  const handlePickFolder = async () => {
    try {
      const folder = await invoke<string | null>('pick_scan_folder');
      if (!folder) return;
      if (settings.custom_scan_dirs.some((d) => d.toLowerCase() === folder.toLowerCase())) return;
      patch({ custom_scan_dirs: [...settings.custom_scan_dirs, folder] });
    } catch {
      // ignore cancel
    }
  };

  const handlePickManualApp = async () => {
    try {
      const app = await invoke<ManualApp | null>('pick_manual_app');
      if (!app) return;
      if (settings.manual_apps.some((m) => m.path.toLowerCase() === app.path.toLowerCase())) return;
      patch({ manual_apps: [...settings.manual_apps, app] });
    } catch {
      // ignore cancel
    }
  };

  const removeScanDir = (idx: number) => {
    patch({ custom_scan_dirs: settings.custom_scan_dirs.filter((_, i) => i !== idx) });
  };

  const removeManualApp = (idx: number) => {
    patch({ manual_apps: settings.manual_apps.filter((_, i) => i !== idx) });
  };

  return (
    <div className="ml-drawer-backdrop" onClick={onClose}>
      <div className="ml-drawer-panel" onClick={(e) => e.stopPropagation()}>
        <div className="ml-drawer-head">
          <div className="ml-drawer-title">Soyoo Launch 设置</div>
          <button className="ml-icon-btn" onClick={onClose} title="关闭设置">
            <X size={15} />
          </button>
        </div>

        <div className="ml-drawer-body">
          {/* 语音识别供应商 */}
          <div className="ml-setting-card">
            <div className="ml-setting-title">
              <Mic size={14} />
              <span>语音识别供应商（填你自己的密钥即可使用）</span>
            </div>
            <div className="ml-engine-grid">
              {ENGINES.map((eng) => (
                <button
                  key={eng.id}
                  type="button"
                  className={`ml-engine-opt ${settings.speech_engine === eng.id ? 'active' : ''}`}
                  onClick={() => patch({ speech_engine: eng.id })}
                >
                  <div className="ml-engine-name">{eng.name}</div>
                  <div className="ml-engine-desc">{eng.desc}</div>
                </button>
              ))}
            </div>

            {settings.speech_engine === 'aliyun_bailian' && (
              <div style={{ display: 'flex', flexDirection: 'column', gap: 8, marginTop: 4 }}>
                <input
                  className="ml-field-input"
                  type="password"
                  placeholder="阿里云百炼密钥 (sk-...)"
                  value={settings.aliyun_api_key}
                  onChange={(e) => patch({ aliyun_api_key: e.target.value })}
                />
                <input
                  className="ml-field-input"
                  type="text"
                  placeholder="服务地址（默认留空即可）"
                  value={settings.aliyun_endpoint}
                  onChange={(e) => patch({ aliyun_endpoint: e.target.value })}
                />
              </div>
            )}

            {settings.speech_engine === 'silicon_flow' && (
              <div style={{ display: 'flex', flexDirection: 'column', gap: 8, marginTop: 4 }}>
                <input
                  className="ml-field-input"
                  type="password"
                  placeholder="硅基流动密钥 (sk-...)"
                  value={settings.siliconflow_api_key}
                  onChange={(e) => patch({ siliconflow_api_key: e.target.value })}
                />
                <div style={{ display: 'flex', gap: 6, alignItems: 'center' }}>
                  <input
                    className="ml-field-input"
                    type="text"
                    placeholder="模型名（默认 FunAudioLLM/SenseVoiceSmall）"
                    value={settings.siliconflow_model}
                    onChange={(e) => patch({ siliconflow_model: e.target.value })}
                  />
                  <button
                    type="button"
                    className="ml-mini-ghost"
                    style={{ height: 34, flexShrink: 0 }}
                    onClick={() => patch({ siliconflow_model: 'FunAudioLLM/SenseVoiceSmall' })}
                  >
                    SenseVoice
                  </button>
                  <button
                    type="button"
                    className="ml-mini-ghost"
                    style={{ height: 34, flexShrink: 0 }}
                    onClick={() => patch({ siliconflow_model: 'TeleAI/TeleSpeechASR' })}
                  >
                    星辰语音
                  </button>
                </div>
              </div>
            )}

            {settings.speech_engine === 'groq' && (
              <div style={{ display: 'flex', flexDirection: 'column', gap: 8, marginTop: 4 }}>
                <input
                  className="ml-field-input"
                  type="password"
                  placeholder="Groq 密钥 (gsk_...)"
                  value={settings.groq_api_key}
                  onChange={(e) => patch({ groq_api_key: e.target.value })}
                />
                <input
                  className="ml-field-input"
                  type="text"
                  placeholder="模型名（默认 whisper-large-v3-turbo）"
                  value={settings.groq_model}
                  onChange={(e) => patch({ groq_model: e.target.value })}
                />
              </div>
            )}

            {settings.speech_engine === 'open_ai_compat' && (
              <div style={{ display: 'flex', flexDirection: 'column', gap: 8, marginTop: 4 }}>
                <input
                  className="ml-field-input"
                  type="password"
                  placeholder="接口密钥 (sk-...)"
                  value={settings.openai_api_key}
                  onChange={(e) => patch({ openai_api_key: e.target.value })}
                />
                <input
                  className="ml-field-input"
                  type="text"
                  placeholder="接口地址（如 https://api.openai.com/v1）"
                  value={settings.openai_base_url}
                  onChange={(e) => patch({ openai_base_url: e.target.value })}
                />
                <input
                  className="ml-field-input"
                  type="text"
                  placeholder="模型名（如 whisper-1）"
                  value={settings.openai_model}
                  onChange={(e) => patch({ openai_model: e.target.value })}
                />
              </div>
            )}

            {settings.speech_engine === 'google_gemini' && (
              <div style={{ display: 'flex', flexDirection: 'column', gap: 8, marginTop: 4 }}>
                <input
                  className="ml-field-input"
                  type="password"
                  placeholder="Google 密钥 (AIza...)"
                  value={settings.google_api_key}
                  onChange={(e) => patch({ google_api_key: e.target.value })}
                />
                <input
                  className="ml-field-input"
                  type="text"
                  placeholder="模型名（默认 gemini-2.5-flash）"
                  value={settings.google_model}
                  onChange={(e) => patch({ google_model: e.target.value })}
                />
              </div>
            )}

            <div className="ml-toggle-row" style={{ marginTop: 4 }}>
              <span>长按快捷键弹出语音小胶囊</span>
              <div style={{ display: 'flex', gap: 6, flexWrap: 'wrap', justifyContent: 'flex-end' }}>
                <button
                  type="button"
                  className={`ml-tab ${settings.voice_hotkey_mode === 'alt_v' ? 'active' : ''}`}
                  onClick={() => patch({ voice_hotkey_mode: 'alt_v' })}
                >
                  Alt + V
                </button>
                <button
                  type="button"
                  className={`ml-tab ${settings.voice_hotkey_mode === 'right_alt' ? 'active' : ''}`}
                  onClick={() => patch({ voice_hotkey_mode: 'right_alt' })}
                >
                  右 Alt（单手）
                </button>
                <button
                  type="button"
                  className={`ml-tab ${settings.voice_hotkey_mode === 'off' ? 'active' : ''}`}
                  onClick={() => patch({ voice_hotkey_mode: 'off' })}
                >
                  关闭
                </button>
              </div>
            </div>
            <div style={{ fontSize: 11, color: 'var(--sy-text-muted)', lineHeight: 1.5 }}>
              提示：关闭“语音长按快捷键”和下方的“双击桌面隐藏图标”后，软件将完全停止后台按键与鼠标监听（玩竞技游戏时更安心）。
            </div>
          </div>

          {/* 使用习惯与美化 */}
          <div className="ml-setting-card">
            <div className="ml-setting-title">
              <Sparkles size={14} />
              <span>外观与手感</span>
            </div>
            <div className="ml-toggle-row" style={{ flexDirection: 'column', alignItems: 'flex-start', gap: 8 }}>
              <span>呼出主窗口快捷键</span>
              <div style={{ display: 'flex', gap: 6, flexWrap: 'wrap' }}>
                {LAUNCHER_HOTKEYS.map((hk) => (
                  <button
                    key={hk}
                    type="button"
                    className={`ml-tab ${(settings.launcher_hotkey || 'Alt+Space') === hk ? 'active' : ''}`}
                    onClick={() => patch({ launcher_hotkey: hk })}
                  >
                    {hk}
                  </button>
                ))}
              </div>
              {hotkeyWarning && (
                <div
                  style={{
                    fontSize: 11.5,
                    color: '#ffd76a',
                    background: 'rgba(255, 215, 106, 0.12)',
                    border: '1px solid rgba(255, 215, 106, 0.28)',
                    borderRadius: 8,
                    padding: '6px 10px',
                    width: '100%',
                  }}
                >
                  ⚠ {hotkeyWarning}
                </div>
              )}
            </div>
            <div className="ml-toggle-row">
              <span>听懂语音后直接帮我打开软件</span>
              <button
                type="button"
                className={`ml-switch ${settings.auto_launch_voice ? 'on' : ''}`}
                onClick={() => patch({ auto_launch_voice: !settings.auto_launch_voice })}
              />
            </div>
            <div className="ml-toggle-row">
              <span>打开软件后自动收起搜索窗</span>
              <button
                type="button"
                className={`ml-switch ${settings.hide_after_launch ? 'on' : ''}`}
                onClick={() => patch({ hide_after_launch: !settings.hide_after_launch })}
              />
            </div>
            <div className="ml-toggle-row">
              <span>双击桌面空白处隐藏 / 显示桌面图标</span>
              <button
                type="button"
                className={`ml-switch ${settings.double_click_desktop_toggle ? 'on' : ''}`}
                onClick={() =>
                  patch({ double_click_desktop_toggle: !settings.double_click_desktop_toggle })
                }
              />
            </div>
            <div className="ml-toggle-row">
              <span>月夜星尘与流星动效</span>
              <button
                type="button"
                className={`ml-switch ${settings.enable_starfield ? 'on' : ''}`}
                onClick={() => patch({ enable_starfield: !settings.enable_starfield })}
              />
            </div>
            <div className="ml-toggle-row">
              <span>窗口浓淡（{Math.round(settings.glass_opacity * 100)}%）</span>
              <input
                type="range"
                min={0.68}
                max={0.98}
                step={0.02}
                value={settings.glass_opacity}
                onChange={(e) => patch({ glass_opacity: parseFloat(e.target.value) })}
                style={{ width: 170, accentColor: '#ff9ecb' }}
              />
            </div>
            {settings.hidden_app_ids.length > 0 && (
              <div className="ml-toggle-row" style={{ paddingTop: 4 }}>
                <span style={{ color: 'var(--sy-text-muted)' }}>
                  已隐藏 {settings.hidden_app_ids.length} 个不常用软件
                </span>
                <button
                  type="button"
                  className="ml-mini-ghost"
                  onClick={async () => {
                    try {
                      const updated = await invoke<AppSettings>('restore_hidden_apps');
                      onChange(updated);
                    } catch {
                      // ignore
                    }
                  }}
                >
                  全部恢复显示
                </button>
              </div>
            )}
          </div>

          {/* 绿色软件 / 免安装程序 */}
          <div className="ml-setting-card">
            <div className="ml-setting-title">
              <FolderPlus size={14} />
              <span>绿色软件 / 免安装程序</span>
            </div>
            <div style={{ fontSize: 11.5, color: 'var(--sy-text-muted)', lineHeight: 1.5 }}>
              平时你也可以直接用鼠标把软件或文件夹拖进主窗口松手，就会自动记住；或者点下面按钮手动添加：
            </div>
            <div style={{ display: 'flex', gap: 8 }}>
              <button
                type="button"
                className="ml-pill-btn active"
                onClick={handlePickManualApp}
                style={{ height: 34, padding: '0 13px' }}
              >
                <Plus size={13} />
                选择绿色软件
              </button>
              <button
                type="button"
                className="ml-pill-btn"
                onClick={handlePickFolder}
                style={{ height: 34, padding: '0 13px' }}
              >
                <FolderPlus size={13} />
                添加软件文件夹
              </button>
            </div>
            {settings.custom_scan_dirs.length > 0 && (
              <div className="ml-path-list">
                {settings.custom_scan_dirs.map((dir, idx) => (
                  <div className="ml-path-row" key={`${dir}-${idx}`}>
                    <span className="ml-path-text" title={dir}>
                      <span className="ml-path-name">文件夹</span>
                      {dir}
                    </span>
                    <button
                      type="button"
                      className="ml-path-del"
                      onClick={() => removeScanDir(idx)}
                      title="移除"
                    >
                      ×
                    </button>
                  </div>
                ))}
              </div>
            )}
            {settings.manual_apps.length > 0 && (
              <div className="ml-path-list">
                {settings.manual_apps.map((item, idx) => (
                  <div className="ml-path-row" key={`${item.path}-${idx}`}>
                    <span className="ml-path-text" title={item.path}>
                      <span className="ml-path-name">{item.name}</span>
                      {item.path}
                    </span>
                    <button
                      type="button"
                      className="ml-path-del"
                      onClick={() => removeManualApp(idx)}
                      title="移除"
                    >
                      ×
                    </button>
                  </div>
                ))}
              </div>
            )}
          </div>

          {/* 自定义小名/别名 */}
          <div className="ml-setting-card">
            <div className="ml-setting-title">
              <span>给软件起外号（比如“摸鱼”→“哔哩哔哩”）</span>
            </div>
            <div style={{ display: 'flex', gap: 8 }}>
              <input
                className="ml-field-input"
                placeholder="你习惯喊它什么"
                value={aliasText}
                onChange={(e) => setAliasText(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === 'Enter') addAlias();
                }}
              />
              <input
                className="ml-field-input"
                placeholder="软件真实名称"
                value={aliasTarget}
                onChange={(e) => setAliasTarget(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === 'Enter') addAlias();
                }}
              />
              <button
                type="button"
                className="ml-pill-btn active"
                onClick={addAlias}
                style={{ height: 36, padding: '0 14px', flexShrink: 0 }}
              >
                <Plus size={14} />
                添加
              </button>
            </div>
            {settings.custom_aliases.length > 0 && (
              <div className="ml-alias-chip-list">
                {settings.custom_aliases.map((item, idx) => (
                  <span className="ml-alias-chip" key={`${item.alias}-${idx}`}>
                    {item.alias} → {item.target_name}
                    <button type="button" onClick={() => removeAlias(idx)}>
                      ×
                    </button>
                  </span>
                ))}
              </div>
            )}
          </div>
        </div>

        <div
          style={{
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'space-between',
            gap: 10,
            padding: '12px 18px',
            borderTop: '1px solid rgba(255,255,255,0.09)',
          }}
        >
          <span style={{ fontSize: 12, color: '#ff7b93', flex: 1 }}>
            {saveError || ''}
          </span>
          <div style={{ display: 'flex', gap: 8, flexShrink: 0 }}>
            <button type="button" className="ml-pill-btn" onClick={onClose}>
              取消
            </button>
            <button type="button" className="ml-go-btn" onClick={handleSave} disabled={saving}>
              {saving ? '保存中…' : '保存设置'}
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
