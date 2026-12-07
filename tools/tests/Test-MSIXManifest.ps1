# Check the rendered package manifest without running a compiler or payload.
param([string]$ScriptPath = (Join-Path $PSScriptRoot '../Package-MSIX.ps1'))
$ErrorActionPreference = 'Stop'
$tokens = $null
$errors = $null
$ast = [Management.Automation.Language.Parser]::ParseFile($scriptPath, [ref]$tokens, [ref]$errors)
if ($errors.Count) { throw 'Package script contains parse errors.' }
$assignment = $ast.Find({ param($node)
    $node -is [Management.Automation.Language.AssignmentStatementAst] -and
    $node.Left.Extent.Text -ceq '$manifest'
}, $true)
if (-not $assignment) { throw 'Package manifest generation is missing.' }
function Xml([string]$value) { [Security.SecurityElement]::Escape($value) }
$IdentityName = 'TwinCatz.GitRocket'
$Publisher = 'CN=3C1B7D92-578D-491F-BAF8-AED91B184402'
$PackageVersion = '1.92.9.0'
$PublisherDisplayName = 'TwinCatz'
$display = 'GitRocket'
$testApplication = ''
. ([scriptblock]::Create($assignment.Extent.Text))
[xml]$document = $manifest
$capabilities = @($document.SelectNodes('//*[local-name()="Capabilities"]/*'))
if ($capabilities.Count -ne 1 -or $capabilities[0].Name -cne 'runFullTrust') {
    throw 'Store package must declare only runFullTrust.'
}
if ($document.SelectNodes('//*[local-name()="FileSystemWriteVirtualization" or local-name()="RegistryWriteVirtualization"]').Count) {
    throw 'Store package must use normal Windows write redirection.'
}
if ($document.Package.Identity.Name -cne $IdentityName -or
    $document.Package.Identity.Publisher -cne $Publisher -or
    $document.Package.Identity.Version -cne $PackageVersion -or
    $document.Package.Applications.Application.EntryPoint -cne 'Windows.FullTrustApplication') {
    throw 'Desktop Store identity or activation changed.'
}
'PASS Store manifest retains desktop activation and uses only runFullTrust with normal write redirection.'
