#Requires -Version 5.1
# Worker-count comparison for the Rust `dev scan` on one larger generated tree.
#
# It never runs the legacy CLI and never takes a user-supplied scan root. The
# tree is generated under dev/benchmark/scale-v1, checked against its plan on
# every run, and never overwritten. Every measured run must report exactly
# the planned targets and sizes, so a faster setting cannot win by skipping.
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][string]$RustExe,
    [ValidateRange(3, 100)][int]$Runs = 9,
    # Comma-separated text, so the list survives `powershell.exe -File`.
    [ValidatePattern('^\d+(,\d+)*$')][string]$Workers = '1,2,4,8,16',
    [string[]]$ExtraArguments = @()
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if ([Environment]::OSVersion.Platform -ne [PlatformID]::Win32NT) { throw 'This benchmark requires Windows.' }
if (-not ('CleanDriveBenchmark.WindowsProcess' -as [type])) {
    Add-Type -Path (Join-Path $PSScriptRoot 'WindowsProcess.cs')
}

function Assert-PlainDirectory([string]$directory) {
    $flags = [IO.File]::GetAttributes($directory)
    if (($flags -band [IO.FileAttributes]::ReparsePoint) -or -not ($flags -band [IO.FileAttributes]::Directory)) {
        throw "Expected a plain directory (not a link): $directory"
    }
}

function Get-Median([double[]]$values) {
    [Array]::Sort($values)
    $middle = [int][Math]::Floor($values.Length / 2)
    if ($values.Length % 2) { return $values[$middle] }
    ($values[$middle - 1] + $values[$middle]) / 2
}

# The plan is the oracle: relative file path -> size, and target -> total size.
function Get-ScalePlan {
    $files = [ordered]@{}
    $targets = [ordered]@{}
    for ($p = 0; $p -lt 60; $p++) {
        $app = 'ws-{0:D2}/app' -f $p
        $add = {
            param([string]$relative, [int]$salt, [string]$target)
            $size = 96 + (($p * 31 + $salt * 17) % 400)
            $files["$app/$relative"] = $size
            if ($target) { $targets["$app/$target"] += $size }
        }
        foreach ($name in 'node_modules', 'dist', '.turbo') { $targets["$app/$name"] = 0 }
        for ($i = 0; $i -lt 20; $i++) { & $add ('src/file-{0:D2}.ts' -f $i) $i $null }
        for ($i = 0; $i -lt 10; $i++) { & $add ('.git/objects/o-{0:D2}' -f $i) $i $null }
        for ($k = 0; $k -lt 40; $k++) {
            $package = 'node_modules/pkg-{0:D2}' -f $k
            for ($i = 0; $i -lt 5; $i++) { & $add ("$package/index-$i.js") ($k + $i) 'node_modules' }
            for ($i = 0; $i -lt 10; $i++) { & $add ("$package/lib/mod-$i.js") ($k * 3 + $i) 'node_modules' }
            for ($i = 0; $i -lt 5; $i++) { & $add ("$package/dist/out-$i.js") ($k * 5 + $i) 'node_modules' }
        }
        for ($i = 0; $i -lt 30; $i++) { & $add ('dist/chunk-{0:D2}.js' -f $i) ($i * 7) 'dist' }
        for ($i = 0; $i -lt 20; $i++) { & $add ('.turbo/cache/part-{0:D2}.bin' -f $i) ($i * 11) '.turbo' }
        for ($i = 0; $i -lt 10; $i++) { & $add ('.turbo/logs/run-{0:D2}.log' -f $i) ($i * 13) '.turbo' }
    }
    [pscustomobject]@{ Files = $files; Targets = $targets }
}

