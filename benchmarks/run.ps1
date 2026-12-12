#Requires -Version 5.1
[CmdletBinding(DefaultParameterSetName = 'Legacy')]
param(
    [Parameter(ParameterSetName = 'Legacy')][string]$LegacyRoot,
    [Parameter(ParameterSetName = 'Rust', Mandatory = $true)][string]$RustExe,
    [ValidateRange(5, 100)][int]$Runs = 5
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'fixtures.ps1')
if ([Environment]::OSVersion.Platform -ne [PlatformID]::Win32NT) { throw 'This benchmark requires Windows.' }
if (-not ('CleanDriveBenchmark.WindowsProcess' -as [type])) {
    Add-Type -Path (Join-Path $PSScriptRoot 'WindowsProcess.cs')
}

function Assert-PlainDirectory([string]$directory) {
    try { $flags = [IO.File]::GetAttributes($directory) }
    catch [IO.FileNotFoundException] { return }
    catch [IO.DirectoryNotFoundException] { return }
    if (($flags -band [IO.FileAttributes]::ReparsePoint) -or -not ($flags -band [IO.FileAttributes]::Directory)) {
        throw "Expected a plain directory (not a link): $directory"
    }
}

function Get-LocalPath([string]$name) {
    $path = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($name)
    if ($path -notmatch '^[A-Za-z]:\\') { throw "Expected a local drive path: $name" }
    $path
}

function Get-PayloadFiles {
    if ($RustExe) { Get-Item -LiteralPath $executable; return }
    foreach ($name in 'package.json', 'README.md') {
        Get-Item -LiteralPath (Join-Path $cliRoot $name)
    }
    foreach ($name in 'bin', 'src') {
        Get-ChildItem -LiteralPath (Join-Path $cliRoot $name) -File -Recurse -Force
    }
}

