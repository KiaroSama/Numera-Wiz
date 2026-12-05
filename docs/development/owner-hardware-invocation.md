# Owner GPU preflight in PowerShell

For a transient failure or an expired owner bundle with its candidate inputs
still retained, start a new `candidate.yml` dispatch on the same main commit
with the same `candidate_run_id`. A rerun of failed jobs can leave the bundle
in the prior attempt. If the pinned CI fixture archives expired, use a complete
successful main CI attempt with retained artifacts to assemble a fresh
`initial-release.yml` candidate with `publish=false`. Start the owner candidate
workflow with that new candidate run ID.

Once the run finishes and its **owner-preflight-bundle** job succeeds, copy
the full block under **Owner GPU preflight command** from the summary of that
job. A separate hosted fixture job may have failed. Run it once
in PowerShell 7 from a signed-in, unlocked Windows 11 Enterprise x64 desktop
with the RTX 4070 Ti and an authenticated GitHub CLI. The generated block
contains the exact commit, two run IDs and owner bundle SHA-256.
It writes the report and receipt
under a new directory in your Documents folder. The template below is the
source used to generate that block.

For each H.264, HEVC or AV1 fixture that passes the independent NVDEC
comparison, the harness requests its first frame through the ordinary CLI
with the selected GPU UUID. The local Windows x64 owner must admit the
original source, installed device and pinned components. The frame needs a matching
native process closure receipt. If the component comparison fails, the
packaged decode is recorded as `not_run`. A refusal from the packaged owner
after a component pass is recorded as `supported_but_failed`.

