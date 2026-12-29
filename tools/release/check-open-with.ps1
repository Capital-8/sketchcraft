# Installs each Windows installer in $Bundles for real and asks Windows about .skp files: SketchCraft must be offered in
# "Open with", must not become the default, and must leave nothing behind when it is uninstalled.
# Only for a throwaway Windows machine (.github/workflows/windows-installers.yml): it installs and uninstalls the app.
param([Parameter(Mandatory)][string]$Bundles)
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
  throw 'This installs and uninstalls SketchCraft and replaces the default app for .skp files. It only runs on a GitHub machine that is thrown away.'
}

Add-Type -TypeDefinition @'
using System; using System.Collections.Generic; using System.Runtime.InteropServices; using System.Text;
[ComImport, Guid("973810ae-9599-4b88-9e4d-6ee98c9552da"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IEnumAssocHandlers { [PreserveSig] int Next(int n, [MarshalAs(UnmanagedType.Interface)] out IAssocHandler h, out int got); }
[ComImport, Guid("f04061ac-1659-4a3f-a954-775aa57fc083"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IAssocHandler {
  [PreserveSig] int GetName([MarshalAs(UnmanagedType.LPWStr)] out string s);
  [PreserveSig] int GetUIName([MarshalAs(UnmanagedType.LPWStr)] out string s);
}
public static class Assoc {
  [DllImport("shell32.dll", CharSet = CharSet.Unicode)] static extern int SHAssocEnumHandlers(string ext, int filter, out IEnumAssocHandlers e);
  [DllImport("shlwapi.dll", CharSet = CharSet.Unicode)] static extern int AssocQueryStringW(int flags, int str, string assoc, string extra, StringBuilder o, ref int len);
  // every app Windows offers for the type: "path|name shown"
  public static string[] Offered(string ext) {
    var r = new List<string>(); IEnumAssocHandlers e;
    if (SHAssocEnumHandlers(ext, 0, out e) != 0) return r.ToArray();
    IAssocHandler h; int got;
    while (e.Next(1, out h, out got) == 0 && got == 1) { string p, n; h.GetName(out p); h.GetUIName(out n); r.Add(p + "|" + n); }
    return r.ToArray();
  }
  // the command a double-click runs
  public static string Default(string ext) { var b = new StringBuilder(2048); int n = 2048; return AssocQueryStringW(0, 1, ext, "open", b, ref n) == 0 ? b.ToString() : ""; }
}
'@

$failed = 0
function Check($ok, $what) { if ($ok) { "ok   $what" } else { "FAIL $what"; $script:failed++ } }
function Run($exe, $list) {
  $p = Start-Process $exe -ArgumentList $list -PassThru -Wait
  if ($p.ExitCode -notin 0, 3010) { throw "$exe $list ended with $($p.ExitCode)" }
}
$roots = 'HKCU:\Software\Classes', 'HKLM:\Software\Classes'

# a stand-in for SketchUp, the default for .skp on this machine
$other = "$env:RUNNER_TEMP\other.exe"
Copy-Item "$env:WINDIR\System32\notepad.exe" $other
New-Item -Force 'HKLM:\Software\Classes\OtherApp.skp\shell\open\command' -Value "`"$other`" `"%1`"" | Out-Null
New-Item -Force 'HKLM:\Software\Classes\.skp' -Value 'OtherApp.skp' | Out-Null
Check ([Assoc]::Default('.skp') -like '*other.exe*') 'before: the other app is the default'

function Installed($kind) {
  $key = $roots | ForEach-Object { "$_\Applications\sketchcraft-app.exe\shell\open\command" } | Where-Object { Test-Path $_ } | Select-Object -First 1
  Check ($null -ne $key) "${kind}: the open command is there"
  if ($key) {
    $command = (Get-Item $key).GetValue('')
    "     $command"
    Check ($command -match '^"([^"]+)" "%1"$' -and (Test-Path $Matches[1])) "${kind}: it runs a program that exists, with the file in quotes"
  }
  $offered = [Assoc]::Offered('.skp')
  $offered | ForEach-Object { "     offered: $_" }
  Check (@($offered | Where-Object { $_ -match 'sketchcraft' }).Count -eq 1) "${kind}: Open with offers SketchCraft once"
  "     a double-click runs: $([Assoc]::Default('.skp'))"
  Check ([Assoc]::Default('.skp') -like '*other.exe*') "${kind}: the other app is still the default"
}
function Gone($kind) {
  Check (-not ($roots | Where-Object { Test-Path "$_\Applications\sketchcraft-app.exe" })) "${kind} uninstalled: our entry is gone"
  Check (-not ([Assoc]::Offered('.skp') -match 'sketchcraft')) "${kind} uninstalled: Open with no longer offers it"
  Check ([Assoc]::Default('.skp') -like '*other.exe*') "${kind} uninstalled: the other app is still the default"
}

$setup = Get-ChildItem $Bundles -Recurse -Filter '*-setup.exe' | Select-Object -First 1
Run $setup.FullName '/S'
Installed 'setup.exe'
Run $setup.FullName '/S'   # installing over it, as an update does
Installed 'setup.exe again'
$un = Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*', 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*' -ErrorAction SilentlyContinue | Where-Object DisplayName -eq 'SketchCraft' | Select-Object -First 1
$dir = $un.InstallLocation.Trim('"')
Run "$dir\uninstall.exe" "/S _?=$dir"
Gone 'setup.exe'

$msi = Get-ChildItem $Bundles -Recurse -Filter '*.msi' | Select-Object -First 1
Run 'msiexec.exe' "/i `"$($msi.FullName)`" /qn /norestart"
Installed 'msi'
Run 'msiexec.exe' "/x `"$($msi.FullName)`" /qn /norestart"
Gone 'msi'

if ($failed) { "$failed failed"; exit 1 }
'all good'
