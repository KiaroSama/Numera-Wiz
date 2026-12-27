#requires -Version 7.0
[CmdletBinding()]
param(
  [Parameter(Mandatory)] [string]$Tag,
  [Parameter(Mandatory)] [ValidateSet('windows-x64', 'windows-arm64')] [string]$Platform,
  [Parameter(Mandatory)] [string]$BinDir,
  [Parameter(Mandatory)] [string]$OutDir
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$WixVersion = '5.0.2'
$versionClean = $Tag.TrimStart('v')
if ($versionClean -notmatch '^\d+\.\d+\.\d+$') {
  throw "Expected semantic version tag vX.Y.Z, got: $Tag"
}
$arch = if ($Platform -eq 'windows-arm64') { 'arm64' } else { 'x64' }
$repoRoot = (Resolve-Path -LiteralPath '.').Path
$resolvedBin = (Resolve-Path -LiteralPath $BinDir).Path
$null = New-Item -ItemType Directory -Force -Path $OutDir
$resolvedOut = (Resolve-Path -LiteralPath $OutDir).Path

# Deterministic RFC-4122-shaped ProductCode GUID per Tag + Platform so uninstall-product.txt matches exactly.
$sha = [System.Security.Cryptography.SHA256]::HashData([Text.Encoding]::UTF8.GetBytes("Numera-Wiz|$Tag|$Platform"))
$hex = -join ($sha[0..15] | ForEach-Object { $_.ToString('X2') })
$productCode = '{' + "$($hex.Substring(0,8))-$($hex.Substring(8,4))-4$($hex.Substring(13,3))-A$($hex.Substring(17,3))-$($hex.Substring(20,12))" + '}'

$stage = Join-Path $env:RUNNER_TEMP "msi-stage-$Platform"
if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Recurse -Force }
$null = New-Item -ItemType Directory -Force -Path $stage

foreach ($name in @('Numera Wiz.exe', 'Numera-Wiz-cli.exe', 'Uninstall.exe')) {
  $src = Join-Path $resolvedBin $name
  if (-not (Test-Path -LiteralPath $src -PathType Leaf)) {
    throw "Required signed binary missing for MSI packaging: $src"
  }
  Copy-Item -LiteralPath $src -Destination (Join-Path $stage $name) -Force
}
[IO.File]::WriteAllText((Join-Path $stage 'uninstall-product.txt'), $productCode, [Text.UTF8Encoding]::new($false))

$env:DOTNET_ROLL_FORWARD = 'Major'
$wixDir = Join-Path $env:RUNNER_TEMP 'wix-cli'
$wixExe = Join-Path $wixDir 'wix.exe'
if (-not (Test-Path -LiteralPath $wixExe -PathType Leaf)) {
  $null = New-Item -ItemType Directory -Force -Path $wixDir
  Write-Output "Installing WiX Toolset CLI $WixVersion..."
  & dotnet tool install --tool-path $wixDir wix --version $WixVersion
  if ($LASTEXITCODE -ne 0) { throw "dotnet tool install wix failed with exit code $LASTEXITCODE" }
}
& $wixExe extension add "WixToolset.UI.wixext/$WixVersion"
if ($LASTEXITCODE -ne 0) {
  Write-Output 'WixToolset.UI.wixext already present or extension add returned non-zero; checking cache...'
}

$wxsPath = Join-Path $repoRoot 'installer\windows\Numera-Wiz.wxs'
$msiPath = Join-Path $resolvedOut "Numera-Wiz-$Tag-$Platform.msi"
if (Test-Path -LiteralPath $msiPath) { Remove-Item -LiteralPath $msiPath -Force }

Write-Output "Building WiX MSI for $Platform ($versionClean, ProductCode $productCode)..."
& $wixExe build `
  -arch $arch `
  -ext WixToolset.UI.wixext `
  -d "Version=$versionClean" `
  -d "Arch=$arch" `
  -d "ProductCode=$productCode" `
  -d "StageDir=$stage" `
  -d "RepoRoot=$repoRoot" `
  -o $msiPath `
  $wxsPath
if ($LASTEXITCODE -ne 0 -or -not (Test-Path -LiteralPath $msiPath -PathType Leaf)) {
  throw "WiX MSI build failed with exit code $LASTEXITCODE"
}

$pfx = Join-Path $env:RUNNER_TEMP 'signing.pfx'
if (Test-Path -LiteralPath $pfx -PathType Leaf) {
  $sdk = 'C:\Program Files (x86)\Windows Kits\10\bin'
  $sigArch = if ($env:PROCESSOR_ARCHITECTURE -eq 'ARM64') { 'arm64' } else { 'x64' }
  $signtool = Get-ChildItem -LiteralPath $sdk -Directory |
    Where-Object { $_.Name -match '^\d+\.\d+\.\d+\.\d+$' } |
    Sort-Object { [version]$_.Name } -Descending |
    ForEach-Object { Join-Path $_.FullName "$sigArch\signtool.exe" } |
    Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } |
    Select-Object -First 1
  if (-not $signtool) { throw "Windows SDK signtool.exe ($sigArch) is missing." }

  $password = $env:NUMERA_SIGNING_PASSWORD
  Remove-Item Env:NUMERA_SIGNING_PASSWORD -ErrorAction SilentlyContinue
  if (-not $password) { throw 'Missing NUMERA_SIGNING_PASSWORD for MSI Authenticode signing.' }
  $securePassword = [System.Security.SecureString]::new()
  foreach ($ch in $password.ToCharArray()) {
    $securePassword.AppendChar($ch)
  }
  $securePassword.MakeReadOnly()
  $password = $null
  $cert = $null
  try {
    $cert = Import-PfxCertificate -FilePath $pfx -CertStoreLocation 'Cert:\CurrentUser\My' -Password $securePassword | Select-Object -First 1
  } finally {
    $securePassword.Dispose()
  }
  try {
    if (Test-Path -LiteralPath 'docs/signing/publisher.json' -PathType Leaf) {
      $publisher = Get-Content -LiteralPath 'docs/signing/publisher.json' -Raw -Encoding utf8 | ConvertFrom-Json
      if ($cert.Thumbprint -ne $publisher.certificate_thumbprint) {
        throw 'Signing PFX does not match pinned docs/signing/publisher.json thumbprint.'
      }
    }
    & $signtool sign /fd SHA256 /d 'Numera Wiz' /s My /sha1 $cert.Thumbprint /tr http://timestamp.digicert.com /td SHA256 $msiPath *> $null
    if ($LASTEXITCODE -ne 0) {
      throw "Authenticode signing or timestamping failed for $msiPath"
    }
    $untrustedRoot = [ComponentModel.Win32Exception]::new([int]0x800B0109).Message
    $sig = Get-AuthenticodeSignature -LiteralPath $msiPath
    $valid = $sig.Status -eq 'Valid' -or ($sig.Status -eq 'UnknownError' -and $sig.StatusMessage -ceq $untrustedRoot)
    if (-not $valid -or $sig.SignerCertificate.Thumbprint -ne $cert.Thumbprint -or -not $sig.TimeStamperCertificate) {
      throw "Authenticode verification failed for $($msiPath) ($($sig.Status)): $($sig.StatusMessage)"
    }
    Write-Output "Authenticode signed and verified: $msiPath ($($sig.Status))"
  } finally {
    if ($cert) {
      Remove-Item -LiteralPath "Cert:\CurrentUser\My\$($cert.Thumbprint)" -Force -ErrorAction SilentlyContinue
    }
  }
} else {
  Write-Output "No signing.pfx found in RUNNER_TEMP; built unsigned MSI: $msiPath"
}
