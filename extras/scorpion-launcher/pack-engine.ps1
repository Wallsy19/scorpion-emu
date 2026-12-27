# Fills emulator\ with what the launcher carries (src\engine.rs embeds both files):
#   vodka.exe    the engine's release build
#   files.pack   what lies beside it: SDL3, the shader replacements, the licences (Direct3D 12, DLSS and FSR come from their makers)
# Usage: pack-engine.ps1 -Engine <the engine's source folder> [-Release <folder of its release build>]
# The pack: "SCPACK1\n", then for each file: name length (u16), name (UTF-8, forward slashes), size (u64), bytes.
param([Parameter(Mandatory)][string]$Engine, [string]$Release = "$Engine\target\release")
$ErrorActionPreference = 'Stop'
$out = Join-Path $PSScriptRoot 'emulator'
New-Item -ItemType Directory -Force $out | Out-Null
$utf8 = New-Object Text.UTF8Encoding $false
$files = [ordered]@{}
foreach ($n in 'SDL3.dll', 'sdl3-license.txt') { $files[$n] = "$Release\$n" }
foreach ($f in Get-ChildItem -LiteralPath "$Release\shader-replace" -Recurse -File | Sort-Object FullName) {
    $files['shader-replace/' + $f.FullName.Substring("$Release\shader-replace\".Length).Replace('\', '/')] = $f.FullName
}
$licenses = [ordered]@{
    'LICENSE.txt' = 'LICENSE'; 'Archivo-OFL.txt' = 'crates\larp-overlay\assets\OFL.txt'
    'D3D12MA-LICENSE.txt' = 'crates\larp-gpu\d3d12ma\LICENSE.txt'; 'D3D12MA-NOTICES.txt' = 'crates\larp-gpu\d3d12ma\NOTICES.txt'
    'NIS-LICENSE.txt' = 'crates\larp-gpu\src\nis\LICENSE.txt'; 'Ultrawide-CREDITS.txt' = 'crates\larp-ultrawide\CREDITS.txt'
}
foreach ($k in $licenses.Keys) { $files["licenses/$k"] = "$Engine\$($licenses[$k])" }
$s = [IO.File]::Create("$out\files.pack.part")
try {
    $w = New-Object IO.BinaryWriter $s
    $w.Write($utf8.GetBytes("SCPACK1`n"))
    foreach ($k in $files.Keys) {
        $name = $utf8.GetBytes($k); $bytes = [IO.File]::ReadAllBytes($files[$k])
        $w.Write([uint16]$name.Length); $w.Write($name); $w.Write([uint64]$bytes.Length); $w.Write($bytes)
    }
    $w.Flush()
} finally { $s.Dispose() }
Move-Item -LiteralPath "$out\files.pack.part" "$out\files.pack" -Force
Copy-Item -LiteralPath "$Release\vodka.exe" "$out\vodka.exe" -Force
"files.pack: $($files.Count) files, $([math]::Round((Get-Item "$out\files.pack").Length/1MB,1)) MB; vodka.exe $((Get-FileHash "$out\vodka.exe").Hash.Substring(0,16))"
