#requires -Version 7.0
[CmdletBinding()]
param(
  [Parameter(Mandatory)] [string]$Tag,
  [Parameter(Mandatory)] [ValidateSet('windows-x64', 'windows-arm64')] [string]$Platform,
  [Parameter(Mandatory)] [string]$StageDir,
  [Parameter(Mandatory)] [string]$OutDir
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$InnoVersion = '6.7.4'
$InnoUrl = 'https://github.com/jrsoftware/issrc/releases/download/is-6_7_4/innosetup-6.7.4.exe'
$InnoSha256 = 'a549929319f9120716677c685535ca4671e4b937b5fdc87e2585f32d8eb30e8c'

$versionClean = $Tag.TrimStart('v')
$arch = if ($Platform -eq 'windows-arm64') { 'arm64' } else { 'x64' }
$null = New-Item -ItemType Directory -Force -Path $OutDir

function Find-Iscc {
  $cmd = Get-Command iscc.exe -ErrorAction SilentlyContinue
  if ($cmd) { return $cmd.Source }
  foreach ($candidate in @(
      (Join-Path $env:RUNNER_TEMP 'inno\ISCC.exe'),
      'C:\Program Files (x86)\Inno Setup 6\ISCC.exe',
      'C:\Program Files\Inno Setup 6\ISCC.exe'
    )) {
    if ($candidate -and (Test-Path -LiteralPath $candidate -PathType Leaf)) {
      return $candidate
    }
  }
  return $null
}

$iscc = Find-Iscc
if (-not $iscc) {
  $setupExe = Join-Path $env:RUNNER_TEMP "innosetup-$InnoVersion.exe"
  $innoDir = Join-Path $env:RUNNER_TEMP 'inno'
  Write-Output "Downloading pinned Inno Setup $InnoVersion..."
  Invoke-WebRequest -Uri $InnoUrl -OutFile $setupExe -UseBasicParsing
  $actualHash = (Get-FileHash -Algorithm SHA256 -LiteralPath $setupExe).Hash.ToLowerInvariant()
  if ($actualHash -ne $InnoSha256) {
    Remove-Item -LiteralPath $setupExe -Force -ErrorAction SilentlyContinue
    throw "Inno Setup SHA-256 mismatch: expected $InnoSha256, got $actualHash"
  }
  $proc = Start-Process -FilePath $setupExe -ArgumentList @('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', "/DIR=$innoDir") -Wait -PassThru
  Remove-Item -LiteralPath $setupExe -Force -ErrorAction SilentlyContinue
  if ($proc.ExitCode -ne 0) {
    throw "Inno Setup install exited with code $($proc.ExitCode)"
  }
  $iscc = Join-Path $innoDir 'ISCC.exe'
  if (-not (Test-Path -LiteralPath $iscc -PathType Leaf)) {
    throw "ISCC.exe not found after install at $iscc"
  }
}

$issPath = Resolve-Path -LiteralPath 'installer/windows/Numera-Wiz.iss'
$resolvedStage = (Resolve-Path -LiteralPath $StageDir).Path
$resolvedOut = (Resolve-Path -LiteralPath $OutDir).Path

Write-Output "Compiling Windows installer for $Platform ($versionClean)..."
& $iscc "/DMyVersion=$versionClean" "/DMyArch=$arch" "/DMyStageDir=$resolvedStage" "/DMyOutDir=$resolvedOut" $issPath.Path
if ($LASTEXITCODE -ne 0) {
  throw "ISCC failed with exit code $LASTEXITCODE"
}

$installerPath = Join-Path $resolvedOut "Numera-Wiz-$Tag-$Platform-setup.exe"
if (-not (Test-Path -LiteralPath $installerPath -PathType Leaf)) {
  throw "Expected installer output missing: $installerPath"
}

$pfx = Join-Path $env:RUNNER_TEMP 'signing.pfx'
if (Test-Path -LiteralPath $pfx -PathType Leaf) {
  $sdk = 'C:\Program Files (x86)\Windows Kits\10\bin'
  $sigArch = if ($env:PROCESSOR_ARCHITECTURE -eq 'ARM64') { 'arm64' } else { 'x64' }
  $signtool = Get-ChildItem -LiteralPath $sdk -Directory |
    Sort-Object Name -Descending |
    ForEach-Object { Join-Path $_.FullName "$sigArch\signtool.exe" } |
    Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } |
    Select-Object -First 1
  if (-not $signtool) { throw "Windows SDK signtool.exe ($sigArch) is missing." }

  $certThumb = $env:NUMERA_SIGNING_THUMBPRINT
  if (-not $certThumb) {
    $cert = Get-ChildItem -Path Cert:\CurrentUser\My | Sort-Object NotAfter -Descending | Select-Object -First 1
    if ($cert) { $certThumb = $cert.Thumbprint }
  }
  if (-not $certThumb) { throw 'No signing certificate found in CurrentUser\My for installer Authenticode signing.' }

  & $signtool sign /fd SHA256 /s My /sha1 $certThumb /tr http://timestamp.digicert.com /td SHA256 $installerPath *> $null
  if ($LASTEXITCODE -ne 0) {
    throw "Authenticode signing failed for $installerPath"
  }
  $sig = Get-AuthenticodeSignature -LiteralPath $installerPath
  if ($sig.Status -ne 'Valid') {
    throw "Authenticode verification failed for $($installerPath): $($sig.Status)"
  }
  Write-Output "Authenticode signed and verified: $installerPath"
} else {
  Write-Output "No signing.pfx found in RUNNER_TEMP; built unsigned installer: $installerPath"
}
