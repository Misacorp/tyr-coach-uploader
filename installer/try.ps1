# Installs the .msi, connects like a player would, uploads a made-up replay and removes it all.
# Only for a throwaway Windows machine: it uses the real folders of the current user.
param([string]$Shots = "target\shots")
$ErrorActionPreference = "Stop"
Set-Location "$PSScriptRoot\.."
if (-not $env:CI) { throw "Only for a throwaway Windows machine" }
New-Item -ItemType Directory -Force $Shots | Out-Null
$msi = (Get-ChildItem target\Tyr-Coach-Uploader-*.msi).FullName
$home_ = "$env:LOCALAPPDATA\Programs\Tyr Coach Uploader"
$program = "$home_\Tyr Coach Uploader.exe"
$run = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run"
$saved = "$env:LOCALAPPDATA\Tyr Coach\uploader.json"
$log = "target\receiver.log"

Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type @"
using System; using System.Runtime.InteropServices;
public static class Win {
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindowW(string c, string t);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindowExW(IntPtr p, IntPtr after, string c, string t);
  [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr w, uint m, IntPtr a, IntPtr b);
}
"@
function Shot($name) {
  try {
    $size = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $image = New-Object System.Drawing.Bitmap $size.Width, $size.Height
    [System.Drawing.Graphics]::FromImage($image).CopyFromScreen(0, 0, 0, 0, $image.Size)
    $image.Save((Join-Path (Resolve-Path $Shots) "$name.png"))
  } catch { Write-Host "No picture of $name" }
}
function Until($what, [scriptblock]$test) {
  foreach ($i in 1..60) {
    if (& $test) { Write-Host "ok   $what"; return }
    Start-Sleep -Milliseconds 500
  }
  Shot "failed"
  if (Test-Path $log) { Get-Content $log | Write-Host }
  throw "Not reached: $what"
}
function Msi($words) {
  $done = Start-Process msiexec -ArgumentList $words -Wait -PassThru
  if ($done.ExitCode) { throw "msiexec ended with $($done.ExitCode)" }
}
$any = [NullString]::Value
function Window($class, $title = $any) { [Win]::FindWindowW($class, $title) }
function Dialog { Window "#32770" "Tyr Coach Uploader" }
function Press($label) {
  $button = [Win]::FindWindowExW((Dialog), [IntPtr]::Zero, "Button", $label)
  if ($button -eq [IntPtr]::Zero) { throw "No button $label" }
  # BM_CLICK
  [Win]::PostMessageW($button, 0x00F5, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
}
function Menu($name, $letter) {
  # What Windows sends to the icon after a right click.
  [Win]::PostMessageW((Window "tray_icon_app"), 6002, [IntPtr]::Zero, [IntPtr]0x0204) | Out-Null
  Until "the menu opens" { (Window "#32768") -ne [IntPtr]::Zero }
  Start-Sleep 1; Shot $name
  # WM_CHAR
  [Win]::PostMessageW((Window "#32768"), 0x0102, [IntPtr][int][char]$letter, [IntPtr]::Zero) | Out-Null
}

cargo build --example receiver --locked
$receiver = Start-Process target\debug\examples\receiver.exe "8787 test-key-1" -PassThru -NoNewWindow -RedirectStandardOutput $log
try {
  Msi "/i `"$msi`" /qn"
  Until "the program is installed" { Test-Path $program }
  Until "it starts with Windows" { (Get-ItemProperty $run)."Tyr Coach Uploader" -eq "`"$program`"" }
  Until "it is in the Start menu" { Test-Path "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\Tyr Coach Uploader.lnk" }

  Start-Process $program
  Until "it says what to do first" { (Dialog) -ne [IntPtr]::Zero }
  Start-Sleep 1; Shot "welcome"; Press "OK"
  Until "the welcome closes" { (Dialog) -eq [IntPtr]::Zero }

  $replays = "$env:LOCALAPPDATA\Tyr\Saved\Demos"
  New-Item -ItemType Directory -Force $replays | Out-Null
  $bytes = [byte[]](0x7f, 0xe2, 0xa2, 0x1c, 7, 0, 0, 0) + [byte[]]::new(24) + [byte[]](1, 2, 3)
  [IO.File]::WriteAllBytes("$replays\TyrReplay1.replay", $bytes)

  Set-Clipboard "http://127.0.0.1:8787/#test-key-1"
  Menu "menu" "c"
  Until "it asks before it sends anything" { (Dialog) -ne [IntPtr]::Zero }
  if (Get-Content $log) { throw "Sent something without asking" }
  Start-Sleep 1; Shot "question"; Press "&Yes"
  Until "the replay arrives" { (Get-Content $log) -contains "PUT 201" }
  Until "the invite is saved" { Test-Path $saved }
  Start-Sleep 1; Menu "connected" "d"
  Until "disconnecting deletes the invite" { -not (Test-Path $saved) }

  Msi "/x `"$msi`" /qn"
  Until "the program stops" { -not (Get-Process "Tyr Coach Uploader" -ErrorAction SilentlyContinue) }
  Until "its folder is gone" { -not (Test-Path $home_) }
  Until "it no longer starts with Windows" { -not (Get-ItemProperty $run -ErrorAction SilentlyContinue)."Tyr Coach Uploader" }
} finally {
  Stop-Process $receiver -ErrorAction SilentlyContinue
}
