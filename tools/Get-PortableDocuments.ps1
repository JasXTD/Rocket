# Paths relative to the project root, shared by the packager and offline checks.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Get-Content -LiteralPath (Join-Path $PSScriptRoot 'portable-documents.list')
Get-ChildItem -LiteralPath (Join-Path $root 'docs/wiki') -File -Filter '*.md' |
    ForEach-Object { 'docs/wiki/' + $_.Name }
Get-ChildItem -LiteralPath (Join-Path $root 'docs/releases') -File -Filter '*.md' |
    Where-Object Name -Match '^\d+\.\d+\.\d+\.md$' | ForEach-Object { 'docs/releases/' + $_.Name }
