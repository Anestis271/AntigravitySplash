param(
    [string]$LauncherExe = "",
    [string]$AntigravityExe = "$env:LOCALAPPDATA\Programs\antigravity\Antigravity.exe",
    [switch]$IncludeDesktop = $true,
    [switch]$IncludeStartMenu = $false,
    [switch]$IncludeTaskbar = $true
)

$ErrorActionPreference = "Stop"

if ([string]::IsNullOrWhiteSpace($LauncherExe)) {
    $scriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
    $repoRoot = Split-Path -Parent $scriptDir
    $candidates = @(
        (Join-Path $repoRoot "dist\agy-splash.exe"),
        (Join-Path $repoRoot "src-tauri\target\release\agy-splash.exe"),
        (Join-Path $scriptDir "agy-splash.exe")
    )
    $LauncherExe = $candidates | Where-Object { Test-Path $_ } | Select-Object -First 1
}

if (-not $LauncherExe -or -not (Test-Path $LauncherExe)) {
    throw "Cannot find agy-splash.exe. Build release first or pass -LauncherExe <path>."
}
$LauncherExe = (Resolve-Path $LauncherExe).Path

if (-not (Test-Path $AntigravityExe)) {
    Write-Warning "Antigravity.exe not found at $AntigravityExe; icon fallback will use launcher exe."
    $iconSource = $LauncherExe
} else {
    $iconSource = (Resolve-Path $AntigravityExe).Path
}

Add-Type @"
using System;
using System.Runtime.InteropServices;
using System.Text;

[ComImport, Guid("00021401-0000-0000-C000-000000000046")]
public class ShellLinkCoClass {}

