# Registers the native Windows Explorer file icon for `.esc` (Escrow Source File)
# in per-user registry (HKCU) — requires no Administrator privileges.

$ErrorActionPreference = "Stop"

$repoRoot = Split-Path -Parent $PSScriptRoot
$srcFileIcon = Join-Path $repoRoot "assets\icons\escrow_file.ico"
$srcExeIcon  = Join-Path $repoRoot "assets\icons\escrow_exe.ico"

if (-not (Test-Path $srcFileIcon)) {
    throw "Missing icon file: $srcFileIcon"
}

$installDir = Join-Path $env:LOCALAPPDATA "Escrow\icons"
New-Item -ItemType Directory -Force -Path $installDir | Out-Null

$dstFileIcon = Join-Path $installDir "escrow_file.ico"
$dstExeIcon  = Join-Path $installDir "escrow_exe.ico"
Copy-Item -Force $srcFileIcon $dstFileIcon
if (Test-Path $srcExeIcon) {
    Copy-Item -Force $srcExeIcon $dstExeIcon
}

# Register `.esc` extension -> ProgId `EscrowSourceFile` (per-user HKCU)
$extKey = "HKCU:\Software\Classes\.esc"
New-Item -Path $extKey -Force | Out-Null
Set-ItemProperty -Path $extKey -Name "(Default)" -Value "EscrowSourceFile"
Set-ItemProperty -Path $extKey -Name "PerceivedType" -Value "text"
Set-ItemProperty -Path $extKey -Name "Content Type" -Value "text/plain"

$progIdKey = "HKCU:\Software\Classes\EscrowSourceFile"
New-Item -Path $progIdKey -Force | Out-Null
Set-ItemProperty -Path $progIdKey -Name "(Default)" -Value "Escrow Source File"

$iconKey = "$progIdKey\DefaultIcon"
New-Item -Path $iconKey -Force | Out-Null
Set-ItemProperty -Path $iconKey -Name "(Default)" -Value "`"$dstFileIcon`",0"

# Notify Windows Explorer to refresh file-type icons immediately
Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class EscrowShellNotify {
    [DllImport("shell32.dll", CharSet = CharSet.Auto, SetLastError = true)]
    public static extern void SHChangeNotify(uint wEventId, uint uFlags, IntPtr dwItem1, IntPtr dwItem2);
}
"@
[EscrowShellNotify]::SHChangeNotify(0x08000000, 0x0000, [IntPtr]::Zero, [IntPtr]::Zero)

Write-Host "Registered .esc icon -> $dstFileIcon"
Write-Host "Windows Shell notified (SHCNE_ASSOCCHANGED)."
