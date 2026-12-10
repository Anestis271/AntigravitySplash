# agy-splash

Windows 平台无侵入式 **Google Antigravity (Agy)** 开屏动画启动器（Rust + Tauri v2 + Win32/DWM + DirectComposition + 2× SSAA Canvas 2D）。

## 特性

- **零修改 Antigravity 本体**：不碰 `Antigravity.exe` 和 `app.asar`，完全免疫自动更新与签名校验。
- **高刷新率液态霓虹一笔画**：
  - 全解析三次贝塞尔曲线 + 2× SSAA 离屏抗锯齿 + 独立低分辨率各向同性高斯辉光（锁满显示器原生高刷）；
  - `Welcome` 连续一笔画 + `Anestis` 顺时针 $G^1$ 相切切入官方 Antigravity `'A'` 轮廓；
  - Logo 闭合后 `560ms` $C^1$ 连续渐入弧长微分段巡航流光，收尾时以同一套光笔语言「一笔收光」回流至顶峰散焦熄灭。
- **单任务栏图标无缝归并**：通过 `STARTF_TITLEISLINKNAME` 与开始菜单 `Antigravity.lnk` AUMID 锚点保留原生 `electron.app.Antigravity`，固定任务栏及系统托盘唤醒均归并至同一图标。
- **纯净 DirectComposition 覆盖层**：`noRedirectionBitmap` + `WS_POPUP` + `WS_EX_TOOLWINDOW` + `DWMWA_CLOAK` 原子显隐 + Windows 11 Fluent 弹性入场，直接读取 `%APPDATA%\Antigravity\window_state.json` 精准对齐位置、圆角与最大化状态（零闪白、零空心边框、零双层阴影、零白角、零遮挡休眠）。
- **真正等待 Agy + Obsidian Prism UI 全部就绪**：内置 `obsidian-prism` 注入日志门控（`daemon.log`）+ `PrintWindow(..., PW_CLIENTONLY | PW_RENDERFULLCONTENT)` 多区域视觉结构稳定性校验（连续 3 帧稳定），避免未注入主题前的半成品界面露出。
- **实用防打扰**：支持 `Esc` / 双击一键跳过、单实例已打开时直接切回前台、冷却时间、每日首开模式、`--preview` 预览模式与 `--inspect-agy` 窗口状态诊断。

## 快速使用

### 1. 编译并部署发布版

```powershell
cd D:\Repositories\agy-splash\src-tauri
cargo build --release
Copy-Item .\target\release\agy-splash.exe ..\dist\agy-splash.exe -Force
```

### 2. 独立预览动画（不影响正在运行的 Agy）

```powershell
.\dist\agy-splash.exe --preview
# 自定义 Logo 成型后的模拟等待时长（毫秒）
.\dist\agy-splash.exe --preview --preview-hold 2500
```

### 3. 接入任务栏与桌面快捷方式

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\install-shortcut.ps1
```

- 脚本会自动备份原始快捷方式到 `%LOCALAPPDATA%\agy-splash\shortcut-backups\`；
- 任务栏固定图标与桌面快捷方式会指向 `dist\agy-splash.exe`（保留 `electron.app.Antigravity` AUMID 与 `--remote-debugging-port=0`）；
- 开始菜单的 `Antigravity.lnk` 会刻意保留指向原始 `Antigravity.exe`，作为 Windows 11 托盘唤醒与单图标归并的 AUMID 锚点。

### 4. 一键还原原始快捷方式

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\restore-shortcut.ps1
```

## 配置文件 (`config.json`)

优先读取与 `agy-splash.exe` 同目录的 `config.json`（[dist/config.json](file:///D:/Repositories/agy-splash/dist/config.json)），其次自动生成并读取 `%APPDATA%\agy-splash\config.json`：

```json
{
  "greeting": "Welcome Anestis",
  "antigravity_exe": "",
  "extra_args": ["--remote-debugging-port=0"],
  "speed": 1.0,
  "min_logo_hold_ms": 380,
  "ready_timeout_ms": 15000,
  "cooldown_minutes": 0,
  "only_first_launch_of_day": false,
  "skip_if_already_running": true,
  "allow_esc_skip": true,
  "enable_debug_log": true,
  "wait_for_obsidian_prism": true,
  "obsidian_prism_log_path": "",
  "post_prism_settle_ms": 550,
  "corner_radius": 8
}
```

诊断日志位于：`%LOCALAPPDATA%\agy-splash\splash.log`（日常使用稳定后可将 `enable_debug_log` 设为 `false` 关闭日志写入）。