function Initialize-ScaleFixture([string]$root, $plan) {
    if ([IO.Directory]::Exists($root)) {
        Assert-PlainDirectory $root
        $found = 0
        $bytes = 0L
        foreach ($file in [IO.Directory]::EnumerateFiles($root, '*', [IO.SearchOption]::AllDirectories)) {
            $relative = $file.Substring($root.Length + 1).Replace('\', '/')
            $length = ([IO.FileInfo]::new($file)).Length
            if (-not $plan.Files.Contains($relative) -or $plan.Files[$relative] -ne $length) {
                throw "Unexpected or changed fixture file: $file"
            }
            $found++
            $bytes += $length
        }
        if ($found -ne $plan.Files.Count) { throw "Fixture is incomplete: $root" }
        return $bytes
    }
    Write-Host "Generating $($plan.Files.Count) files under $root ..."
    [void][IO.Directory]::CreateDirectory($root)
    $bytes = 0L
    $made = [Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
    foreach ($entry in $plan.Files.GetEnumerator()) {
        $path = Join-Path $root $entry.Key
        $directory = [IO.Path]::GetDirectoryName($path)
        if ($made.Add($directory)) { [void][IO.Directory]::CreateDirectory($directory) }
        $content = [byte[]]::new($entry.Value)
        for ($offset = 0; $offset -lt $content.Length; $offset++) { $content[$offset] = 97 + ($offset % 26) }
        $file = [IO.File]::Open($path, [IO.FileMode]::CreateNew)
        try { $file.Write($content, 0, $content.Length) } finally { $file.Dispose() }
        $bytes += $entry.Value
    }
    $bytes
}

function Assert-Targets([byte[]]$stdout, [string]$root, $expected) {
    $report = ConvertFrom-Json -InputObject ([Text.UTF8Encoding]::new($false, $true).GetString($stdout))
    if ($report.status -cne 'complete') { throw "Scan was not complete: $($report.status)" }
    $seen = [Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
    foreach ($target in $report.targets) {
        if (-not $target.path.StartsWith("$root\", [StringComparison]::OrdinalIgnoreCase)) {
            throw "Target is not beneath the fixture: $($target.path)"
        }
        $relative = $target.path.Substring($root.Length + 1).Replace('\', '/')
        if (-not $seen.Add($relative)) { throw "Duplicate target: $relative" }
        if (-not $expected.Contains($relative) -or $target.size -ne $expected[$relative]) {
            throw "Unexpected target or size: $relative = $($target.size)"
        }
    }
    if ($seen.Count -ne $expected.Count) { throw "Missing targets: $($seen.Count) of $($expected.Count)" }
    $report
}

$repo = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$executable = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($RustExe)
if ([IO.Path]::GetExtension($executable) -ine '.exe') { throw 'Specify a built Rust .exe.' }
$benchmark = Join-Path $repo 'dev\benchmark'
$fixture = Join-Path $benchmark 'scale-v1'
$resultsBase = Join-Path $benchmark 'runs'
$ancestor = $repo
while ($ancestor) {
    Assert-PlainDirectory $ancestor
    $ancestor = [IO.Path]::GetDirectoryName($ancestor)
}
foreach ($directory in $benchmark, $resultsBase) { [void][IO.Directory]::CreateDirectory($directory) }

$plan = Get-ScalePlan
$logicalBytes = Initialize-ScaleFixture $fixture $plan
$runStamp = [DateTime]::UtcNow.ToString('yyyyMMddTHHmmssZ') + '-rust-scale-' + [Guid]::NewGuid().ToString('N').Substring(0, 8)
$results = Join-Path $resultsBase $runStamp
$temp = Join-Path $results 'tmp'
[void][IO.Directory]::CreateDirectory($temp)
Write-Host "Fixture: $($plan.Files.Count) files, $logicalBytes logical bytes, $($plan.Targets.Count) targets. Raw output: $results"

$rows = @(foreach ($count in [int[]]$Workers.Split(',')) {
    # `--top 0` lists every target, so each sample can be checked against the whole plan.
    $arguments = [string[]](@('dev', 'scan', $fixture, '--json', '--depth', '4', '--top', '0', '--workers', [string]$count) + $ExtraArguments)
    $samples = @(for ($i = 0; $i -le $Runs; $i++) {
        $sample = [CleanDriveBenchmark.WindowsProcess]::Measure($executable, $arguments, $fixture, $temp)
        if ($sample.ExitCode -ne 0) { throw "Scanner exited $($sample.ExitCode) with $count workers." }
        $report = Assert-Targets $sample.Stdout $fixture $plan.Targets
        [pscustomobject]@{
            Index = $i; WallMs = [Math]::Round($sample.WallMilliseconds, 3)
            PeakWorkingSetBytes = $sample.PeakWorkingSetBytes; StdoutBytes = $sample.Stdout.Length
            Entries = $report.visited.entries; Directories = $report.visited.directories
        }
    })
    $repeat = @($samples | Select-Object -Skip 1)
    $median = Get-Median $repeat.WallMs
    $row = [pscustomobject]@{
        Workers = $count; FirstMs = $samples[0].WallMs; MedianMs = $median
        MinMs = ($repeat.WallMs | Measure-Object -Minimum).Minimum
        MaxMs = ($repeat.WallMs | Measure-Object -Maximum).Maximum
        MedianPeakMiB = [Math]::Round((Get-Median $repeat.PeakWorkingSetBytes) / 1MB, 2)
        Entries = $repeat[0].Entries; Directories = $repeat[0].Directories
        EntriesPerSecond = [Math]::Round($repeat[0].Entries / ($median / 1000))
        StdoutBytes = $repeat[0].StdoutBytes; Samples = $samples
    }
    Write-Host ('workers {0,2}: first {1,8:N1} ms; median {2,8:N1} ms (min {3:N1}, max {4:N1}); peak {5:N2} MiB; {6:N0} entries/s' -f
        $count, $row.FirstMs, $row.MedianMs, $row.MinMs, $row.MaxMs, $row.MedianPeakMiB, $row.EntriesPerSecond)
    $row
})

$summary = [pscustomobject]@{
    Schema = 1; Run = $runStamp; Executable = $executable
    ExecutableSha256 = (Get-FileHash -LiteralPath $executable -Algorithm SHA256).Hash.ToLowerInvariant()
    ExecutableBytes = ([IO.FileInfo]::new($executable)).Length; ExtraArguments = $ExtraArguments
    Windows = [Environment]::OSVersion.VersionString; LogicalProcessors = [Environment]::ProcessorCount
    FixtureFiles = $plan.Files.Count; FixtureLogicalBytes = $logicalBytes; Targets = $plan.Targets.Count
    CachePolicy = 'First run recorded separately; no forced cold caches; wall time includes process start'
    Rows = $rows
}
[IO.File]::WriteAllText((Join-Path $results 'report.json'), (ConvertTo-Json -InputObject $summary -Depth 8) + "`n", [Text.UTF8Encoding]::new($false))
