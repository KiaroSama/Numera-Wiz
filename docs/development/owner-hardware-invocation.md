# Owner GPU preflight in PowerShell

Run this once on the Windows 11 Enterprise x64 PC with the RTX 4070 Ti.
Use an authenticated GitHub CLI and the two successful GitHub Actions run
IDs, their exact source commit, and the owner bundle manifest SHA-256 from
the **Numera Wiz owner qualification candidate** run summary. These values
identify one candidate and must be supplied together. The command writes
the report and its receipt under a new directory in your Documents folder.

```powershell
& {
    param(
        [string] $SourceCommit,
        [string] $CandidateRunId,
        [string] $BundleRunId,
        [string] $BundleManifestSha256
    )

    $ErrorActionPreference = 'Stop'
    $PSNativeCommandUseErrorActionPreference = $false
    $repo = 'KiaroSama/Numera-Wiz'
    if ($SourceCommit -cnotmatch '^[0-9a-f]{40}$' -or
        $BundleManifestSha256 -cnotmatch '^[0-9a-f]{64}$' -or
        $CandidateRunId -cnotmatch '^[1-9][0-9]{0,19}$' -or
        $BundleRunId -cnotmatch '^[1-9][0-9]{0,19}$') {
        throw 'Enter the exact candidate commit, run IDs and protected bundle SHA-256.'
    }
    if (!$IsWindows -or ![Environment]::Is64BitProcess) {
        throw 'Run the command in native 64-bit PowerShell 7 on Windows.'
    }
    $gh = (Get-Command gh -CommandType Application).Source
    $parent = [Environment]::GetFolderPath('MyDocuments')
    $root = Join-Path $parent ('Numera-Wiz-qualification-' + [Guid]::NewGuid().ToString('n'))
    [IO.Directory]::CreateDirectory($root) | Out-Null

    function Get-Json([string] $Endpoint, [string[]] $Options = @()) {
        $json = & $gh api --hostname github.com $Endpoint @Options
        if ($LASTEXITCODE -ne 0) { throw 'Could not read GitHub Actions metadata.' }
        $json -join "`n" | ConvertFrom-Json
    }

    function Assert-Digest([string] $File, [string] $Digest) {
        if ($Digest -cnotmatch '^[0-9a-f]{64}$' -or
            (Get-FileHash -LiteralPath $File -Algorithm SHA256).Hash.ToLowerInvariant() -cne $Digest) {
            throw 'A downloaded file failed SHA-256 verification.'
        }
    }

    function Get-Archive([string] $RunId, [string] $Workflow, [string] $Name, [long] $Limit) {
        $run = Get-Json "repos/$repo/actions/runs/$RunId"
        if ($run.head_sha -cne $SourceCommit -or $run.head_branch -cne 'main' -or
            $run.event -cne 'workflow_dispatch' -or $run.path -cne ".github/workflows/$Workflow" -or
            $run.repository.full_name -cne $repo -or $run.head_repository.full_name -cne $repo -or
            $run.status -cne 'completed' -or $run.conclusion -cne 'success') {
            throw 'The selected run is not the successful workflow for this exact source.'
        }
        $attempt = Get-Json "repos/$repo/actions/runs/$RunId/attempts/$($run.run_attempt)"
        $list = Get-Json "repos/$repo/actions/runs/$RunId/artifacts" @('-X', 'GET', '-f', "name=$Name", '-f', 'per_page=100')
        $artifacts = @($list.artifacts | Where-Object {
            $_.name -ceq $Name -and $_.expired -eq $false -and
            $_.workflow_run.head_sha -ceq $SourceCommit -and $_.workflow_run.head_branch -ceq 'main' -and
            [string]$_.workflow_run.id -ceq $RunId -and
            [DateTimeOffset]$_.created_at -ge [DateTimeOffset]$attempt.run_started_at -and
            $_.size_in_bytes -gt 0 -and $_.size_in_bytes -le $Limit -and
            $_.digest -cmatch '^sha256:[0-9a-f]{64}$'
        })
        if ($artifacts.Count -ne 1) { throw 'The verified run does not have one matching artifact.' }
        $artifact = $artifacts[0]
        $destination = Join-Path $root "$Name.zip"
        $token = & $gh auth token --hostname github.com
        if ($LASTEXITCODE -ne 0 -or !$token) { throw 'Sign in to GitHub CLI on this PC first.' }
        try {
            Invoke-WebRequest -Uri "https://api.github.com/repos/$repo/actions/artifacts/$($artifact.id)/zip" `
                -Headers @{ Accept = 'application/vnd.github+json'; Authorization = "Bearer $token" } `
                -MaximumRedirection 4 -TimeoutSec 600 -OutFile $destination
        } finally {
            Remove-Variable token
        }
        if ((Get-Item -LiteralPath $destination).Length -ne $artifact.size_in_bytes) {
            throw 'A downloaded artifact has the wrong byte count.'
        }
        Assert-Digest $destination $artifact.digest.Substring(7)
        $destination
    }

    function Expand-PinnedArchive([string] $Archive, [string] $Destination, [long] $Limit) {
        if (Test-Path -LiteralPath $Destination) { throw 'The extraction directory already exists.' }
        [IO.Directory]::CreateDirectory($Destination) | Out-Null
        $prefix = [IO.Path]::GetFullPath($Destination) + [IO.Path]::DirectorySeparatorChar
        $names = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
        $zip = [IO.Compression.ZipFile]::OpenRead($Archive)
        try {
            if ($zip.Entries.Count -lt 1 -or $zip.Entries.Count -gt 4096) {
                throw 'Archive entry count exceeds the extraction limit.'
            }
            $remaining = $Limit
            $buffer = [byte[]]::new(65536)
            foreach ($entry in $zip.Entries) {
                $directory = $entry.FullName.EndsWith('/')
                $name = $entry.FullName.TrimEnd('/')
                $mode = ($entry.ExternalAttributes -shr 16) -band 0xf000
                if ($entry.FullName.StartsWith('/') -or $entry.FullName.Contains('\') -or
                    ($entry.ExternalAttributes -band 0x400) -ne 0 -or
                    ($mode -ne 0 -and $mode -ne $(if ($directory) { 0x4000 } else { 0x8000 }))) {
                    throw 'Archive contains a redirected path or unexpected entry type.'
                }
                foreach ($part in $name.Split('/')) {
                    if (!$part -or $part -match '[\x00-\x1f\x7f<>:"|?*]' -or $part.EndsWith('.') -or
                        $part.EndsWith(' ') -or
                        $part -match '^(CON|PRN|AUX|NUL|COM[1-9¹²³]|LPT[1-9¹²³])(?:\.|$)') {
                        throw 'Archive contains an unsafe Windows filename.'
                    }
                }
                $path = [IO.Path]::GetFullPath([IO.Path]::Combine($Destination, $name))
                if (!$path.StartsWith($prefix, [StringComparison]::OrdinalIgnoreCase) -or !$names.Add($path)) {
                    throw 'Archive path escapes the destination or aliases another path.'
                }
                if ($directory) {
                    if ($entry.Length -ne 0) { throw 'Archive directory unexpectedly contains bytes.' }
                    [IO.Directory]::CreateDirectory($path) | Out-Null
                    continue
                }
                if ($entry.Length -lt 0 -or $entry.Length -gt $remaining) {
                    throw 'Archive content exceeds the extraction limit.'
                }
                [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($path)) | Out-Null
                $source = $entry.Open()
                try {
                    $target = [IO.File]::Open($path, [IO.FileMode]::CreateNew, [IO.FileAccess]::Write)
                    try {
                        $written = [long]0
                        while (($count = $source.Read($buffer, 0, $buffer.Length)) -ne 0) {
                            $written += $count
                            if ($written -gt $entry.Length) { throw 'Archive member exceeds its declared size.' }
                            $target.Write($buffer, 0, $count)
                        }
                        if ($written -ne $entry.Length) { throw 'Archive member byte count does not match.' }
                    } finally { $target.Dispose() }
                } finally { $source.Dispose() }
                $remaining -= $written
            }
        } finally { $zip.Dispose() }
    }

    $bundleArchive = Get-Archive $BundleRunId 'candidate.yml' 'numera-owner-hardware-preflight' 32MB
    $bundle = Join-Path $root 'bundle'
    Expand-PinnedArchive $bundleArchive $bundle 64MB
    $bundlePath = Join-Path $bundle 'owner-preflight-manifest.json'
    Assert-Digest $bundlePath $BundleManifestSha256
    $bundleManifest = Get-Content -LiteralPath $bundlePath -Raw -Encoding utf8 | ConvertFrom-Json
    if ($bundleManifest.schema_version -ne 1 -or $bundleManifest.source_sha -cne $SourceCommit -or
        $bundleManifest.scope -cne 'owner_nvenc_nvdec_preflight') {
        throw 'The preflight bundle does not belong to the selected source.'
    }
    $candidatePath = Join-Path $bundle 'candidate-manifest.json'
    Assert-Digest $candidatePath $bundleManifest.candidate_sha256
    $candidate = Get-Content -LiteralPath $candidatePath -Raw -Encoding utf8 | ConvertFrom-Json
    if ($candidate.schema_version -ne 1 -or $candidate.source_sha -cne $SourceCommit) {
        throw 'The candidate manifest does not match the selected source.'
    }
    $harness = Join-Path $bundle 'numera-qualify.exe'
    Assert-Digest $harness $bundleManifest.harness_sha256

    $windows = @($candidate.assets | Where-Object { $_.name -cmatch '^numera-wiz-[0-9]+\.[0-9]+\.[0-9]+-windows-x64\.zip$' })
    if ($windows.Count -ne 1) { throw 'The candidate has no unique Windows x64 ZIP.' }
    $osArchive = Get-Archive $CandidateRunId 'initial-release.yml' 'numera-release-owner-payload' 2GB
    $payload = Join-Path $root 'payload'
    Expand-PinnedArchive $osArchive $payload 2GB
    $zipPath = Join-Path $payload $windows[0].name
    Assert-Digest $zipPath $windows[0].sha256
    if ((Get-Item -LiteralPath $zipPath).Length -ne $windows[0].bytes) {
        throw 'The Windows package differs from the candidate manifest.'
    }
    $application = Join-Path $root 'application'
    Expand-PinnedArchive $zipPath $application 4GB
    $receiptRoot = Join-Path $root 'receipt'
    & $harness $bundlePath $BundleManifestSha256 $application $receiptRoot
    $exitCode = $LASTEXITCODE
    $receiptPath = Join-Path $receiptRoot 'owner-preflight-receipt.json'
    if (!(Test-Path -LiteralPath $receiptPath -PathType Leaf)) {
        throw "Qualification ended before generating a receipt. Files are in $root"
    }
    $receipt = Get-Content -LiteralPath $receiptPath -Raw -Encoding utf8 | ConvertFrom-Json
    if ($receipt.schema_version -ne 1 -or $receipt.scope -cne 'owner_nvenc_nvdec_preflight' -or
        $receipt.bundle_manifest_sha256 -cne $BundleManifestSha256 -or
        $receipt.candidate_sha256 -cne $bundleManifest.candidate_sha256 -or
        $receipt.report.name -cne 'owner-preflight.json') {
        throw 'The generated receipt does not match the verified candidate.'
    }
    $report = Join-Path $receiptRoot 'owner-preflight.json'
    Assert-Digest $report $receipt.report.sha256
    if ((Get-Item -LiteralPath $report).Length -ne $receipt.report.bytes) {
        throw 'The report byte count differs from the receipt.'
    }
    [pscustomobject]@{
        Candidate = $receipt.candidate_sha256
        LocalReport = $report
        ReportSha256 = $receipt.report.sha256
        LocalReceipt = $receiptPath
        ReceiptSha256 = (Get-FileHash -LiteralPath $receiptPath -Algorithm SHA256).Hash.ToLowerInvariant()
        PreflightPassed = ($exitCode -eq 0 -and $receipt.all_observed_cases_passed -eq $true)
    }
} -SourceCommit '<exact commit>' -CandidateRunId '<initial release run ID>' -BundleRunId '<owner candidate run ID>' -BundleManifestSha256 '<owner bundle manifest hash>'
```

A receipt proves which bytes the harness recorded. The associated report
contains the device and driver observations, passed and failed cases, and
fixture identities. You can review it before sharing the report, its receipt,
and the printed receipt SHA-256. The command performs downloads only. Submit the reviewed files through the
protected owner import using their exact bytes.
[Import a completed hardware preflight](release-evidence.md#import-a-completed-hardware-preflight)