The local Windows x64 owner's CLI selects the HEVC Main 10 profile with
`media preview-frame --asset ID --stream 0 --frame 0 --gpu-device GPU-UUID --gpu-profile hevc-main10`.
In the native Source preview, **NVIDIA decode** selects it from the registered
stream. This profile needs progressive, limited-range BT.709 Main 10 Matroska
and a CUDA P010LE surface.
For 10-bit AV1 Main, use `--gpu-profile av1-main10` with the same command.
That route also uses P010LE.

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
  $sha256Pattern = '^[0-9a-f]{64}$'
  $failStatus = 'supported_but_failed'
  $passStatus = 'supported_and_passed'
  if ($SourceCommit -cnotmatch '^[0-9a-f]{40}$' -or
    $BundleManifestSha256 -cnotmatch $sha256Pattern -or
    $CandidateRunId -cnotmatch '^[1-9][0-9]{0,19}$' -or
    $BundleRunId -cnotmatch '^[1-9][0-9]{0,19}$') {
    throw 'Enter the candidate commit, run IDs and bundle SHA-256.'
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

  function Get-Sha256([string] $File) {
    (Get-FileHash -LiteralPath $File -Algorithm SHA256).Hash.ToLowerInvariant()
  }

  function Assert-Digest([string] $File, [string] $Digest) {
    if ($Digest -cnotmatch $sha256Pattern -or
      (Get-Sha256 $File) -cne $Digest) {
      throw 'Downloaded file SHA-256 mismatch.'
    }
  }

  function Read-BoundedJson([string] $File, [long] $Limit) {
    $item = Get-Item -LiteralPath $File
    if ($item -isnot [IO.FileInfo] -or $item.Length -le 0 -or $item.Length -gt $Limit -or
      ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0) {
      throw 'Redirected or out-of-bounds JSON evidence file.'
    }
    Get-Content -LiteralPath $File -Raw -Encoding utf8 | ConvertFrom-Json
  }

  function Get-Archive([string] $RunId, [string] $Workflow, [string] $Name, [long] $Limit) {
    $ownerBundle = $Workflow -ceq 'candidate.yml'
    $run = Get-Json "repos/$repo/actions/runs/$RunId"
    if ([string]$run.id -cne $RunId -or [string]$run.run_attempt -cnotmatch '^[1-9][0-9]{0,9}$' -or
      $run.status -cne 'completed' -or
      ($run.conclusion -cne 'success' -and !($ownerBundle -and $run.conclusion -ceq 'failure'))) {
      throw 'Workflow run failed verification.'
    }
    $attemptPath = "repos/$repo/actions/runs/$RunId/attempts/$($run.run_attempt)"
    $attempt = Get-Json $attemptPath
    if ([string]$attempt.id -cne $RunId -or $attempt.run_attempt -ne $run.run_attempt -or
      $attempt.head_sha -cne $SourceCommit -or $attempt.head_branch -cne 'main' -or
      $attempt.event -cne 'workflow_dispatch' -or $attempt.path -cne ".github/workflows/$Workflow" -or
      $attempt.repository.full_name -cne $repo -or $attempt.head_repository.full_name -cne $repo -or
      $attempt.status -cne 'completed' -or $attempt.conclusion -cne $run.conclusion -or !$attempt.run_started_at) {
      throw 'Workflow attempt failed verification.'
    }
    $from = [DateTimeOffset]$attempt.run_started_at
    $until = [DateTimeOffset]::MaxValue
    if ($ownerBundle) {
      $owner = ($repo -split '/')[0]
      if ($attempt.actor.login -cne $owner -or $attempt.triggering_actor.login -cne $owner) {
        throw 'The protected owner candidate was not dispatched by the repository owner.'
      }
      $producer = @((Get-Json "$attemptPath/jobs?per_page=100").jobs | Where-Object {
        $_.name -ceq 'owner-preflight-bundle' -and $_.status -ceq 'completed' -and $_.conclusion -ceq 'success' -and
        [string]$_.run_id -ceq $RunId -and $_.run_attempt -eq $run.run_attempt -and
        $_.head_sha -ceq $SourceCommit -and $_.labels -ccontains 'windows-2025'
      })
      if ($producer.Count -ne 1) { throw 'Expected one successful protected Windows bundle job.' }
      $uploadName = switch -CaseSensitive ($Name) {
        'numera-owner-hardware-preflight' { 'Retain the prebuilt preflight bundle' }
        'numera-owner-application-fixtures' { 'Retain the separately bounded CPU-prepared contender fixture' }
        default { throw 'Unexpected protected bundle artifact name.' }
      }
      $upload = @($producer[0].steps | Where-Object {
        $_.name -ceq $uploadName -and $_.status -ceq 'completed' -and $_.conclusion -ceq 'success' -and
        $_.started_at -and $_.completed_at -and [DateTimeOffset]$_.started_at -ge $from -and
        [DateTimeOffset]$_.completed_at -ge [DateTimeOffset]$_.started_at
      })
      if ($upload.Count -ne 1) { throw 'Expected one successful protected artifact upload.' }
      $from = [DateTimeOffset]$upload[0].started_at
      $until = [DateTimeOffset]$upload[0].completed_at
    }
    $list = Get-Json "repos/$repo/actions/runs/$RunId/artifacts" @('-X', 'GET', '-f', "name=$Name", '-f', 'per_page=100')
    $matching = @($list.artifacts | Where-Object {
      $_.name -ceq $Name -and
      $_.workflow_run.head_sha -ceq $SourceCommit -and $_.workflow_run.head_branch -ceq 'main' -and
      [string]$_.workflow_run.id -ceq $RunId -and
      [DateTimeOffset]$_.created_at -ge $from -and [DateTimeOffset]$_.created_at -le $until -and
      $_.size_in_bytes -gt 0 -and $_.size_in_bytes -le $Limit -and
      $_.digest -cmatch '^sha256:[0-9a-f]{64}$'
    })
    $artifacts = @($matching | Where-Object { $_.expired -eq $false })
    if ($artifacts.Count -eq 0 -and @($matching | Where-Object { $_.expired -eq $true }).Count -gt 0) {
      throw "The exact artifact expired. Follow the owner preflight recovery instructions for $Name."
    }
    if ($artifacts.Count -ne 1) { throw 'Expected one matching retained artifact.' }
    $artifact = $artifacts[0]
    if ([string]$artifact.id -cnotmatch '^[1-9][0-9]{0,19}$') { throw 'Invalid archive artifact ID.' }
    $destination = Join-Path $root "$Name.zip"
    $token = & $gh auth token --hostname github.com
    if ($LASTEXITCODE -ne 0 -or !$token) { throw 'Sign in to GitHub CLI on this PC first.' }
    try {
      Invoke-WebRequest -Uri "https://api.github.com/repos/$repo/actions/artifacts/$($artifact.id)/zip" `
        -Headers @{ Accept = 'application/vnd.github+json'; Authorization = "Bearer $token" } `
        -MaximumRedirection 4 -TimeoutSec 600 -OutFile $destination
    } catch {
      if ($_.Exception.Response.StatusCode -eq 410) { throw "The artifact $Name expired before download." }
      throw
    } finally {
      Remove-Variable token
    }
    if ((Get-Item -LiteralPath $destination).Length -ne $artifact.size_in_bytes) {
      throw 'Downloaded artifact byte count mismatch.'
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
    if (Test-Path -LiteralPath $Destination) { throw 'Extraction directory already exists.' }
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
          throw 'Archive path escapes or aliases the destination.'
        }
        if ($directory) {
          if ($entry.Length -ne 0) { throw 'Archive directory contains data.' }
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
  $bundleInfo = Read-BoundedJson $bundlePath 16KB
  Assert-Digest $bundlePath $BundleManifestSha256
  if ($bundleInfo.schema_version -ne 1 -or $bundleInfo.source_sha -cne $SourceCommit -or
    $bundleInfo.candidate_run_id -cne $CandidateRunId -or $bundleInfo.bundle_run_id -cne $BundleRunId -or
    $bundleInfo.bundle_run_attempt -ne $bundleArchive.RunAttempt -or
    $bundleInfo.scope -cne 'owner_nvenc_nvdec_preflight') {
    throw 'Preflight bundle source or attempt mismatch.'
  }
  $manifestArchive = Get-Archive $CandidateRunId 'initial-release.yml' 'numera-release-candidate-manifest' 1MB
  if ($manifestArchive.ArtifactId -cne $bundleInfo.candidate_manifest_artifact_id) {
    throw 'Candidate manifest artifact mismatch.'
  }
  $manifestFolder = Join-Path $root 'candidate'
  Expand-PinnedArchive $manifestArchive.Path $manifestFolder 1MB
  $candidatePath = Join-Path $manifestFolder 'candidate-manifest.json'
  $candidate = Read-BoundedJson $candidatePath 1MB
  Assert-Digest $candidatePath $bundleInfo.candidate_sha256
  Assert-Digest (Join-Path $bundle 'candidate-manifest.json') $bundleInfo.candidate_sha256
  if ($candidate.schema_version -ne 1 -or $candidate.source_sha -cne $SourceCommit -or
    $candidate.owner_target.platform -cne 'windows-x64') {
    throw 'Candidate manifest source or platform mismatch.'
  }
  $harness = Join-Path $bundle 'numera-qualify.exe'
  Assert-Digest $harness $bundleInfo.harness_sha256

  $contenderPath = $null
  $contenderRoot = $null
  $contenderInfo = $null
  if ($bundleInfo.PSObject.Properties['application_fixtures_sha256']) {
    $contenderArchive = Get-Archive $BundleRunId 'candidate.yml' 'numera-owner-application-fixtures' 64MB
    if ($contenderArchive.RunAttempt -ne $bundleArchive.RunAttempt -or
      $contenderArchive.ArtifactId -ceq $bundleArchive.ArtifactId) {
      throw 'Contender fixture bundle attempt mismatch.'
    }
    $contenderRoot = Join-Path $root 'application-fixtures'
    Expand-PinnedArchive $contenderArchive.Path $contenderRoot 64MB
    $contenderManifestPath = Join-Path $contenderRoot 'owner-application-fixtures.json'
    $contenderInfo = Read-BoundedJson $contenderManifestPath 16KB
    Assert-Digest $contenderManifestPath $bundleInfo.application_fixtures_sha256
    $contender = $contenderInfo.fixture
    if ($contenderInfo.schema_version -ne 1 -or
      $contenderInfo.scope -cne 'hosted_cpu_prepared_packaged_nvenc_contender' -or
      $contenderInfo.source_sha -cne $SourceCommit -or
      $contenderInfo.candidate_sha256 -cne $bundleInfo.candidate_sha256 -or
      $contenderInfo.application_sha256 -cne $candidate.owner_target.application_sha256 -or
      $contenderInfo.profile_sha256 -cne $candidate.owner_target.profile_sha256 -or
      $contenderInfo.hardware_exercised -isnot [bool] -or $contenderInfo.hardware_exercised -or
      $contender.id -cne 'application_nvenc_contender_h264_720p' -or
      $contender.filename -cne 'application-contender-h264-720p.mkv' -or
      $contender.encoded.bytes -le 0 -or $contender.encoded.bytes -gt 62MB -or
      $contender.clock.packet_count -ne 4800 -or $contender.clock.first_pts -ne 0 -or
      $contender.clock.last_pts -ne 199958 -or $contender.clock.time_base -cne '1/1000' -or
      @(Get-ChildItem -LiteralPath $contenderRoot -Force).Count -ne 2) {
      throw 'Contender fixture candidate or input scope mismatch.'
    }
    $contenderPath = Join-Path $contenderRoot 'application-contender-h264-720p.mkv'
    if ((Get-Item -LiteralPath $contenderPath).Length -ne $contender.encoded.bytes) {
      throw 'Contender fixture byte count mismatch.'
    }
    Assert-Digest $contenderPath $contender.encoded.sha256
  }

  $windows = @($candidate.assets | Where-Object { $_.name -cmatch '^numera-wiz-[0-9]+\.[0-9]+\.[0-9]+-windows-x64\.zip$' })
  if ($windows.Count -ne 1) { throw 'Expected one Windows x64 ZIP.' }
  $osArchive = Get-Archive $CandidateRunId 'initial-release.yml' 'numera-release-owner-payload' 2GB
  if ($osArchive.RunAttempt -ne $manifestArchive.RunAttempt) {
    throw 'Candidate manifest and Windows package attempt mismatch.'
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
  $receipts = Join-Path $root 'receipt'
  $harnessArgs = @($bundlePath, $BundleManifestSha256, $application, $receipts)
  if ($contenderRoot) { $harnessArgs += $contenderRoot }
  & $harness @harnessArgs
  $exitCode = $LASTEXITCODE
  $receiptPath = Join-Path $receipts 'owner-preflight-receipt.json'
  if (!(Test-Path -LiteralPath $receiptPath -PathType Leaf)) {
    throw "Qualification ended before generating a receipt. Files are in $root"
  }
  $receipt = Read-BoundedJson $receiptPath 16KB
  if ($receipt.schema_version -notin @(1, 2) -or $receipt.scope -cne 'owner_nvenc_nvdec_preflight' -or
    $receipt.bundle_manifest_sha256 -cne $BundleManifestSha256 -or
    $receipt.candidate_sha256 -cne $bundleInfo.candidate_sha256 -or
    $receipt.report.name -cne 'owner-preflight.json' -or $receipt.all_observed_cases_passed -isnot [bool]) {
    throw 'Owner receipt candidate mismatch.'
  }
  $report = Join-Path $receipts 'owner-preflight.json'
  $reportInfo = Read-BoundedJson $report 256KB
  Assert-Digest $report $receipt.report.sha256
  $invocationPattern = '^[0-9a-f]{12}4[0-9a-f]{3}[89ab][0-9a-f]{15}\z'
  if ($reportInfo.schema_version -ne $receipt.schema_version -or
    ($receipt.schema_version -eq 1 -and
      ($null -ne $receipt.PSObject.Properties['invocation_id'] -or
        $null -ne $reportInfo.PSObject.Properties['invocation_id'])) -or
    ($receipt.schema_version -eq 2 -and
      ($receipt.invocation_id -isnot [string] -or $reportInfo.invocation_id -isnot [string] -or
        $receipt.invocation_id -cnotmatch $invocationPattern -or
        $reportInfo.invocation_id -cne $receipt.invocation_id))) {
    throw 'Owner report and receipt version or invocation mismatch.'
  }
  if ((Get-Item -LiteralPath $report).Length -ne $receipt.report.bytes -or
    $reportInfo.scope -cne 'owner_nvenc_nvdec_preflight' -or
    $reportInfo.candidate_sha256 -cne $receipt.candidate_sha256 -or
    $reportInfo.bundle_manifest_sha256 -cne $BundleManifestSha256 -or
    $reportInfo.application_sha256 -cne $candidate.owner_target.application_sha256 -or
    $reportInfo.profile_sha256 -cne $candidate.owner_target.profile_sha256 -or
    $reportInfo.harness_sha256 -cne $bundleInfo.harness_sha256 -or
    $reportInfo.decode_fixtures_sha256 -cne $bundleInfo.decode_fixtures_sha256 -or
    $reportInfo.device_policy_sha256 -cne $bundleInfo.device_policy_sha256 -or
    $reportInfo.device_sha256 -cnotmatch $sha256Pattern -or
    $reportInfo.device.driver -cnotmatch '^[0-9.]{1,32}$' -or
    $reportInfo.ffmpeg.sha256 -cnotmatch $sha256Pattern -or
    $reportInfo.ffprobe.sha256 -cnotmatch $sha256Pattern) {
    throw 'Owner report candidate or receipt mismatch.'
  }
  $corpusSha = $reportInfo.decode_fixtures_sha256
  $policySha = $reportInfo.device_policy_sha256
  $deviceSha = $reportInfo.device_sha256
  $ffmpegSha = $reportInfo.ffmpeg.sha256
  $ffprobeSha = $reportInfo.ffprobe.sha256
  if ($null -ne $contenderInfo -and
    ($contenderInfo.fixture.ffmpeg_sha256 -cne $ffmpegSha -or
     $contenderInfo.fixture.ffprobe_sha256 -cne $ffprobeSha)) {
    throw 'Contender fixture media component mismatch.'
  }
  $nvencPath = Join-Path $receipts 'owner-application-nvenc-observation.json'
  $nvenc = Read-BoundedJson $nvencPath 32KB
  if ($nvenc.schema_version -ne 1 -or
    $nvenc.scope -cne 'packaged_application_nvenc_observation' -or
    $nvenc.case_id -cne 'application_nvenc_h264_8bit' -or
    $nvenc.candidate_sha256 -cne $receipt.candidate_sha256 -or
    $nvenc.bundle_manifest_sha256 -cne $BundleManifestSha256 -or
    $nvenc.application_sha256 -cne $reportInfo.application_sha256 -or
    $nvenc.profile_sha256 -cne $reportInfo.profile_sha256 -or
    $nvenc.harness_sha256 -cne $reportInfo.harness_sha256 -or
    $nvenc.fixtures_sha256 -cne $corpusSha -or
    $nvenc.device_policy_sha256 -cne $policySha -or
    $nvenc.device_sha256 -cne $deviceSha -or
    $nvenc.ffmpeg_sha256 -cne $ffmpegSha -or
    $nvenc.ffprobe_sha256 -cne $ffprobeSha -or
    $nvenc.qualifies_release -isnot [bool] -or $nvenc.qualifies_release -or
    $nvenc.observation.status -cnotin @($passStatus, $failStatus, 'not_run', 'unavailable_on_this_device')) {
    throw 'Application observation candidate mismatch.'
  }
  $receiptDigest = (Get-Sha256 $receiptPath)
  function Test-ObservationIdentity($Document, $Identity, [string] $Scope, [string] $Case) {
    !($Document.schema_version -ne 1 -or $Document.scope -cne $Scope -or $Document.case_id -cne $Case -or
      $Identity.source_sha -cne $SourceCommit -or $Identity.candidate_sha256 -cne $receipt.candidate_sha256 -or
      $Identity.bundle_manifest_sha256 -cne $BundleManifestSha256 -or
      $Identity.owner_preflight_receipt_sha256 -cne $receiptDigest -or
      $Identity.owner_preflight_report_sha256 -cne $receipt.report.sha256 -or
      $Identity.application_sha256 -cne $reportInfo.application_sha256 -or
      $Identity.profile_sha256 -cne $reportInfo.profile_sha256 -or
      $Identity.harness_sha256 -cne $reportInfo.harness_sha256 -or
      $Document.qualifies_release -isnot [bool] -or $Document.qualifies_release)
  }
  $lifecyclePath = Join-Path $receipts 'owner-application-nvenc-lifecycle-observation.json'
  $lifecycle = Read-BoundedJson $lifecyclePath 32KB
  if (!(Test-ObservationIdentity $lifecycle $lifecycle 'packaged_application_nvenc_lifecycle_observation' 'application_gpu_concurrency_and_cancel') -or
    $lifecycle.fixtures_sha256 -cne $corpusSha -or
    $lifecycle.device_policy_sha256 -cne $policySha -or
    $lifecycle.device_sha256 -cne $deviceSha -or
    $lifecycle.ffmpeg_sha256 -cne $ffmpegSha -or
    $lifecycle.ffprobe_sha256 -cne $ffprobeSha -or
    $lifecycle.observation.status -cnotin @($passStatus, $failStatus, 'not_run')) {
    throw 'Lifecycle observation candidate mismatch.'
  }
  if ($lifecycle.observation.status -eq $passStatus -or $lifecycle.contender_sha256) {
    if (!$contenderInfo -or
      $lifecycle.contender_manifest_sha256 -cne $bundleInfo.application_fixtures_sha256 -or
      $lifecycle.contender_sha256 -cne $contenderInfo.fixture.encoded.sha256) {
      throw 'Lifecycle observation contender fixture mismatch.'
    }
  }
  $cpuPath = Join-Path $receipts 'owner-application-cpu-reference-observation.json'
  $cpuReport = Read-BoundedJson $cpuPath 16KB
  if (!(Test-ObservationIdentity $cpuReport $cpuReport 'packaged_windows_x64_cpu_reference_observation' 'application_cpu_only_reference')) {
    throw 'CPU reference candidate mismatch.'
  }
  $cpu = $cpuReport.observation
  if ($cpu.status -ceq $passStatus) {
    if ($cpu.settings.compute.mode -cne 'cpu_only' -or $cpu.reviewed_encoder -cne 'libx264' -or
      $cpu.ffmpeg_sha256 -cne $ffmpegSha -or $cpu.ffprobe_sha256 -cne $ffprobeSha -or
      $cpu.observed_hardware_media_arguments -isnot [bool] -or $cpu.observed_hardware_media_arguments -or
      $cpu.owner_job_closure.coordinator_joined -isnot [bool] -or !$cpu.owner_job_closure.coordinator_joined) {
      throw 'CPU reference lacks software routing or owned closure.'
    }
  } elseif ($cpu.status -cne $failStatus -or $cpu.reason -cne 'CPU-only reference or native owner closure failed') {
    throw 'The CPU-only reference outcome is unknown.'
  }
  $windowPath = Join-Path $receipts 'owner-application-native-window-observation.json'
  $windowReport = Read-BoundedJson $windowPath 16KB
  if (!(Test-ObservationIdentity $windowReport $windowReport 'packaged_windows_x64_native_window_observation' 'application_windows_x64_native_window_startup_owned_closure')) {
    throw 'Native window observation candidate mismatch.'
  }
  $window = $windowReport.observation
  if ($window.status -ceq $passStatus) {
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
      throw 'Native window startup or owned closure unverified.'
    }
  } elseif ($window.status -ceq 'not_run') {
    if ($window.reason -cnotin @('no_active_interactive_desktop', 'interactive_desktop_became_unavailable',
      'no_owned_window_within_startup_budget', 'application_exited_before_window')) {
      throw 'The native window absence reason is unknown.'
    }
  } elseif ($window.status -cne $failStatus -or
    $window.reason -cnotin @('qualification_or_owned_closure_failed', 'owned_editor_window_without_initial_owner_command')) {
    throw 'The native window outcome is unknown.'
  }
  $windowDigest = (Get-Sha256 $windowPath)
  $frameStatus = 'not_prepared'
  $framePath = $null
  $frameDigest = $null
  $av1Main10Input = $null
  if ($bundleInfo.PSObject.Properties['owner_case_inputs_sha256']) {
    $caseInputPath = Join-Path $bundle 'owner-qualification-inputs.json'
    Assert-Digest $caseInputPath $bundleInfo.owner_case_inputs_sha256
    $inputs = Read-BoundedJson $caseInputPath 16KB
    $av1Main10Input = $inputs.packaged_nvdec_inputs.application_nvdec_av1_10bit
    $renderInput = $inputs.supplemental_native_renderer_readback
    if ($null -ne $renderInput) {
      $framePath = Join-Path $receipts 'owner-application-native-renderer-readback.json'
      $renderReport = Read-BoundedJson $framePath 16KB
      if (!(Test-ObservationIdentity $renderReport $renderReport 'packaged_windows_x64_native_renderer_readback' 'application_windows_x64_native_renderer_readback') -or
        $renderInput.input_sha256 -cnotmatch $sha256Pattern -or
        $renderReport.owner_case_inputs_sha256 -cne $bundleInfo.owner_case_inputs_sha256 -or
        $windowReport.owner_case_inputs_sha256 -cne $bundleInfo.owner_case_inputs_sha256 -or
        $renderReport.case_input_sha256 -cne $renderInput.input_sha256 -or
        $renderReport.window_case_input_sha256 -cne $inputs.supplemental_native_window.input_sha256 -or
        $renderReport.window_case_input_sha256 -cne $windowReport.case_input_sha256 -or
        $renderReport.window_case_input_sha256 -cne $renderInput.input.window_case_input_sha256 -or
        $renderReport.window_observation_sha256 -cne $windowDigest) {
        throw 'Renderer readback candidate, recipe or window mismatch.'
      }
      $frame = $renderReport.observation
      $frameStatus = $frame.status
      if ($frameStatus -ceq 'observed') {
        if ($window.status -cne $passStatus -or
          $frame.readback -cne 'egui_glow_root_viewport_rgba' -or
          $frame.width -isnot [long] -or $frame.width -lt 320 -or $frame.width -gt 4096 -or
          $frame.height -isnot [long] -or $frame.height -lt 240 -or $frame.height -gt 4096 -or
          $frame.width * $frame.height -gt 8388608 -or
          $frame.rgba_sha256 -cnotmatch $sha256Pattern -or $frame.rgba_sha256 -cmatch '^0{64}$' -or
          $frame.window_and_readback_observed_ms -isnot [long] -or
          $frame.window_and_readback_observed_ms -lt $window.startup_ms -or
          $frame.window_and_readback_observed_ms -gt [Math]::Min(30000, $window.startup_ms + 2000)) {
          throw 'Renderer buffer bounds or owned window closure unverified.'
        }
      } elseif ($frameStatus -cne 'not_run' -or
        ($window.status -ceq $passStatus -and $frame.reason -cne 'bounded_owned_readback_unavailable') -or
        ($window.status -cne $passStatus -and $frame.reason -cne 'owned_window_startup_and_closure_unverified')) {
        throw 'The renderer readback outcome is unknown.'
      }
      $frameDigest = (Get-Sha256 $framePath)
    }
  }
  $verifyName = $windows[0].name -creplace '\.zip$', '-verification.json'
  $decodeVerify = @($candidate.assets | Where-Object { $_.name -ceq $verifyName })
  $fixturesPath = Join-Path $bundle 'fixtures/decode-fixtures.json'
  Assert-Digest $fixturesPath $corpusSha
  $fixtures = Read-BoundedJson $fixturesPath 128KB
  $decodes = @{}
  function New-DecodeProfile($Fixture, $Case, $Wire, $Surface, [int] $Depth, $Suffix) {
    @{
      Fixture = $Fixture
      CaseId = "application_nvdec_${Case}_first_frame"
      Profile = $Wire
      Surface = $Surface
      Depth = $Depth
      Name = "owner-application-nvdec${Suffix}-observation.json"
    }
  }
  $decodeProfiles = @(
    (New-DecodeProfile 'h264_8bit' 'h264_8bit' 'h264_nvdec_8bit_matroska' 'cuda_nv12' 8 ''),
    (New-DecodeProfile 'hevc_8bit' 'hevc_main_8bit' 'hevc_nvdec_main_8bit_matroska' 'cuda_nv12' 8 '-hevc'),
    (New-DecodeProfile 'av1_8bit' 'av1_main_8bit' 'av1_nvdec_main_8bit_matroska' 'cuda_nv12' 8 '-av1'),
    (New-DecodeProfile 'hevc_10bit' 'hevc_main10_10bit' 'hevc_nvdec_main10_10bit_matroska' 'cuda_p010le' 10 '-hevc-main10')
  )
  if ($null -ne $av1Main10Input) {
    if ($av1Main10Input.status -cne 'owner_run_pending' -or
      $av1Main10Input.input_sha256 -cnotmatch $sha256Pattern) {
      throw 'AV1 Main 10 input contract mismatch.'
    }
    $decodeProfiles += (New-DecodeProfile 'av1_10bit' 'av1_main_10bit' 'av1_nvdec_main_10bit_matroska' 'cuda_p010le' 10 '-av1-main10')
  }
  foreach ($selected in $decodeProfiles) {
    $nvdecPath = Join-Path $receipts $selected.Name
    $nvdecReport = Read-BoundedJson $nvdecPath 16KB
    $nvdec = $nvdecReport.observation
    $nvdecIdentity = $nvdecReport.identities
    $decodeFixture = @($fixtures.fixtures | Where-Object { $_.id -ceq $selected.Fixture })
    $decodeCase = @($reportInfo.cases | Where-Object { $_.id -ceq $selected.Fixture })
    if ($decodeVerify.Count -ne 1 -or $decodeFixture.Count -ne 1 -or $decodeCase.Count -ne 1 -or
      $fixtures.candidate_sha256 -cne $receipt.candidate_sha256) {
      throw 'Missing or ambiguous decode source evidence.'
    }
    $caseJson = $decodeCase[0] | ConvertTo-Json -Compress -Depth 16
    $sha256 = [Security.Cryptography.SHA256]::Create()
    try {
      $caseDigest = [BitConverter]::ToString($sha256.ComputeHash([Text.Encoding]::UTF8.GetBytes($caseJson))).Replace('-', '').ToLowerInvariant()
    } finally { $sha256.Dispose() }
    if (!(Test-ObservationIdentity $nvdecReport $nvdecIdentity 'packaged_application_nvdec_observation' $selected.CaseId) -or
      $nvdecIdentity.package_sha256 -cne $windows[0].sha256 -or
      $nvdecIdentity.package_verification_sha256 -cne $decodeVerify[0].sha256 -or
      $nvdecIdentity.fixtures_sha256 -cne $corpusSha -or
      $nvdecIdentity.device_sha256 -cne $deviceSha -or
      $nvdecIdentity.device_policy_sha256 -cne $policySha -or
      $nvdecReport.ffmpeg_sha256 -cne $ffmpegSha -or
      $nvdecReport.ffprobe_sha256 -cne $ffprobeSha -or
      $nvdecReport.fixture_id -cne $selected.Fixture -or
      $nvdecReport.fixture_sha256 -cne $decodeFixture[0].encoded.sha256 -or
      $nvdecReport.fixture_sha256 -cne $decodeCase[0].fixture_sha256 -or
      $nvdecReport.component_decode_case_id -cne $decodeCase[0].id -or
      $nvdecReport.component_decode_case_sha256 -cne $caseDigest -or
      $nvdec.status -cnotin @($passStatus, $failStatus, 'not_run')) {
      throw 'Decode observation candidate mismatch.'
    }
    if ($nvdec.status -ceq $passStatus -and ($decodeCase[0].status -cne $passStatus -or
      $decodeCase[0].bit_depth -ne $selected.Depth -or $nvdec.gpu.profile -cne $selected.Profile -or
      $nvdec.gpu.decoded_surface -cne $selected.Surface)) {
      throw 'Decode component pass, profile or surface mismatch.'
    }
    if ($nvdec.status -ceq 'not_run' -and
      $nvdec.reason -cnotin @('Packaged NVDEC execution remains gated', 'Independent component decode did not pass')) {
      throw 'The packaged decode absence reason is unknown.'
    }
    $decodes[$selected.Fixture] = [pscustomobject]@{
      Status = $nvdec.status
      Path = $nvdecPath
      Sha256 = (Get-Sha256 $nvdecPath)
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
    ApplicationSha256 = $reportInfo.application_sha256
    ComponentProfileSha256 = $reportInfo.profile_sha256
    OwnerDeviceSha256 = $deviceSha
    DriverVersion = $reportInfo.device.driver
    LocalReport = $report
    ReportSha256 = $receipt.report.sha256
    LocalReceipt = $receiptPath
    ReceiptSha256 = $receiptDigest
    PreflightPassed = ($exitCode -eq 0 -and $receipt.all_observed_cases_passed -eq $true)
    PackagedNvencStatus = $nvenc.observation.status
    LocalPackagedNvencObservation = $nvencPath
    PackagedNvencObservationSha256 = (Get-Sha256 $nvencPath)
    PreparedContenderInput = $contenderPath
    PreparedContenderSha256 = $contenderInfo.fixture.encoded.sha256
    PackagedLifecycleStatus = $lifecycle.observation.status
    LocalPackagedLifecycleObservation = $lifecyclePath
    PackagedLifecycleObservationSha256 = (Get-Sha256 $lifecyclePath)
    CpuReferenceStatus = $cpu.status
    LocalCpuReferenceObservation = $cpuPath
    CpuReferenceObservationSha256 = (Get-Sha256 $cpuPath)
    NativeWindowStatus = $window.status
    LocalNativeWindowObservation = $windowPath
    NativeWindowObservationSha256 = $windowDigest
    NativeRendererReadbackStatus = $frameStatus
    LocalNativeRendererReadback = $framePath
    NativeRendererReadbackSha256 = $frameDigest
    PackagedNvdecStatus = $decodes['h264_8bit'].Status
    LocalPackagedNvdecObservation = $decodes['h264_8bit'].Path
    PackagedNvdecObservationSha256 = $decodes['h264_8bit'].Sha256
    PackagedHevcNvdecStatus = $decodes['hevc_8bit'].Status
    LocalPackagedHevcNvdecObservation = $decodes['hevc_8bit'].Path
    PackagedHevcNvdecObservationSha256 = $decodes['hevc_8bit'].Sha256
    PackagedHevcMain10NvdecStatus = $decodes['hevc_10bit'].Status
    LocalPackagedHevcMain10NvdecObservation = $decodes['hevc_10bit'].Path
    PackagedHevcMain10NvdecObservationSha256 = $decodes['hevc_10bit'].Sha256
    PackagedAv1NvdecStatus = $decodes['av1_8bit'].Status
    LocalPackagedAv1NvdecObservation = $decodes['av1_8bit'].Path
    PackagedAv1NvdecObservationSha256 = $decodes['av1_8bit'].Sha256
    PackagedAv1Main10NvdecStatus = if ($null -ne $av1Main10Input) { $decodes['av1_10bit'].Status } else { 'not_prepared' }
    LocalPackagedAv1Main10NvdecObservation = $decodes['av1_10bit'].Path
    PackagedAv1Main10NvdecObservationSha256 = $decodes['av1_10bit'].Sha256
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

The native window receipt can also include `ready_owner_job` for this
protected launch. It binds the owner spawned by the desktop to the initial
request and records two active processes during the ready-window check and
two total processes through Job closure. Process IDs stay in the private
launch root.

The command prints the status, local path and SHA-256 for the prepared
H.264 8-bit, HEVC Main 8-bit, HEVC Main 10, and AV1 Main 8-bit and 10-bit
observations. A passing first-frame observation requires the matching
component decode, identical CPU and CUDA reference pixels, the reviewed
device and the closed native process group.
A missing component pass reports `not_run`. Report files stay on your PC for
review. To share one, use the printed status, path and SHA-256 for that fixture.
The protected import takes the fixture and digest in one `nvdec_observation`
input. Keep the private GPU UUID on your PC.
[Import a completed hardware preflight](release-evidence.md#import-a-completed-hardware-preflight)
