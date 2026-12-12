# Dot-sourced by run.ps1. The plan is the oracle; it never consults scanner output.
function Get-FixturePlans {
    $small = [ordered]@{
        'project one/node_modules/pkg/index.js' = 1024
        'project one/node_modules/pkg/dist/bundle.js' = 3072
        'project one/dist/main.js' = 1125
        'project one/dist/main.css' = 503
        'project one/src/index.ts' = 412
        'project two/.next-local/cache.dat' = 3073
        'project two/.vercel/project.json' = 217
        'project two/src/node_modules' = 89
        'project two/.git/dist/protected.dat' = 655
        'one/two/three/four/build/boundary.dat' = 731
        'one/two/three/four/five/target/too-deep.dat' = 849
    }
    [pscustomobject]@{
        Name = 'small'; Depth = 4; Files = $small; Empty = @('project one/coverage')
        Targets = [ordered]@{
            'project one/node_modules' = 4096
            'project one/dist' = 1628
            'project one/coverage' = 0
            'project two/.next-local' = 3073
            'project two/.vercel' = 217
            'one/two/three/four/build' = 731
        }
    }
    $many = [ordered]@{}
    $targets = [ordered]@{}
    for ($p = 0; $p -lt 12; $p++) {
        $project = 'workspace-{0:D2}/app' -f $p
        $many["$project/src/main.ts"] = 612
        $many["$project/.git/dist/protected.dat"] = 113
        $k = 0
        foreach ($name in 'node_modules', 'dist', '.turbo', 'artifacts') {
            $target = "$project/$name"
            $size = 0
            for ($d = 0; $d -lt 8; $d++) {
                for ($f = 0; $f -lt 14; $f++) {
                    $length = 768 + (($p * 71 + $k * 33 + $d * 19 + $f * 13) % 769)
                    $many[('{0}/part-{1:D2}/file-{2:D2}.dat' -f $target, $d, $f)] = $length
                    $size += $length
                }
            }
            $targets[$target] = $size
            $k++
        }
    }
    [pscustomobject]@{ Name = 'many'; Depth = 4; Files = $many; Empty = @(); Targets = $targets }
}

function Initialize-Fixture($root, $plan, [long]$clusterBytes) {
    $dirs = [Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
    foreach ($entry in @($plan.Files.Keys | ForEach-Object { $_ }) + $plan.Empty) {
        $dir = if ($plan.Files.Contains($entry)) { [IO.Path]::GetDirectoryName($entry).Replace('\', '/') } else { $entry }
        while ($dir -and $dirs.Add($dir)) { $dir = [IO.Path]::GetDirectoryName($dir).Replace('\', '/') }
    }
    # Allow a cluster per directory plus 2 KiB per entry for NTFS metadata; also
    # round every file up to whole clusters even if NTFS can store it resident.
    $entries = $plan.Files.Count + $dirs.Count + 1
    $budget = $entries * 2KB + ($dirs.Count + 1) * $clusterBytes
    $logical = 0L
    foreach ($size in $plan.Files.Values) {
        $logical += $size
        $budget += [long][Math]::Ceiling($size / $clusterBytes) * $clusterBytes
    }
    if ($budget -gt 62MB) { throw "Fixture $($plan.Name) would exceed the allocation budget on this volume." }

    Assert-PlainDirectory $root
    $create = -not [IO.Directory]::Exists($root)
    if ($create) { [void][IO.Directory]::CreateDirectory($root) }
    $hashes = [Collections.Generic.Dictionary[string,string]]::new([StringComparer]::Ordinal)
    $sha = [Security.Cryptography.SHA256]::Create()
    try {
        foreach ($dir in $dirs) {
            if ($create) { [void][IO.Directory]::CreateDirectory((Join-Path $root $dir)) }
        }
        foreach ($entry in $plan.Files.GetEnumerator()) {
            # Expand SHA-256(path) repeatedly so contents are deterministic and
            # path-specific, not zero-filled sparse stand-ins.
            $seed = $sha.ComputeHash([Text.Encoding]::UTF8.GetBytes($entry.Key))
            $bytes = [byte[]]::new($entry.Value)
            for ($offset = 0; $offset -lt $bytes.Length; $offset += $seed.Length) {
                [Array]::Copy($seed, 0, $bytes, $offset, [Math]::Min($seed.Length, $bytes.Length - $offset))
            }
            if ($create) {
                $file = [IO.File]::Open((Join-Path $root $entry.Key), [IO.FileMode]::CreateNew)
                try { $file.Write($bytes, 0, $bytes.Length) } finally { $file.Dispose() }
            }
            $hashes.Add($entry.Key, [BitConverter]::ToString($sha.ComputeHash($bytes)))
        }
    } finally { $sha.Dispose() }
    [pscustomobject]@{ Dirs = $dirs; Hashes = $hashes; LogicalBytes = $logical; EstimatedAllocationBudgetBytes = $budget }
}

# Verifies exact names, kinds, contents and (via snapshot digest) creation/write
# times and attributes. Access time is deliberately ignored. Never follows links.
function Get-FixtureDigest($root, $expected) {
    $pending = [Collections.Generic.Stack[string]]::new()
    $pending.Push($root)
    $rows = [Collections.Generic.List[string]]::new()
    $fileCount = 0
    $dirCount = 0
    $sha = [Security.Cryptography.SHA256]::Create()
    try {
        while ($pending.Count) {
            $full = $pending.Pop()
            $rel = if ($full -eq $root) { '.' } else { $full.Substring($root.Length + 1).Replace('\', '/') }
            $attributes = [IO.File]::GetAttributes($full)
            if ($attributes -band [IO.FileAttributes]::ReparsePoint) { throw "Unexpected reparse point: $full" }
            if ($attributes -band [IO.FileAttributes]::Directory) {
                if ($rel -ne '.' -and -not $expected.Dirs.Contains($rel)) { throw "Unexpected fixture directory: $full" }
                $dirCount++
                $item = [IO.DirectoryInfo]::new($full)
                $hash = 'dir'
                foreach ($child in [IO.Directory]::EnumerateFileSystemEntries($full)) { $pending.Push($child) }
            } else {
                if (-not $expected.Hashes.ContainsKey($rel)) { throw "Unexpected fixture file: $full" }
                $item = [IO.FileInfo]::new($full)
                $file = $item.OpenRead()
                try { $hash = [BitConverter]::ToString($sha.ComputeHash($file)) } finally { $file.Dispose() }
                if ($hash -cne $expected.Hashes[$rel]) { throw "Fixture file contents changed: $full" }
                $fileCount++
                $hash = "$($item.Length):$hash"
            }
            $rows.Add("$rel|$hash|$attributes|$($item.CreationTimeUtc.Ticks)|$($item.LastWriteTimeUtc.Ticks)")
        }
        if ($fileCount -ne $expected.Hashes.Count -or $dirCount -ne ($expected.Dirs.Count + 1)) {
            throw "Missing files or directories in fixture: $root"
        }
        $rows.Sort([StringComparer]::Ordinal)
        [BitConverter]::ToString($sha.ComputeHash([Text.Encoding]::UTF8.GetBytes(($rows -join "`n")))).Replace('-', '').ToLowerInvariant()
    } finally { $sha.Dispose() }
}