function Get-PayloadManifest {
    foreach ($file in Get-PayloadFiles | Sort-Object FullName) {
        if ($file.PSIsContainer) { throw "Expected a payload file: $($file.FullName)" }
        $relative = if ($RustExe) { $file.Name } else { $file.FullName.Substring($cliRoot.Length + 1).Replace('\', '/') }
        [pscustomobject]@{
            Path = $relative; Bytes = $file.Length
            Sha256 = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
        }
    }
}

function Assert-Targets([byte[]]$bytes, [string]$root, $expected) {
    $report = ConvertFrom-Json -InputObject ([Text.UTF8Encoding]::new($false, $true).GetString($bytes))
    if ($report.targets -isnot [array]) { throw 'JSON targets must be an array.' }
    $seen = [Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
    foreach ($target in $report.targets) {
        if ($target.path -isnot [string] -or $target.size -isnot [ValueType] -or $target.size -is [bool]) {
            throw 'Each target must have a path string and a numeric size.'
        }
        $path = $target.path.Replace('/', '\')
        if ($path.StartsWith('\\?\', [StringComparison]::Ordinal)) { $path = $path.Substring(4) }
        if (-not $path.StartsWith("$root\", [StringComparison]::OrdinalIgnoreCase)) {
            throw "Target is not an absolute path beneath the fixture: $path"
        }
        $relative = $path.Substring($root.Length + 1).Replace('\', '/')
        if (-not $seen.Add($relative)) { throw "Duplicate target: $relative" }
        if (-not $expected.Contains($relative) -or $target.size -ne $expected[$relative]) {
            throw "Unexpected target or byte size: $relative = $($target.size) (expected: $($expected[$relative]))"
        }
    }
    foreach ($path in $expected.Keys) {
        if (-not $seen.Contains($path)) { throw "Missing expected target: $path" }
    }
}

function Get-Median([double[]]$values) {
    [Array]::Sort($values)
    $middle = [int][Math]::Floor($values.Length / 2)
    if ($values.Length % 2) { return $values[$middle] }
    ($values[$middle - 1] + $values[$middle]) / 2
}

$repo = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
if ($RustExe) {
    $implementation = 'rust'
    $executable = Get-LocalPath $RustExe
    if ([IO.Path]::GetExtension($executable) -ine '.exe') { throw 'Specify a built Rust .exe.' }
    $prefix = @()
    $sourceRoot = Split-Path $executable -Parent
    $runtime = $null
    $payloadScope = 'Rust exe only, no external/shared runtime, sidecars or debug companions counted'
} else {
    $implementation = 'legacy'
    $sourceRoot = if ($LegacyRoot) { Get-LocalPath $LegacyRoot } else { $repo }
    $cliRoot = Join-Path $sourceRoot 'cli'
    $entry = Join-Path $cliRoot 'bin\cleandrive.js'
    if (-not [IO.File]::Exists($entry)) { throw "Cannot find the legacy entrypoint: $entry" }
    $prefix = @($entry)
    $node = Get-Command node.exe -CommandType Application | Select-Object -First 1
    $executable = $node.Source
    $runtime = [Diagnostics.FileVersionInfo]::GetVersionInfo($executable).ProductVersion
    $payloadScope = 'Uncompressed bin/**, src/**, package.json and README.md; excludes Node, robocopy and other shared runtime files'
}
$beforePayload = @(Get-PayloadManifest)

$dev = Join-Path $repo 'dev'
$benchmark = Join-Path $dev 'benchmark'
$fixtureBase = Join-Path $benchmark 'fixtures-v1'
$resultsBase = Join-Path $benchmark 'runs'
$ancestor = $repo
while ($ancestor) {
    Assert-PlainDirectory $ancestor
    $ancestor = [IO.Path]::GetDirectoryName($ancestor)
}
foreach ($dir in $dev, $benchmark, $fixtureBase, $resultsBase) {
    Assert-PlainDirectory $dir
    [void][IO.Directory]::CreateDirectory($dir)
}
$volume = [IO.DriveInfo]::new([IO.Path]::GetPathRoot($benchmark))
if ($volume.DriveFormat -ne 'NTFS' -or $volume.DriveType -ne [IO.DriveType]::Fixed) {
    throw 'Fixtures require a fixed NTFS volume.'
}
$clusterBytes = [CleanDriveBenchmark.WindowsProcess]::ClusterBytes($volume.RootDirectory.FullName)
$runStamp = [DateTime]::UtcNow.ToString('yyyyMMddTHHmmssZ') + "-$implementation-" + [Guid]::NewGuid().ToString('N').Substring(0, 8)
$results = Join-Path $resultsBase $runStamp
$temp = Join-Path $results 'tmp'
[void][IO.Directory]::CreateDirectory($temp)
Write-Host "Raw output: $results"

# Hold one exclusive lock across validation/measurement, so parallel runs
# cannot overlap or instantiate the same fixed workspace at once.
$lock = [IO.File]::Open((Join-Path $benchmark 'fixtures-v1.lock'), [IO.FileMode]::OpenOrCreate,
    [IO.FileAccess]::ReadWrite, [IO.FileShare]::None)
try {
    $suites = @(foreach ($plan in Get-FixturePlans) {
        $fixture = Join-Path $fixtureBase $plan.Name
        $layout = Initialize-Fixture $fixture $plan $clusterBytes
        $before = Get-FixtureDigest $fixture $layout
        $arguments = [string[]]($prefix + @('dev', 'scan', $fixture, '--json', '--depth', [string]$plan.Depth))
        $samples = @(try {
            for ($i = 0; $i -le $Runs; $i++) {
                $sample = [CleanDriveBenchmark.WindowsProcess]::Measure($executable, $arguments, $fixture, $temp)
                $stem = '{0}-{1:D2}' -f $plan.Name, $i
                $stdout = "$stem.stdout.json"
                $stderr = "$stem.stderr.txt"
                [IO.File]::WriteAllBytes((Join-Path $results $stdout), $sample.Stdout)
                [IO.File]::WriteAllBytes((Join-Path $results $stderr), $sample.Stderr)
                if ($sample.ExitCode -ne 0) { throw "Scanner exited $($sample.ExitCode): see $results\$stderr" }
                Assert-Targets $sample.Stdout $fixture $plan.Targets
                [pscustomobject]@{
                    Index = $i; WallMs = [Math]::Round($sample.WallMilliseconds, 3)
                    MainProcessPeakWorkingSetBytes = $sample.PeakWorkingSetBytes
                    StdoutBytes = $sample.Stdout.Length; StderrBytes = $sample.Stderr.Length
                    ExitCode = $sample.ExitCode; Stdout = $stdout; Stderr = $stderr
                }
            }
        } finally {
            $after = Get-FixtureDigest $fixture $layout
            if ($after -cne $before) { throw "Fixture metadata changed: $fixture" }
        })
        $repeat = @($samples | Select-Object -Skip 1)
        $medianWall = Get-Median $repeat.WallMs
        $medianPeak = Get-Median $repeat.MainProcessPeakWorkingSetBytes
        Write-Host ('{0}: {1:N3} ms median; {2:N2} MiB median main-process peak; {3} stdout bytes (first repeated sample)' -f
            $plan.Name, $medianWall, ($medianPeak / 1MB), $repeat[0].StdoutBytes)
        [pscustomobject]@{
            Name = $plan.Name; Root = $fixture; Arguments = $arguments
            Files = $layout.Hashes.Count; DirectoriesIncludingRoot = $layout.Dirs.Count + 1
            FixtureLogicalBytes = $layout.LogicalBytes; EstimatedFixtureAllocationBudgetBytes = $layout.EstimatedAllocationBudgetBytes
            ExpectedTargets = $plan.Targets; FixtureSha256Before = $before; FixtureSha256After = $after
            First = $samples[0]; Repeats = $repeat; MedianWallMs = $medianWall
            MedianMainProcessPeakWorkingSetBytes = $medianPeak; MedianStdoutBytes = (Get-Median $repeat.StdoutBytes)
        }
    })
} finally {
    $lock.Dispose()
    $afterPayload = @(Get-PayloadManifest)
    if ((ConvertTo-Json -InputObject $beforePayload -Compress) -cne (ConvertTo-Json -InputObject $afterPayload -Compress)) {
        throw 'Payload inventory or SHA-256 changed during measurement.'
    }
}

$report = [pscustomobject]@{
    Schema = 1; Run = $runStamp; Implementation = $implementation; SourceRoot = $sourceRoot
    Executable = $executable; RuntimeFileProductVersion = $runtime
    Windows = [Environment]::OSVersion.VersionString; LogicalProcessors = [Environment]::ProcessorCount
    PowerShell = $PSVersionTable.PSVersion.ToString(); FileSystem = $volume.DriveFormat; ClusterBytes = $clusterBytes
    CachePolicy = 'First run recorded separately after fixture validation; no forced cold caches'
    WorkingSetScope = 'GetProcessMemoryInfo PeakWorkingSetSize for main process only; no child processes'
    PayloadScope = $payloadScope; PayloadBytes = ($beforePayload | Measure-Object -Property Bytes -Sum).Sum
    PayloadFiles = $beforePayload; PayloadHashesUnchanged = $true; Suites = $suites
}
[IO.File]::WriteAllText((Join-Path $results 'report.json'), (ConvertTo-Json -InputObject $report -Depth 10) + "`n", [Text.UTF8Encoding]::new($false))
Write-Host ("Payload: {0} bytes ({1})." -f $report.PayloadBytes, $report.PayloadScope)