[ComImport, InterfaceType(ComInterfaceType.InterfaceIsIUnknown), Guid("000214F9-0000-0000-C000-000000000046")]
public interface IShellLinkW {
    void GetPath([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder pszFile, int cchMaxPath, IntPtr pfd, uint fFlags);
    void GetIDList(out IntPtr ppidl);
    void SetIDList(IntPtr pidl);
    void GetDescription([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder pszName, int cchMaxName);
    void SetDescription([MarshalAs(UnmanagedType.LPWStr)] string pszName);
    void GetWorkingDirectory([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder pszDir, int cchMaxPath);
    void SetWorkingDirectory([MarshalAs(UnmanagedType.LPWStr)] string pszDir);
    void GetArguments([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder pszArgs, int cchMaxPath);
    void SetArguments([MarshalAs(UnmanagedType.LPWStr)] string pszArgs);
    void GetHotkey(out short pwHotkey);
    void SetHotkey(short wHotkey);
    void GetShowCmd(out int piShowCmd);
    void SetShowCmd(int iShowCmd);
    void GetIconLocation([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder pszIconPath, int cchIconPath, out int piIcon);
    void SetIconLocation([MarshalAs(UnmanagedType.LPWStr)] string pszIconPath, int iIcon);
    void SetRelativePath([MarshalAs(UnmanagedType.LPWStr)] string pszPathRel, uint dwReserved);
    void Resolve(IntPtr hwnd, uint fFlags);
    void SetPath([MarshalAs(UnmanagedType.LPWStr)] string pszFile);
}

[ComImport, InterfaceType(ComInterfaceType.InterfaceIsIUnknown), Guid("0000010b-0000-0000-C000-000000000046")]
public interface IPersistFile {
    void GetClassID(out Guid pClassID);
    [PreserveSig] int IsDirty();
    void Load([MarshalAs(UnmanagedType.LPWStr)] string pszFileName, uint dwMode);
    void Save([MarshalAs(UnmanagedType.LPWStr)] string pszFileName, [MarshalAs(UnmanagedType.Bool)] bool fRemember);
    void SaveCompleted([MarshalAs(UnmanagedType.LPWStr)] string pszFileName);
    void GetCurFile([MarshalAs(UnmanagedType.LPWStr)] out string ppszFileName);
}

[StructLayout(LayoutKind.Sequential, Pack = 4)]
public struct PROPERTYKEY {
    public Guid fmtid;
    public uint pid;
}

[StructLayout(LayoutKind.Explicit, Size = 24)]
public struct PROPVARIANT {
    [FieldOffset(0)] public ushort vt;
    [FieldOffset(8)] public IntPtr ptrVal;
}

[ComImport, InterfaceType(ComInterfaceType.InterfaceIsIUnknown), Guid("886D8EEB-8CF2-4446-8D02-CDBA1DBDCF99")]
public interface IPropertyStore {
    int GetCount(out uint cProps);
    int GetAt(uint iProp, out PROPERTYKEY pkey);
    int GetValue(ref PROPERTYKEY key, out PROPVARIANT pv);
    int SetValue(ref PROPERTYKEY key, ref PROPVARIANT pv);
    int Commit();
}

public static class ShortcutHelper {
    [DllImport("ole32.dll")]
    private static extern int PropVariantClear(ref PROPVARIANT pvar);

    [DllImport("shell32.dll")]
    public static extern void SHChangeNotify(int wEventId, uint uFlags, IntPtr dwItem1, IntPtr dwItem2);

    public static void UpdateShortcut(string lnkPath, string targetExe, string workingDir, string args, string iconExe, string aumid) {
        var obj = new ShellLinkCoClass();
        var link = (IShellLinkW)obj;
        var file = (IPersistFile)obj;

        if (System.IO.File.Exists(lnkPath)) {
            file.Load(lnkPath, 0x00000002); // STGM_READWRITE
        }

        link.SetPath(targetExe);
        link.SetWorkingDirectory(workingDir);
        link.SetArguments(args);
        link.SetIconLocation(iconExe, 0);
        link.SetDescription("Antigravity (with Splash Animation)");

        var store = (IPropertyStore)obj;
        var pkey = new PROPERTYKEY {
            fmtid = new Guid("9F4C2855-9F79-4B39-A8D0-E1D42DE1D5F3"),
            pid = 5 // System.AppUserModel.ID
        };
        var pv = new PROPVARIANT {
            vt = 31, // VT_LPWSTR
            ptrVal = Marshal.StringToCoTaskMemUni(aumid)
        };
        try {
            store.SetValue(ref pkey, ref pv);
            store.Commit();
        } finally {
            PropVariantClear(ref pv);
        }

        file.Save(lnkPath, true);
        Marshal.ReleaseComObject(obj);
    }
}
"@

$backupDir = Join-Path $env:LOCALAPPDATA "agy-splash\shortcut-backups"
New-Item -ItemType Directory -Force -Path $backupDir | Out-Null

$targets = @()
if ($IncludeTaskbar) {
    $targets += @{ Name = "Taskbar"; Path = "$env:APPDATA\Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar\Antigravity.lnk" }
}
if ($IncludeStartMenu) {
    $targets += @{ Name = "StartMenu"; Path = "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\Antigravity.lnk" }
}
if ($IncludeDesktop) {
    $targets += @{ Name = "Desktop"; Path = "$env:USERPROFILE\Desktop\Antigravity.lnk" }
}

$workDir = Split-Path -Parent $LauncherExe
$aumid = "electron.app.Antigravity"
$argsStr = "--remote-debugging-port=0"
$updated = 0

# IMPORTANT for Windows 11 Taskbar single-icon grouping:
# Start Menu\Programs\Antigravity.lnk MUST keep targeting Antigravity.exe with AUMID=electron.app.Antigravity
# so Windows Shell always resolves Antigravity.exe (whether launched via agy-splash, System Tray, or CLI)
# to electron.app.Antigravity and merges it onto the single pinned taskbar icon!
$startMenuLnk = "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\Antigravity.lnk"
if (-not $IncludeStartMenu) {
    $smBak = Join-Path $backupDir "Antigravity_StartMenu.lnk.bak"
    if (Test-Path $smBak) {
        Copy-Item -Path $smBak -Destination $startMenuLnk -Force
        Write-Host "[Anchor] Restored StartMenu shortcut as Antigravity.exe AUMID anchor -> $startMenuLnk"
    } elseif (Test-Path $AntigravityExe) {
        $agyDir = Split-Path -Parent $AntigravityExe
        [ShortcutHelper]::UpdateShortcut($startMenuLnk, $AntigravityExe, $agyDir, $argsStr, $iconSource, $aumid)
        Write-Host "[Anchor] Ensured StartMenu shortcut targets Antigravity.exe with AUMID '$aumid'"
    }
}

foreach ($t in $targets) {
    if (Test-Path $t.Path) {
        $bak = Join-Path $backupDir ("Antigravity_" + $t.Name + ".lnk.bak")
        if (-not (Test-Path $bak)) {
            Copy-Item -Path $t.Path -Destination $bak -Force
            Write-Host "[Backup] $($t.Name) -> $bak"
        }
        [ShortcutHelper]::UpdateShortcut($t.Path, $LauncherExe, $workDir, $argsStr, $iconSource, $aumid)
        Write-Host "[Updated] $($t.Name): $($t.Path)"
        Write-Host "          Target = $LauncherExe"
        Write-Host "          AUMID  = $aumid"
        $updated++
    } else {
        Write-Host "[Skip] $($t.Name) shortcut not found at $($t.Path)"
    }
}

[ShortcutHelper]::SHChangeNotify(0x08000000, 0, [IntPtr]::Zero, [IntPtr]::Zero)
Write-Host "`nDone! Updated $updated shortcut(s). Taskbar icon keeps AUMID '$aumid' so Antigravity groups onto the same pinned icon."
