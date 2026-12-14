#Requires -Version 7.0
<#
.SYNOPSIS
Render offline Weather fixtures with the real Direct2D app and widget code.
.EXAMPLE
./weather-preview.ps1 -Condition snow -Time night -Surface all
.EXAMPLE
./weather-preview.ps1 -Condition heavy-rain -From clear -FromTime sunrise -Wind 38 -Direction 245 -Live
.EXAMPLE
./weather-preview.ps1 -Condition all -Time sunset -Quality low -ReducedMotion
#>
[CmdletBinding()]
param(
    [ValidateNotNullOrEmpty()] [string[]]$Condition = @('partly-cloudy'),
    [ValidateSet('app','small','medium','large','all')] [string]$Surface = 'app',
    [ValidateSet('dawn','sunrise','day','noon','sunset','twilight','night')] [string]$Time = 'day',
    [ValidateSet('high','balanced','low')] [string]$Quality = 'high',
    [string]$From,
    [ValidateSet('dawn','sunrise','day','noon','sunset','twilight','night')] [string]$FromTime,
    [ValidateRange(0,1)] [double]$Progress,
    [ValidateRange(0,1)] [double]$Intensity,
    [ValidateRange(0,300)] [double]$Wind,
    [ValidateRange(0,360)] [double]$Direction,
    [ValidateRange(0,100)] [double]$Clouds,
    [ValidateRange(0,100000)] [double]$Visibility,
    [ValidateRange(-90,60)] [double]$Temperature,
    [ValidateRange(0,86400)] [double]$At,
    [ValidateRange(0,2000)] [double]$Scroll,
    [ValidateRange(0.5,4)] [double]$Scale = 1.5,
    [ValidateRange(0,3600)] [int]$Measure = 0,
    [ValidatePattern('^\d+x\d+$')] [string]$Viewport = '1070x768',
    [ValidateSet('leopard','sequoia','tahoe','golden')] [string]$Style = 'golden',
    [ValidateSet('standard','dark','glass','tinted')] [string]$WidgetStyle = 'standard',
    [string]$OutputDir = (Join-Path $env:TEMP 'WacOS-weather'),
    [string]$TargetDir = (Join-Path $PSScriptRoot '../target/weather-preview'),
    [switch]$Light,
    [switch]$SkyOnly,
    [switch]$ReducedMotion,
    [switch]$Live,
    [switch]$List
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
# Keep the Rust fixture table as the single source of scene names.
$names = @(Get-Content -LiteralPath "$root/comum/src/weather_sky/preview.rs" | ForEach-Object {
    if ($_ -match '^\s*\("([a-z-]+)", \w+, -?\d+\),') { $Matches[1] }
})
if ($names -notcontains 'unknown') { throw 'Unable to read the weather fixture catalog.' }
if ($List) { $names; return }
if ($Condition -contains 'all') { $Condition = $names }
foreach ($name in ($Condition + @($From))) {
    if ($name -and $name -cnotin $names -and $name -cnotmatch '^wmo-\d{1,3}$') {
        throw "Invalid condition '$name'. Run with -List for the available profiles."
    }
}
if ($Live -and ($Surface -ne 'app' -or $Condition.Count -ne 1)) {
    throw 'Live preview opens one Weather window. Use photo mode for widgets or batches.'
}
$surfaces = if ($Surface -eq 'all') { 'app','small','medium','large' } else { $Surface.ToLowerInvariant() }
$targets = @()
if ($surfaces -contains 'app') { $targets += '-p','wacos-clima' }
if ($Surface -ne 'app') { $targets += '-p','wacos-shell' }
$TargetDir = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($TargetDir)
# Build the feature explicitly in a separate directory. Never launch an installed Shell.
& cargo build --release --locked --manifest-path "$root/Cargo.toml" --target-dir $TargetDir --features weather-preview @targets
if ($LASTEXITCODE) { throw 'Could not build the preview binaries.' }

$dest = (New-Item -ItemType Directory -Force -Path $OutputDir).FullName
$profileDir = Join-Path $dest '.fixture'
$null = New-Item -ItemType Directory -Force -Path "$profileDir/Shell", "$profileDir/Local"
$theme = if ($Light) { 'claro' } else { 'escuro' }
$icons = @{standard='padrao'; dark='escuro'; glass='transparente'; tinted='tingido'}[$WidgetStyle]
@('idioma=en','temperatura=c',"tema=$theme") | Set-Content -LiteralPath "$profileDir/Shell/ajustes.txt" -Encoding utf8BOM
$options = @("--sky-time=$($Time.ToLowerInvariant())", "--quality=$($Quality.ToLowerInvariant())", "--measure=$Measure")
foreach ($key in 'Progress','Intensity','Wind','Direction','Clouds','Visibility','Temperature','At','Scroll') {
    if ($PSBoundParameters.ContainsKey($key)) {
        $value = $PSBoundParameters[$key].ToString([Globalization.CultureInfo]::InvariantCulture)
        $options += "--$($key.ToLowerInvariant())=$value"
    }
}
if ($ReducedMotion) { $options += '--reduced-motion' }
if ($From) { $options += "--from=$From" }
if ($FromTime) { $options += "--from-time=$($FromTime.ToLowerInvariant())" }
$Style = $Style.ToLowerInvariant()
foreach ($name in $Condition) {
    foreach ($view in $surfaces) {
        $base = Join-Path $dest "$name-$Time-$view"
        $png = "$base.png"
        $flags = $options + @("--weather=$name","--surface=$view")
        if ($view -eq 'app') {
            $binary = 'WacOSWeather.exe'
            $flags += @("--viewport=$Viewport",'--estilo',$Style,'--tema',$theme)
            if ($SkyOnly) { $flags += '--sky-only' }
            if ($Live) { $flags += @('--timings',$base) }
            else { $flags += @('--foto',$png,'--foto-espera','30') }
        } else {
            $binary = 'WacOSShell.exe'
            $zoom = $Scale.ToString([Globalization.CultureInfo]::InvariantCulture)
            $flags += @("--foto=$png","--escala=$zoom","--tema=$Style","--$theme",
                       '--ajuste=idioma=en','--ajuste=temperatura=c',"--ajuste=estilo_icones=$icons")
        }
        $info = [Diagnostics.ProcessStartInfo]::new("$TargetDir/release/$binary")
        $info.UseShellExecute = $false
        $info.WorkingDirectory = $root
        $info.Environment['APPDATA'] = $profileDir
        $info.Environment['LOCALAPPDATA'] = "$profileDir/Local"
        if (!$Live) { $info.WindowStyle = 'Hidden' }
        foreach ($flag in $flags) { $info.ArgumentList.Add($flag) }
        $start = [datetime]::UtcNow
        $process = [Diagnostics.Process]::Start($info)
        try {
            if ($Live -and !$Measure) {
                $process.WaitForExit()
            } elseif (!$process.WaitForExit(60000 + 500 * $Measure)) {
                # A covered, hidden or suspended window legitimately stops animating.
                # Never force the clock to run just to finish a benchmark.
                if (!$process.HasExited) {
                    $null = $process.CloseMainWindow()
                    if (!$process.WaitForExit(3000)) { $process.Kill() }
                }
                throw "Timed out rendering $name on $view. Keep a live benchmark visible."
            }
            if ($process.ExitCode) { throw "$binary returned $($process.ExitCode) for $name on $view." }
            if (!$Live) {
                $result = Get-Item -LiteralPath $png
                if (!$result.Length -or $result.LastWriteTimeUtc -lt $start.AddSeconds(-1)) {
                    throw "Missing or stale capture $png"
                }
                $result.FullName
            }
            if ($Measure) {
                $logs = if ($Live) { "$base.medir.txt", "$base.interval.medir.txt" } else { "$png.medir.txt" }
                foreach ($log in $logs) {
                    $result = Get-Item -LiteralPath $log
                    if (!$result.Length -or $result.LastWriteTimeUtc -lt $start.AddSeconds(-1)) {
                        throw "Missing or stale timing data $log"
                    }
                    Get-Content -LiteralPath $log
                }
            }
        } finally {
            $process.Dispose()
        }
    }
}
