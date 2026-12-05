# GitHub owner setup in PowerShell

Sign into GitHub CLI as `KiaroSama` and paste this block into PowerShell 7.
It checks the owner and repository before it verifies or configures the
`owner-qualification` and `initial-release` environments and Dependabot.
The environment step preserves existing policies that need manual review.
The command reports current CodeQL language coverage and lists the provider
pages for the GitHub apps. To preview settings, omit `-Apply`. To open the
provider pages, add `-OpenApprovals` after `-Apply`.

```powershell
& {
    param([switch] $Apply, [switch] $OpenApprovals)

    $ErrorActionPreference = 'Stop'
    $PSNativeCommandUseErrorActionPreference = $false
    if ($PSVersionTable.PSVersion.Major -lt 7) { throw 'Use PowerShell 7 (pwsh).' }
    $gh = (Get-Command gh -CommandType Application -TotalCount 1).Source
    $slug = 'KiaroSama/Numera-Wiz'
    $repo = "repos/$slug"
    $settings = "https://github.com/$slug/settings"

    function Invoke-SetupApi {
        param([string] $Endpoint, [string] $Method = 'GET', [hashtable] $Body)

        $options = @('api', '--hostname', 'github.com', '--include', '--method', $Method,
                     '-H', 'Accept: application/vnd.github+json',
                     '-H', 'X-GitHub-Api-Version: 2026-03-10', $Endpoint)
        $response = if ($null -ne $Body) {
            $Body | ConvertTo-Json -Depth 6 -Compress | & $gh @options --input - 2>&1
        } else {
            & $gh @options 2>&1
        }
        $exitCode = $LASTEXITCODE
        $lines = @($response | Where-Object { $_ -is [string] })
        $status = [regex]::Match(($lines -join "`n"), '(?m)^HTTP/\S+ +(\d{3})\b')
        if (!$status.Success) { throw "GitHub CLI failed for $Method $Endpoint (exit $exitCode). Run gh auth status --hostname github.com." }
        $code = [int] $status.Groups[1].Value
        $data = $null
        if ($exitCode -eq 0 -and $code -in 200, 201) {
            $bodyStart = [array]::IndexOf($lines, '')
            if ($bodyStart -lt 0 -or $bodyStart -eq $lines.Count - 1) { throw "Missing JSON in the response for $Endpoint." }
            $data = ($lines[($bodyStart + 1)..($lines.Count - 1)] -join "`n") | ConvertFrom-Json -Depth 20 -NoEnumerate
        }
        if ($exitCode -ne 0 -and $code -lt 400) { throw "Incomplete GitHub CLI response for $Endpoint." }
        [pscustomobject] @{ Code = $code; Data = $data }
    }

    $who = Invoke-SetupApi 'user'
    $repository = Invoke-SetupApi $repo
    $owner = $who.Data
    if ($who.Code -ne 200 -or $repository.Code -ne 200 -or $owner.login -ine 'KiaroSama' -or
        $owner.id -lt 1 -or $repository.Data.full_name -ine $slug -or $repository.Data.owner.id -ne $owner.id -or
        $repository.Data.permissions.admin -ne $true -or $repository.Data.default_branch -cne 'main' -or
        $repository.Data.private -ne $false -or $repository.Data.archived -ne $false) {
        throw 'Sign in to GitHub CLI as KiaroSama with admin access to the public Numera-Wiz repository on main.'
    }

    function Set-OwnerReviewEnvironment {
        param([string] $Name)

        $endpoint = "$repo/environments/$Name"
        $current = Invoke-SetupApi $endpoint
        if ($current.Code -eq 404) {
            if (!$Apply) { Write-Output "$Name missing. -Apply creates it with the owner as reviewer."; return }
            # Confirm absence through enumeration before using the GitHub upsert endpoint.
            $list = Invoke-SetupApi "$repo/environments?per_page=100"
            if ($list.Code -ne 200 -or $list.Data.total_count -ne @($list.Data.environments).Count -or
                @($list.Data.environments | Where-Object { $_.name -ieq $Name }).Count -ne 0) {
                Write-Output "$Name absence could not be verified (HTTP $($list.Code)). Review it at $settings/environments."
                return
            }
            $current = Invoke-SetupApi $endpoint PUT @{
                prevent_self_review = $false
                reviewers = @(@{ type = 'User'; id = $owner.id })
                deployment_branch_policy = @{ protected_branches = $false; custom_branch_policies = $true }
            }
        }
        if ($current.Code -ne 200) { Write-Output "$Name could not be verified (HTTP $($current.Code)). Review it at $settings/environments."; return }

        $environment = $current.Data
        $reviews = @($environment.protection_rules | Where-Object { $_.type -ceq 'required_reviewers' })
        if ($environment.name -cne $Name -or $environment.deployment_branch_policy.custom_branch_policies -ne $true -or
            $environment.deployment_branch_policy.protected_branches -ne $false -or $reviews.Count -ne 1 -or
            $reviews[0].prevent_self_review -ne $false -or @($reviews[0].reviewers).Count -ne 1 -or
            $reviews[0].reviewers[0].type -cne 'User' -or $reviews[0].reviewers[0].reviewer.id -ne $owner.id) {
            Write-Output "$Name has existing settings that require owner review at $settings/environments."
            return
        }

        $branchEndpoint = "$endpoint/deployment-branch-policies"
        $branches = Invoke-SetupApi $branchEndpoint
        if ($Apply -and $branches.Code -eq 200 -and $branches.Data.total_count -eq 0 -and
            $null -ne $branches.Data.branch_policies -and @($branches.Data.branch_policies).Count -eq 0) {
            $created = Invoke-SetupApi $branchEndpoint POST @{ name = 'main'; type = 'branch' }
            $branches = Invoke-SetupApi $branchEndpoint
            if ($created.Code -ne 200 -and $created.Code -ne 201) {
                Write-Output "$Name main branch policy request returned HTTP $($created.Code)."
            }
        }
        if ($branches.Code -eq 200 -and $branches.Data.total_count -eq 1 -and
            @($branches.Data.branch_policies).Count -eq 1 -and $branches.Data.branch_policies[0].name -ceq 'main' -and
            $branches.Data.branch_policies[0].type -ceq 'branch') {
            Write-Output "$Name has the main-only branch policy and KiaroSama as its required reviewer."
        } else {
            Write-Output "$Name main-only branch policy could not be verified (HTTP $($branches.Code)). Review it at $settings/environments."
        }
    }

    Set-OwnerReviewEnvironment 'owner-qualification'
    Set-OwnerReviewEnvironment 'initial-release'

    $alertsEndpoint = "$repo/vulnerability-alerts"
    $alerts = Invoke-SetupApi $alertsEndpoint
    if ($Apply -and $alerts.Code -eq 404) {
        $request = Invoke-SetupApi $alertsEndpoint PUT
        if ($request.Code -eq 204) { $alerts = Invoke-SetupApi $alertsEndpoint }
        else { Write-Output "Dependabot alerts enable request returned HTTP $($request.Code)." }
    }
    if ($alerts.Code -eq 204) { Write-Output 'Dependabot vulnerability alerts are enabled.' }
    else { Write-Output "Dependabot alerts could not be verified (HTTP $($alerts.Code)). Check $settings/security_analysis." }

    $updatesEndpoint = "$repo/automated-security-fixes"
    $updates = Invoke-SetupApi $updatesEndpoint
    if ($Apply -and $alerts.Code -eq 204 -and
        ($updates.Code -eq 404 -or ($updates.Code -eq 200 -and
         $updates.Data.enabled -eq $false -and $updates.Data.paused -eq $false))) {
        $request = Invoke-SetupApi $updatesEndpoint PUT
        if ($request.Code -eq 204) { $updates = Invoke-SetupApi $updatesEndpoint }
        else { Write-Output "Dependabot security updates enable request returned HTTP $($request.Code)." }
    }
    if ($updates.Code -eq 200 -and $updates.Data.paused -eq $true) {
        Write-Output "Dependabot security updates are paused. Check $settings/security_analysis."
    } elseif ($updates.Code -eq 200 -and $updates.Data.enabled -eq $true -and $updates.Data.paused -eq $false) {
        Write-Output 'Dependabot security updates are enabled.'
    } else {
        Write-Output "Dependabot security updates could not be verified as enabled (HTTP $($updates.Code)). Check $settings/security_analysis."
    }

    $codeql = Invoke-SetupApi "$repo/code-scanning/default-setup"
    if ($codeql.Code -eq 200 -and $codeql.Data.state -ceq 'configured') {
        Write-Output "CodeQL default setup is configured. Languages: $($codeql.Data.languages -join ', ')."
        if ('rust' -notin @($codeql.Data.languages)) {
            Write-Output "Review Rust coverage at $settings/security_analysis."
        }
    } else {
        Write-Output "Review CodeQL default or advanced setup and Rust coverage at $settings/security_analysis (default setup HTTP $($codeql.Code))."
    }

    $approvals = [ordered] @{
        'GitHub security settings' = "$settings/security_analysis"
        'CodeRabbit GitHub App' = 'https://github.com/apps/coderabbitai/installations/new'
        'Socket GitHub App' = 'https://github.com/apps/socket-security/installations/new'
        'Semgrep GitHub connection' = 'https://docs.semgrep.dev/getting-started/quickstart-managed-scans'
    }
    foreach ($name in $approvals.Keys) {
        Write-Output "$name $($approvals[$name])"
        if ($OpenApprovals) { Start-Process $approvals[$name] }
    }
} -Apply
```

For CodeQL, open **Settings → Advanced Security → Code Security** and choose
**View CodeQL configuration → Edit** from the CodeQL analysis menu. In
**Languages**, select **Rust** when offered and keep every existing selection,
including **GitHub Actions**. Save the configuration, then confirm a completed
Rust analysis under **Security → Code scanning → Tool status**.
[Repository security settings](https://github.com/KiaroSama/Numera-Wiz/settings/security_analysis) · [Edit CodeQL default setup](https://docs.github.com/en/code-security/how-tos/find-and-fix-code-vulnerabilities/manage-your-configuration/edit-default-setup) · [Check CodeQL tool status](https://docs.github.com/en/code-security/how-tos/find-and-fix-code-vulnerabilities/manage-your-configuration/use-the-tools-status-page-for-code-scanning)

Create the environments before dispatching hardware preparation, evidence import,
or publication. These workflows check that the applicable environment requires
review from `KiaroSama` and allows exactly the `main` branch. Resolve any reported
environment mismatch in the repository settings before rerunning. The unpublished
`initial-release.yml` run with `publish=false` can still assemble the packages.
