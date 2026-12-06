# Start Claude Code with local HTTP

Use PowerShell 7.4 or later from the extracted Numera Wiz package. Set
`$claude` to the absolute path to your installed native Claude Code
executable. Set `$project` to an existing absolute project directory and
`$token` to the owner-issued token file from [agent setup](README.md#claude-code-over-local-http).
Keep the scoped listener running on 127.0.0.1:1578.

Paste the whole block into PowerShell.

<!-- BEGIN_NUMERA_CLAUDE_LAUNCH -->
```powershell
& {
    param(
        [Parameter(Mandatory)] [string] $Claude,
        [Parameter(Mandatory)] [string] $TokenFile,
        [string] $Project,
        [string] $Config
    )

    if ($PSVersionTable.PSVersion -lt [version] '7.4') {
        throw 'Use PowerShell 7.4 or later.'
    }
    Set-StrictMode -Version Latest
    $ErrorActionPreference = 'Stop'

    function Write-LaunchStatus([string] $Level, [string] $Message) {
        $now = [DateTime]::UtcNow.ToString('yyyy-MM-dd HH:mm:ss')
        [Console]::Error.WriteLine("[$now UTC] [$Level] [Numera Wiz] $Message")
    }

    function Assert-PrivateToken([IO.FileSystemInfo] $Item) {
        if ($Item.Attributes.HasFlag([IO.FileAttributes]::ReparsePoint)) {
            throw 'Use the original protected Numera Wiz token file and directory.'
        }
        if ($IsWindows) {
            $sid = [Security.Principal.WindowsIdentity]::GetCurrent().User
            $acl = Get-Acl -LiteralPath $Item.FullName
            $allowed = @($acl.GetAccessRules($true, $true, [Security.Principal.SecurityIdentifier]) |
                Where-Object AccessControlType -EQ ([Security.AccessControl.AccessControlType]::Allow))
            if ($allowed.Count -eq 0 -or @($allowed | Where-Object IdentityReference -NE $sid).Count -ne 0) {
                throw 'Numera Wiz token file and directory must grant access only to the current user.'
            }
        } else {
            $mode = if ($Item -is [IO.DirectoryInfo]) { '^d[rwx-]{3}------$' } else { '^-[rwx-]{3}------$' }
            if ($Item.UnixMode -cnotmatch $mode) {
                throw 'Use a regular Numera Wiz token file in its user-only directory.'
            }
        }
    }

    $buffer = [byte[]]::new(256)
    $variable = 'NUMERA_WIZ_MCP_TOKEN'
    $process = $null
    $start = [Diagnostics.ProcessStartInfo]::new()
    try {
        if (-not [IO.Path]::IsPathFullyQualified($Claude) -or -not [IO.File]::Exists($Claude) -or
            -not [IO.Path]::IsPathFullyQualified($Project) -or -not [IO.Directory]::Exists($Project)) {
            throw 'Use an absolute Claude executable and an existing project directory.'
        }
        if (-not [IO.Path]::IsPathFullyQualified($TokenFile) -or -not [IO.File]::Exists($TokenFile)) {
            throw 'Numera Wiz token file is missing. Export a scoped token from the owner first.'
        }
        $item = Get-Item -LiteralPath $TokenFile -Force
        Assert-PrivateToken (Get-Item -LiteralPath $item.DirectoryName -Force)
        Assert-PrivateToken $item

        $configFile = [IO.File]::OpenRead($Config)
        try {
            if ($configFile.Length -lt 1 -or $configFile.Length -gt 4096) {
                throw 'The packaged Claude Code HTTP configuration is outside its byte bound.'
            }
            $configBytes = [byte[]]::new([int] $configFile.Length)
            $configFile.ReadExactly($configBytes)
            if ($configFile.ReadByte() -ne -1 -or
                [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($configBytes)) -cne '19EC599E6C136B02EFB65D8BC24691706166C8120698EAAA592DEBB7B485B3FE') {
                throw 'The packaged Claude Code HTTP configuration does not match the bundled loopback template.'
            }
            $document = [Text.Encoding]::UTF8.GetString($configBytes)
        } finally {
            $configFile.Dispose()
        }

        $stream = [IO.File]::Open($TokenFile, [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]::Read)
        try {
            $size = $stream.Length
            if ($size -lt 1 -or $size -gt $buffer.Length) {
                throw 'Numera Wiz token file is empty or exceeds the credential size limit.'
            }
            $stream.ReadExactly($buffer, 0, [int] $size)
            if ($stream.ReadByte() -ne -1) {
                throw 'Numera Wiz token file changed while being read.'
            }
        } finally {
            $stream.Dispose()
        }
        $bearer = [Text.Encoding]::ASCII.GetString($buffer, 0, [int] $size)
        if ($bearer -cnotmatch '\A[A-Za-z0-9._~+/\-]+={0,2}\z') {
            throw 'Numera Wiz token file contains an invalid bearer value.'
        }

        $start.FileName = $Claude
        $start.WorkingDirectory = $Project
        $start.UseShellExecute = $false
        $start.ArgumentList.Add('--strict-mcp-config')
        $start.ArgumentList.Add('--mcp-config')
        $start.ArgumentList.Add($document)
        foreach ($proxyVariable in @('NO_PROXY', 'no_proxy')) {
            $start.Environment[$proxyVariable] = "$($start.Environment[$proxyVariable]),127.0.0.1"
        }
        $start.Environment[$variable] = $bearer
        Write-LaunchStatus 'INFO' 'Starting Claude Code with the scoped local Numera Wiz configuration.'
        $process = [Diagnostics.Process]::Start($start)
    } catch {
        Write-LaunchStatus 'ERROR' $_.Exception.Message
        throw 'Claude Code did not start.'
    } finally {
        [void] $start.Environment.Remove($variable)
        [Array]::Clear($buffer)
        Remove-Variable bearer -ErrorAction SilentlyContinue
    }
    try {
        $process.WaitForExit()
        if ($process.ExitCode -eq 0) {
            Write-LaunchStatus 'INFO' 'Claude Code exited.'
        } else {
            Write-LaunchStatus 'WARNING' "Claude Code exited with status $($process.ExitCode)."
        }
        if ($process.ExitCode -ne 0) { throw 'Claude Code did not complete normally.' }
    } finally {
        $process.Dispose()
    }
} $claude $token $project (Join-Path $PWD 'integrations/claude-http/mcp.json')
```
<!-- END_NUMERA_CLAUDE_LAUNCH -->

The command uses the packaged loopback configuration for this Claude Code
session. It leaves Claude Code settings and other MCP connections on disk as
they were. Status and errors appear on stderr with UTC timestamps. After
launching, open `/mcp` and confirm `numera-wiz-http` connected before using it.
