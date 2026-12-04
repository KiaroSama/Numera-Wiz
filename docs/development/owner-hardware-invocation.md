# Owner GPU preflight in PowerShell

After a failed candidate run, start a new `candidate.yml` dispatch on the same
main commit with the same `candidate_run_id`. Use the command from the new
successful run. A rerun of failed jobs can leave the bundle in the prior
attempt.

After the **Numera Wiz owner qualification candidate** run succeeds, copy the
full block under **Owner GPU preflight command** from its summary. Run it once
in PowerShell 7 from a signed-in, unlocked Windows 11 Enterprise x64 desktop
with the RTX 4070 Ti and an authenticated GitHub CLI. The generated block
contains the exact commit, two run IDs and owner bundle SHA-256.
It writes the report and receipt
under a new directory in your Documents folder. The template below is the
source used to generate that block.

For each H.264, HEVC Main 8-bit, HEVC Main 10 or AV1 Main 8-bit fixture that passes the
independent NVDEC comparison, the harness requests its first frame through
the ordinary CLI with the selected GPU UUID. The local Windows x64 owner must admit the original source,
installed device and pinned components. The decoded frame needs a matching
native process closure receipt. If the component comparison fails, the
packaged decode is recorded as `not_run`. A refusal from the packaged owner
after a component pass is recorded as `supported_but_failed`.

