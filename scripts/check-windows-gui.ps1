param(
    [string]$ExecutablePath = "src-tauri/target/release/personal-knowledge-base.exe"
)

$ErrorActionPreference = "Stop"
$resolvedExecutable = (Resolve-Path -LiteralPath $ExecutablePath).Path
$exeBytes = [System.IO.File]::ReadAllBytes($resolvedExecutable)
if ($exeBytes.Length -lt 64 -or [BitConverter]::ToUInt16($exeBytes, 0) -ne 0x5A4D) {
    throw "Not a Windows executable: $resolvedExecutable"
}
$peOffset = [BitConverter]::ToInt32($exeBytes, 0x3C)
if ($peOffset -lt 0 -or $peOffset + 94 -gt $exeBytes.Length -or [BitConverter]::ToUInt32($exeBytes, $peOffset) -ne 0x4550) {
    throw "Invalid PE header: $resolvedExecutable"
}
$subsystem = [BitConverter]::ToUInt16($exeBytes, $peOffset + 24 + 68)
if ($subsystem -ne 2) {
    throw "Expected Windows GUI subsystem (2), found $subsystem. A console executable (3) opens a black terminal window."
}
Write-Output "Verified Windows GUI executable (subsystem=2): $resolvedExecutable"