The local Windows x64 owner's CLI selects the HEVC Main 10 profile with
`media preview-frame --asset ID --stream 0 --frame 0 --gpu-device GPU-UUID --gpu-profile hevc-main10`.
In the native Source preview, **NVIDIA decode** selects it from the registered
stream. This profile needs progressive, limited-range BT.709 Main 10 Matroska
and a CUDA P010LE surface.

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
    $architecture = [Runtime.InteropServices.Architecture]::X64
    if (!$IsWindows -or $PSVersionTable.PSVersion.Major -lt 7 -or
        [Runtime.InteropServices.RuntimeInformation]::OSArchitecture -ne $architecture -or
        [Runtime.InteropServices.RuntimeInformation]::ProcessArchitecture -ne $architecture) {
        throw 'Run the command in PowerShell 7 on native x64 Windows.'
    }
    $gh = (Get-Command gh.exe -CommandType Application | Select-Object -First 1).Source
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

    function Read-BoundedJson([string] $File, [long] $Limit) {
        $item = Get-Item -LiteralPath $File
        if ($item -isnot [IO.FileInfo] -or $item.Length -le 0 -or $item.Length -gt $Limit -or
            ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0) {
            throw 'A JSON evidence file is redirected or outside its byte limit.'
        }
        Get-Content -LiteralPath $File -Raw -Encoding utf8 | ConvertFrom-Json
    }

    function Get-Archive([string] $RunId, [string] $Workflow, [string] $Name, [long] $Limit) {
        $run = Get-Json "repos/$repo/actions/runs/$RunId"
        if ([string]$run.id -cne $RunId -or [string]$run.run_attempt -cnotmatch '^[1-9][0-9]{0,9}$' -or
            $run.head_sha -cne $SourceCommit -or $run.head_branch -cne 'main' -or
            $run.event -cne 'workflow_dispatch' -or $run.path -cne ".github/workflows/$Workflow" -or
            $run.repository.full_name -cne $repo -or $run.head_repository.full_name -cne $repo -or
            $run.status -cne 'completed' -or $run.conclusion -cne 'success') {
            throw 'The selected run is not the successful workflow for this exact source.'
        }
        $attempt = Get-Json "repos/$repo/actions/runs/$RunId/attempts/$($run.run_attempt)"
        if ([string]$attempt.id -cne $RunId -or $attempt.run_attempt -ne $run.run_attempt -or
            $attempt.head_sha -cne $SourceCommit -or $attempt.status -cne 'completed' -or
            $attempt.conclusion -cne 'success' -or !$attempt.run_started_at) {
            throw 'The selected workflow attempt is not a verified successful run.'
        }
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
        if ([string]$artifact.id -cnotmatch '^[1-9][0-9]{0,19}$') { throw 'Invalid archive artifact ID.' }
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
        $archiveDigest = $artifact.digest.Substring(7)
        Assert-Digest $destination $archiveDigest
        [pscustomobject]@{
            Path = $destination
            ArtifactId = [string]$artifact.id
            RunAttempt = [long]$run.run_attempt
            Sha256 = $archiveDigest
        }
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
    Expand-PinnedArchive $bundleArchive.Path $bundle 64MB
    $bundlePath = Join-Path $bundle 'owner-preflight-manifest.json'
    $bundleManifest = Read-BoundedJson $bundlePath 16KB
    Assert-Digest $bundlePath $BundleManifestSha256
    if ($bundleManifest.schema_version -ne 1 -or $bundleManifest.source_sha -cne $SourceCommit -or
        $bundleManifest.candidate_run_id -cne $CandidateRunId -or $bundleManifest.bundle_run_id -cne $BundleRunId -or
        $bundleManifest.bundle_run_attempt -ne $bundleArchive.RunAttempt -or
        $bundleManifest.scope -cne 'owner_nvenc_nvdec_preflight') {
        throw 'The preflight bundle does not belong to the selected source and attempt.'
    }
    $manifestArchive = Get-Archive $CandidateRunId 'initial-release.yml' 'numera-release-candidate-manifest' 1MB
    if ($manifestArchive.ArtifactId -cne $bundleManifest.candidate_manifest_artifact_id) {
        throw 'The preflight bundle refers to a different candidate manifest artifact.'
    }
    $manifestFolder = Join-Path $root 'candidate'
    Expand-PinnedArchive $manifestArchive.Path $manifestFolder 1MB
    $candidatePath = Join-Path $manifestFolder 'candidate-manifest.json'
    $candidate = Read-BoundedJson $candidatePath 1MB
    Assert-Digest $candidatePath $bundleManifest.candidate_sha256
    Assert-Digest (Join-Path $bundle 'candidate-manifest.json') $bundleManifest.candidate_sha256
    if ($candidate.schema_version -ne 1 -or $candidate.source_sha -cne $SourceCommit -or
        $candidate.owner_target.platform -cne 'windows-x64') {
        throw 'The candidate manifest does not match the selected source and platform.'
    }
    $harness = Join-Path $bundle 'numera-qualify.exe'
    Assert-Digest $harness $bundleManifest.harness_sha256

    $contenderPath = $null
    $contenderRoot = $null
    $contenderManifest = $null
    if ($bundleManifest.PSObject.Properties['application_fixtures_sha256']) {
        $contenderArchive = Get-Archive $BundleRunId 'candidate.yml' 'numera-owner-application-fixtures' 64MB
        if ($contenderArchive.RunAttempt -ne $bundleArchive.RunAttempt -or
            $contenderArchive.ArtifactId -ceq $bundleArchive.ArtifactId) {
            throw 'The prepared contender fixture does not belong to this bundle attempt.'
        }
        $contenderRoot = Join-Path $root 'application-fixtures'
        Expand-PinnedArchive $contenderArchive.Path $contenderRoot 64MB
        $contenderManifestPath = Join-Path $contenderRoot 'owner-application-fixtures.json'
        $contenderManifest = Read-BoundedJson $contenderManifestPath 16KB
        Assert-Digest $contenderManifestPath $bundleManifest.application_fixtures_sha256
        $contender = $contenderManifest.fixture
        if ($contenderManifest.schema_version -ne 1 -or
            $contenderManifest.scope -cne 'hosted_cpu_prepared_packaged_nvenc_contender' -or
            $contenderManifest.source_sha -cne $SourceCommit -or
            $contenderManifest.candidate_sha256 -cne $bundleManifest.candidate_sha256 -or
            $contenderManifest.application_sha256 -cne $candidate.owner_target.application_sha256 -or
            $contenderManifest.profile_sha256 -cne $candidate.owner_target.profile_sha256 -or
            $contenderManifest.hardware_exercised -isnot [bool] -or $contenderManifest.hardware_exercised -or
            $contender.id -cne 'application_nvenc_contender_h264_720p' -or
            $contender.filename -cne 'application-contender-h264-720p.mkv' -or
            $contender.encoded.bytes -le 0 -or $contender.encoded.bytes -gt 62MB -or
            $contender.clock.packet_count -ne 4800 -or $contender.clock.first_pts -ne 0 -or
            $contender.clock.last_pts -ne 199958 -or $contender.clock.time_base -cne '1/1000' -or
            @(Get-ChildItem -LiteralPath $contenderRoot -Force).Count -ne 2) {
            throw 'The prepared contender fixture differs from this candidate or its fixed input scope.'
        }
        $contenderPath = Join-Path $contenderRoot 'application-contender-h264-720p.mkv'
        if ((Get-Item -LiteralPath $contenderPath).Length -ne $contender.encoded.bytes) {
            throw 'The prepared contender fixture has the wrong byte count.'
        }
        Assert-Digest $contenderPath $contender.encoded.sha256
    }

    $windows = @($candidate.assets | Where-Object { $_.name -cmatch '^numera-wiz-[0-9]+\.[0-9]+\.[0-9]+-windows-x64\.zip$' })
    if ($windows.Count -ne 1) { throw 'The candidate has no unique Windows x64 ZIP.' }
    $osArchive = Get-Archive $CandidateRunId 'initial-release.yml' 'numera-release-owner-payload' 2GB
    if ($osArchive.RunAttempt -ne $manifestArchive.RunAttempt) {
        throw 'The candidate manifest and Windows package came from different workflow attempts.'
    }
    $payload = Join-Path $root 'payload'
    Expand-PinnedArchive $osArchive.Path $payload 2GB
    $zipPath = Join-Path $payload $windows[0].name
    Assert-Digest $zipPath $windows[0].sha256
    if ((Get-Item -LiteralPath $zipPath).Length -ne $windows[0].bytes) {
        throw 'The Windows package differs from the candidate manifest.'
    }
    $application = Join-Path $root 'application'
    Expand-PinnedArchive $zipPath $application 4GB
    $receiptRoot = Join-Path $root 'receipt'
    $harnessArgs = @($bundlePath, $BundleManifestSha256, $application, $receiptRoot)
    if ($contenderRoot) { $harnessArgs += $contenderRoot }
    & $harness @harnessArgs
    $exitCode = $LASTEXITCODE
    $receiptPath = Join-Path $receiptRoot 'owner-preflight-receipt.json'
    if (!(Test-Path -LiteralPath $receiptPath -PathType Leaf)) {
        throw "Qualification ended before generating a receipt. Files are in $root"
    }
    $receipt = Read-BoundedJson $receiptPath 16KB
    if ($receipt.schema_version -ne 1 -or $receipt.scope -cne 'owner_nvenc_nvdec_preflight' -or
        $receipt.bundle_manifest_sha256 -cne $BundleManifestSha256 -or
        $receipt.candidate_sha256 -cne $bundleManifest.candidate_sha256 -or
        $receipt.report.name -cne 'owner-preflight.json' -or $receipt.all_observed_cases_passed -isnot [bool]) {
        throw 'The generated receipt does not match the verified candidate.'
    }
    $report = Join-Path $receiptRoot 'owner-preflight.json'
    $ownerReport = Read-BoundedJson $report 256KB
    Assert-Digest $report $receipt.report.sha256
    if ((Get-Item -LiteralPath $report).Length -ne $receipt.report.bytes -or
        $ownerReport.schema_version -ne 1 -or $ownerReport.scope -cne 'owner_nvenc_nvdec_preflight' -or
        $ownerReport.candidate_sha256 -cne $receipt.candidate_sha256 -or
        $ownerReport.bundle_manifest_sha256 -cne $BundleManifestSha256 -or
        $ownerReport.application_sha256 -cne $candidate.owner_target.application_sha256 -or
        $ownerReport.profile_sha256 -cne $candidate.owner_target.profile_sha256 -or
        $ownerReport.harness_sha256 -cne $bundleManifest.harness_sha256 -or
        $ownerReport.decode_fixtures_sha256 -cne $bundleManifest.decode_fixtures_sha256 -or
        $ownerReport.device_policy_sha256 -cne $bundleManifest.device_policy_sha256 -or
        $ownerReport.device_sha256 -cnotmatch '^[0-9a-f]{64}$' -or
        $ownerReport.device.driver -cnotmatch '^[0-9.]{1,32}$' -or
        $ownerReport.ffmpeg.sha256 -cnotmatch '^[0-9a-f]{64}$' -or
        $ownerReport.ffprobe.sha256 -cnotmatch '^[0-9a-f]{64}$') {
        throw 'The owner report differs from the verified candidate or its receipt.'
    }
    if ($null -ne $contenderManifest -and
        ($contenderManifest.fixture.ffmpeg_sha256 -cne $ownerReport.ffmpeg.sha256 -or
         $contenderManifest.fixture.ffprobe_sha256 -cne $ownerReport.ffprobe.sha256)) {
        throw 'The prepared contender fixture uses different packaged media components.'
    }
    $applicationObservation = Join-Path $receiptRoot 'owner-application-nvenc-observation.json'
    $applicationReport = Read-BoundedJson $applicationObservation 32KB
    if ($applicationReport.schema_version -ne 1 -or
        $applicationReport.scope -cne 'packaged_application_nvenc_observation' -or
        $applicationReport.case_id -cne 'application_nvenc_h264_8bit' -or
        $applicationReport.candidate_sha256 -cne $receipt.candidate_sha256 -or
        $applicationReport.bundle_manifest_sha256 -cne $BundleManifestSha256 -or
        $applicationReport.application_sha256 -cne $ownerReport.application_sha256 -or
        $applicationReport.profile_sha256 -cne $ownerReport.profile_sha256 -or
        $applicationReport.harness_sha256 -cne $ownerReport.harness_sha256 -or
        $applicationReport.fixtures_sha256 -cne $ownerReport.decode_fixtures_sha256 -or
        $applicationReport.device_policy_sha256 -cne $ownerReport.device_policy_sha256 -or
        $applicationReport.device_sha256 -cne $ownerReport.device_sha256 -or
        $applicationReport.ffmpeg_sha256 -cne $ownerReport.ffmpeg.sha256 -or
        $applicationReport.ffprobe_sha256 -cne $ownerReport.ffprobe.sha256 -or
        $applicationReport.qualifies_release -isnot [bool] -or $applicationReport.qualifies_release -or
        $applicationReport.observation.status -cnotin @('supported_and_passed', 'supported_but_failed', 'not_run', 'unavailable_on_this_device')) {
        throw 'The application observation does not match the verified candidate.'
    }
    $receiptDigest = (Get-FileHash -LiteralPath $receiptPath -Algorithm SHA256).Hash.ToLowerInvariant()
    function Test-ObservationIdentity($Document, $Identity, [string] $Scope, [string] $Case) {
        !($Document.schema_version -ne 1 -or $Document.scope -cne $Scope -or $Document.case_id -cne $Case -or
          $Identity.source_sha -cne $SourceCommit -or $Identity.candidate_sha256 -cne $receipt.candidate_sha256 -or
          $Identity.bundle_manifest_sha256 -cne $BundleManifestSha256 -or
          $Identity.owner_preflight_receipt_sha256 -cne $receiptDigest -or
          $Identity.owner_preflight_report_sha256 -cne $receipt.report.sha256 -or
          $Identity.application_sha256 -cne $ownerReport.application_sha256 -or
          $Identity.profile_sha256 -cne $ownerReport.profile_sha256 -or
          $Identity.harness_sha256 -cne $ownerReport.harness_sha256 -or
          $Document.qualifies_release -isnot [bool] -or $Document.qualifies_release)
    }
    $lifecyclePath = Join-Path $receiptRoot 'owner-application-nvenc-lifecycle-observation.json'
    $lifecycleReport = Read-BoundedJson $lifecyclePath 32KB
    if (!(Test-ObservationIdentity $lifecycleReport $lifecycleReport 'packaged_application_nvenc_lifecycle_observation' 'application_gpu_concurrency_and_cancel') -or
        $lifecycleReport.fixtures_sha256 -cne $ownerReport.decode_fixtures_sha256 -or
        $lifecycleReport.device_policy_sha256 -cne $ownerReport.device_policy_sha256 -or
        $lifecycleReport.device_sha256 -cne $ownerReport.device_sha256 -or
        $lifecycleReport.ffmpeg_sha256 -cne $ownerReport.ffmpeg.sha256 -or
        $lifecycleReport.ffprobe_sha256 -cne $ownerReport.ffprobe.sha256 -or
        $lifecycleReport.observation.status -cnotin @('supported_and_passed', 'supported_but_failed', 'not_run')) {
        throw 'The packaged lifecycle observation does not match the verified candidate.'
    }
    if ($lifecycleReport.observation.status -eq 'supported_and_passed' -or $lifecycleReport.contender_sha256) {
        if (!$contenderManifest -or
            $lifecycleReport.contender_manifest_sha256 -cne $bundleManifest.application_fixtures_sha256 -or
            $lifecycleReport.contender_sha256 -cne $contenderManifest.fixture.encoded.sha256) {
            throw 'The lifecycle observation does not match the prepared contender fixture.'
        }
    }
    $cpuPath = Join-Path $receiptRoot 'owner-application-cpu-reference-observation.json'
    $cpuReport = Read-BoundedJson $cpuPath 16KB
    if (!(Test-ObservationIdentity $cpuReport $cpuReport 'packaged_windows_x64_cpu_reference_observation' 'application_cpu_only_reference')) {
        throw 'The CPU-only reference does not match the verified candidate.'
    }
    $cpu = $cpuReport.observation
    if ($cpu.status -ceq 'supported_and_passed') {
        if ($cpu.settings.compute.mode -cne 'cpu_only' -or $cpu.reviewed_encoder -cne 'libx264' -or
            $cpu.ffmpeg_sha256 -cne $ownerReport.ffmpeg.sha256 -or $cpu.ffprobe_sha256 -cne $ownerReport.ffprobe.sha256 -or
            $cpu.observed_hardware_media_arguments -isnot [bool] -or $cpu.observed_hardware_media_arguments -or
            $cpu.owner_job_closure.coordinator_joined -isnot [bool] -or !$cpu.owner_job_closure.coordinator_joined) {
            throw 'The CPU-only reference lacks the verified software route or owned closure.'
        }
    } elseif ($cpu.status -cne 'supported_but_failed' -or $cpu.reason -cne 'CPU-only reference or native owner closure failed') {
        throw 'The CPU-only reference outcome is unknown.'
    }
    $windowPath = Join-Path $receiptRoot 'owner-application-native-window-observation.json'
    $windowReport = Read-BoundedJson $windowPath 16KB
    if (!(Test-ObservationIdentity $windowReport $windowReport 'packaged_windows_x64_native_window_observation' 'application_windows_x64_native_window_startup_owned_closure')) {
        throw 'The native window observation does not match the verified candidate.'
    }
    $window = $windowReport.observation
    if ($window.status -ceq 'supported_and_passed') {
        if ($window.same_owned_visible_top_level_window_twice -isnot [bool] -or
            !$window.same_owned_visible_top_level_window_twice -or
            $window.initial_owner_command -cne 'assets.list' -or
            $window.initial_owner_command_code -cne 'OK' -or
            $window.primary_signaled -isnot [bool] -or !$window.primary_signaled -or
            $window.owned_visible_window_absent_after_closure -isnot [bool] -or !$window.owned_visible_window_absent_after_closure -or
            $window.graceful_shutdown_exercised -isnot [bool] -or $window.graceful_shutdown_exercised -or
            $window.active_processes -isnot [long] -or $window.active_processes -ne 0 -or
            $window.startup_ms -isnot [long] -or $window.startup_ms -lt 100 -or $window.startup_ms -gt 30000 -or
            $window.closure_ms -isnot [long] -or $window.closure_ms -lt 0 -or $window.closure_ms -gt 5000 -or
            $window.closure_method -cne 'private_windows_job') {
            throw 'The native window observation lacks startup readiness or bounded owned closure evidence.'
        }
    } elseif ($window.status -ceq 'not_run') {
        if ($window.reason -cnotin @('no_active_interactive_desktop', 'interactive_desktop_became_unavailable',
            'no_owned_window_within_startup_budget', 'application_exited_before_window')) {
            throw 'The native window absence reason is unknown.'
        }
    } elseif ($window.status -cne 'supported_but_failed' -or
        $window.reason -cnotin @('qualification_or_owned_closure_failed', 'owned_editor_window_without_initial_owner_command')) {
        throw 'The native window outcome is unknown.'
    }
    $windowDigest = (Get-FileHash -LiteralPath $windowPath -Algorithm SHA256).Hash.ToLowerInvariant()
    $frameStatus = 'not_prepared'
    $framePath = $null
    $frameDigest = $null
    if ($bundleManifest.PSObject.Properties['owner_case_inputs_sha256']) {
        $caseInputPath = Join-Path $bundle 'owner-qualification-inputs.json'
        Assert-Digest $caseInputPath $bundleManifest.owner_case_inputs_sha256
        $caseInputs = Read-BoundedJson $caseInputPath 16KB
        $frameInput = $caseInputs.supplemental_native_renderer_readback
        if ($null -ne $frameInput) {
            $framePath = Join-Path $receiptRoot 'owner-application-native-renderer-readback.json'
            $frameReport = Read-BoundedJson $framePath 16KB
            if (!(Test-ObservationIdentity $frameReport $frameReport 'packaged_windows_x64_native_renderer_readback' 'application_windows_x64_native_renderer_readback') -or
                $frameInput.input_sha256 -cnotmatch '^[0-9a-f]{64}$' -or
                $frameReport.owner_case_inputs_sha256 -cne $bundleManifest.owner_case_inputs_sha256 -or
                $windowReport.owner_case_inputs_sha256 -cne $bundleManifest.owner_case_inputs_sha256 -or
                $frameReport.case_input_sha256 -cne $frameInput.input_sha256 -or
                $frameReport.window_case_input_sha256 -cne $caseInputs.supplemental_native_window.input_sha256 -or
                $frameReport.window_case_input_sha256 -cne $windowReport.case_input_sha256 -or
                $frameReport.window_case_input_sha256 -cne $frameInput.input.window_case_input_sha256 -or
                $frameReport.window_observation_sha256 -cne $windowDigest) {
                throw 'The renderer readback differs from the verified candidate, recipe or window observation.'
            }
            $frame = $frameReport.observation
            $frameStatus = $frame.status
            if ($frameStatus -ceq 'observed') {
                if ($window.status -cne 'supported_and_passed' -or
                    $frame.readback -cne 'egui_glow_root_viewport_rgba' -or
                    $frame.width -isnot [long] -or $frame.width -lt 320 -or $frame.width -gt 4096 -or
                    $frame.height -isnot [long] -or $frame.height -lt 240 -or $frame.height -gt 4096 -or
                    $frame.width * $frame.height -gt 8388608 -or
                    $frame.rgba_sha256 -cnotmatch '^[0-9a-f]{64}$' -or $frame.rgba_sha256 -cmatch '^0{64}$' -or
                    $frame.window_and_readback_observed_ms -isnot [long] -or
                    $frame.window_and_readback_observed_ms -lt $window.startup_ms -or
                    $frame.window_and_readback_observed_ms -gt [Math]::Min(30000, $window.startup_ms + 2000)) {
                    throw 'The renderer readback lacks the verified buffer bounds or owned window closure.'
                }
            } elseif ($frameStatus -cne 'not_run' -or
                ($window.status -ceq 'supported_and_passed' -and $frame.reason -cne 'bounded_owned_readback_unavailable') -or
                ($window.status -cne 'supported_and_passed' -and $frame.reason -cne 'owned_window_startup_and_closure_unverified')) {
                throw 'The renderer readback outcome is unknown.'
            }
            $frameDigest = (Get-FileHash -LiteralPath $framePath -Algorithm SHA256).Hash.ToLowerInvariant()
        }
    }
    $verificationName = $windows[0].name -creplace '\.zip$', '-verification.json'
    $decodeVerification = @($candidate.assets | Where-Object { $_.name -ceq $verificationName })
    $decodeFixturesPath = Join-Path $bundle 'fixtures/decode-fixtures.json'
    Assert-Digest $decodeFixturesPath $ownerReport.decode_fixtures_sha256
    $decodeFixtures = Read-BoundedJson $decodeFixturesPath 128KB
    $decodeReports = @{}
    foreach ($selected in @(
        @{ Fixture = 'h264_8bit'; CaseId = 'application_nvdec_h264_8bit_first_frame'; Profile = 'h264_nvdec_8bit_matroska'; Surface = 'cuda_nv12'; Depth = 8; Name = 'owner-application-nvdec-observation.json' },
        @{ Fixture = 'hevc_8bit'; CaseId = 'application_nvdec_hevc_main_8bit_first_frame'; Profile = 'hevc_nvdec_main_8bit_matroska'; Surface = 'cuda_nv12'; Depth = 8; Name = 'owner-application-nvdec-hevc-observation.json' },
        @{ Fixture = 'av1_8bit'; CaseId = 'application_nvdec_av1_main_8bit_first_frame'; Profile = 'av1_nvdec_main_8bit_matroska'; Surface = 'cuda_nv12'; Depth = 8; Name = 'owner-application-nvdec-av1-observation.json' },
        @{ Fixture = 'hevc_10bit'; CaseId = 'application_nvdec_hevc_main10_10bit_first_frame'; Profile = 'hevc_nvdec_main10_10bit_matroska'; Surface = 'cuda_p010le'; Depth = 10; Name = 'owner-application-nvdec-hevc-main10-observation.json' }
    )) {
        $nvdecPath = Join-Path $receiptRoot $selected.Name
        $nvdecReport = Read-BoundedJson $nvdecPath 16KB
        $nvdec = $nvdecReport.observation
        $nvdecIdentity = $nvdecReport.identities
        $decodeFixture = @($decodeFixtures.fixtures | Where-Object { $_.id -ceq $selected.Fixture })
        $decodeCase = @($ownerReport.cases | Where-Object { $_.id -ceq $selected.Fixture })
        if ($decodeVerification.Count -ne 1 -or $decodeFixture.Count -ne 1 -or $decodeCase.Count -ne 1 -or
            $decodeFixtures.candidate_sha256 -cne $receipt.candidate_sha256) {
            throw 'The packaged decode source evidence is missing or ambiguous.'
        }
        $caseJson = $decodeCase[0] | ConvertTo-Json -Compress -Depth 16
        $sha256 = [Security.Cryptography.SHA256]::Create()
        try {
            $caseDigest = [BitConverter]::ToString($sha256.ComputeHash([Text.Encoding]::UTF8.GetBytes($caseJson))).Replace('-', '').ToLowerInvariant()
        } finally { $sha256.Dispose() }
        if (!(Test-ObservationIdentity $nvdecReport $nvdecIdentity 'packaged_application_nvdec_observation' $selected.CaseId) -or
            $nvdecIdentity.package_sha256 -cne $windows[0].sha256 -or
            $nvdecIdentity.package_verification_sha256 -cne $decodeVerification[0].sha256 -or
            $nvdecIdentity.fixtures_sha256 -cne $ownerReport.decode_fixtures_sha256 -or
            $nvdecIdentity.device_sha256 -cne $ownerReport.device_sha256 -or
            $nvdecIdentity.device_policy_sha256 -cne $ownerReport.device_policy_sha256 -or
            $nvdecReport.ffmpeg_sha256 -cne $ownerReport.ffmpeg.sha256 -or
            $nvdecReport.ffprobe_sha256 -cne $ownerReport.ffprobe.sha256 -or
            $nvdecReport.fixture_id -cne $selected.Fixture -or
            $nvdecReport.fixture_sha256 -cne $decodeFixture[0].encoded.sha256 -or
            $nvdecReport.fixture_sha256 -cne $decodeCase[0].fixture_sha256 -or
            $nvdecReport.component_decode_case_id -cne $decodeCase[0].id -or
            $nvdecReport.component_decode_case_sha256 -cne $caseDigest -or
            $nvdec.status -cnotin @('supported_and_passed', 'supported_but_failed', 'not_run')) {
            throw 'The packaged decode observation does not match the verified candidate.'
        }
        if ($nvdec.status -ceq 'supported_and_passed' -and ($decodeCase[0].status -cne 'supported_and_passed' -or
            $decodeCase[0].bit_depth -ne $selected.Depth -or $nvdec.gpu.profile -cne $selected.Profile -or
            $nvdec.gpu.decoded_surface -cne $selected.Surface)) {
            throw 'The packaged decode observation has no matching component pass, profile or surface.'
        }
        if ($nvdec.status -ceq 'not_run' -and
            $nvdec.reason -cnotin @('Packaged NVDEC execution remains gated', 'Independent component decode did not pass')) {
            throw 'The packaged decode absence reason is unknown.'
        }
        $decodeReports[$selected.Fixture] = [pscustomobject]@{
            Status = $nvdec.status
            Path = $nvdecPath
            Sha256 = (Get-FileHash -LiteralPath $nvdecPath -Algorithm SHA256).Hash.ToLowerInvariant()
        }
    }
    [pscustomobject]@{
        SourceCommit = $SourceCommit
        Candidate = $receipt.candidate_sha256
        CandidateRun = $CandidateRunId
        CandidateAttempt = $manifestArchive.RunAttempt
        CandidateManifestArtifact = $manifestArchive.ArtifactId
        CandidateManifestArchiveSha256 = $manifestArchive.Sha256
        BundleRun = $BundleRunId
        BundleAttempt = $bundleArchive.RunAttempt
        BundleArtifact = $bundleArchive.ArtifactId
        BundleArchiveSha256 = $bundleArchive.Sha256
        WindowsPayloadArtifact = $osArchive.ArtifactId
        WindowsPackageSha256 = $windows[0].sha256
        ApplicationSha256 = $ownerReport.application_sha256
        ComponentProfileSha256 = $ownerReport.profile_sha256
        OwnerDeviceSha256 = $ownerReport.device_sha256
        DriverVersion = $ownerReport.device.driver
        LocalReport = $report
        ReportSha256 = $receipt.report.sha256
        LocalReceipt = $receiptPath
        ReceiptSha256 = $receiptDigest
        PreflightPassed = ($exitCode -eq 0 -and $receipt.all_observed_cases_passed -eq $true)
        PackagedNvencStatus = $applicationReport.observation.status
        LocalPackagedNvencObservation = $applicationObservation
        PackagedNvencObservationSha256 = (Get-FileHash -LiteralPath $applicationObservation -Algorithm SHA256).Hash.ToLowerInvariant()
        PreparedContenderInput = $contenderPath
        PreparedContenderSha256 = $contenderManifest.fixture.encoded.sha256
        PackagedLifecycleStatus = $lifecycleReport.observation.status
        LocalPackagedLifecycleObservation = $lifecyclePath
        PackagedLifecycleObservationSha256 = (Get-FileHash -LiteralPath $lifecyclePath -Algorithm SHA256).Hash.ToLowerInvariant()
        CpuReferenceStatus = $cpu.status
        LocalCpuReferenceObservation = $cpuPath
        CpuReferenceObservationSha256 = (Get-FileHash -LiteralPath $cpuPath -Algorithm SHA256).Hash.ToLowerInvariant()
        NativeWindowStatus = $window.status
        LocalNativeWindowObservation = $windowPath
        NativeWindowObservationSha256 = $windowDigest
        NativeRendererReadbackStatus = $frameStatus
        LocalNativeRendererReadback = $framePath
        NativeRendererReadbackSha256 = $frameDigest
        PackagedNvdecStatus = $decodeReports['h264_8bit'].Status
        LocalPackagedNvdecObservation = $decodeReports['h264_8bit'].Path
        PackagedNvdecObservationSha256 = $decodeReports['h264_8bit'].Sha256
        PackagedHevcNvdecStatus = $decodeReports['hevc_8bit'].Status
        LocalPackagedHevcNvdecObservation = $decodeReports['hevc_8bit'].Path
        PackagedHevcNvdecObservationSha256 = $decodeReports['hevc_8bit'].Sha256
        PackagedHevcMain10NvdecStatus = $decodeReports['hevc_10bit'].Status
        LocalPackagedHevcMain10NvdecObservation = $decodeReports['hevc_10bit'].Path
        PackagedHevcMain10NvdecObservationSha256 = $decodeReports['hevc_10bit'].Sha256
        PackagedAv1NvdecStatus = $decodeReports['av1_8bit'].Status
        LocalPackagedAv1NvdecObservation = $decodeReports['av1_8bit'].Path
        PackagedAv1NvdecObservationSha256 = $decodeReports['av1_8bit'].Sha256
    }
} -SourceCommit '<exact commit>' -CandidateRunId '<initial release run ID>' -BundleRunId '<owner candidate run ID>' -BundleManifestSha256 '<owner bundle manifest hash>'
```

A receipt proves which bytes the harness recorded. The associated report
contains the device and driver observations, passed and failed cases, and
fixture identities. You can review it before sharing the report, its receipt,
and the printed receipt SHA-256. The files stay on your PC until you share
them. Submit the reviewed files through the protected owner import using
their exact bytes.
[Import a completed hardware preflight](release-evidence.md#import-a-completed-hardware-preflight)

The command also prints the status, local path and SHA-256 of the packaged
application H.264 NVENC observation. That file records one reviewed profile
for the same candidate, fixtures, media components and owner device. It stays
separate from the preflight receipt and does not enter the protected import.
The same command verifies the separate contender input and records a packaged
lifecycle observation. An unavailable submission or a missed active window
reports `not_run`. A passing observation requires contention between two
actual packaged owners, cancellation with native settlement, and independent
verification of the newly admitted output. The file stays local for review.
If you share lifecycle evidence, send the JSON observation and its printed
SHA-256. Keep the protected `nvenc-lifecycle` working folder on your PC.

The CPU-only reference runs the packaged CLI in a fresh data root. It checks
the software plan, original and exported clocks, pixels, published digest,
and native Job closure. Review its JSON and SHA-256 before sharing it.

If the harness writes `owner-application-gpu-required-rejection-observation.json`
beside the CPU reference, review both reports. In PowerShell, get the refusal
report's lowercase SHA-256 with
`(Get-FileHash -LiteralPath '<report-path>' -Algorithm SHA256).Hash.ToLowerInvariant()`.
For the `gpu_required_rejection` input, join that digest and the printed
`CpuReferenceObservationSha256` with a colon, in that order.
[Import a completed hardware preflight](release-evidence.md#import-a-completed-hardware-preflight)

The verified app also opens one window on the signed-in desktop using a fresh
local data directory. The qualification command checks the window's process
ownership, observes the workspace's successful initial `assets.list` request,
and closes its private Windows Job. Keep the desktop unlocked for this step.
A missing desktop or owned window reports `not_run`. A window with no confirmed
initial owner request reports `supported_but_failed`. The command prints the
native window observation path and SHA-256 and leaves the file local. The
observation contains no screenshots, window titles, raw handles, or user data.
Normal in-app quit has separate scope.

If the candidate includes the renderer readback recipe, the same launch tries
one bounded capture of its default workspace after the asset list is ready.
The separate receipt links its width, height and RGBA digest to the matching
native window observation and closed Job. It stores metadata only and remains
on your PC. This measures the application's rendered buffer before display
swap. Physical presentation, warm startup, memory usage and complete owner
qualification still require separate evidence.

The command prints separate status, local path and SHA-256 entries for the
packaged H.264, HEVC Main 8-bit, HEVC Main 10 and AV1 Main 8-bit NVDEC
first-frame observations. A passing observation requires the matching component decode,
identical CPU and CUDA reference pixels, the reviewed device and the closed
native process group.
A missing component pass reports `not_run`. Report files stay on your PC for
review. To share one, use the printed status, path and SHA-256 for that fixture.
The protected import takes the fixture and digest in one `nvdec_observation`
input. Keep the private GPU UUID on your PC.
[Import a completed hardware preflight](release-evidence.md#import-a-completed-hardware-preflight)
