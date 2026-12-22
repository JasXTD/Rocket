# Check Rocket's documentation as a reader receives it in the ZIP.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Archive)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression.FileSystem
$zip = [IO.Compression.ZipFile]::OpenRead((Resolve-Path -LiteralPath $Archive).ProviderPath)
try {
    $missing = [Collections.Generic.List[string]]::new()
    foreach ($name in 'README.md', 'SECURITY.md', 'PRIVACY.md', 'docs/Windows-installer.md', 'docs/Windows-MSIX.md') {
        if (-not $zip.GetEntry($name)) { $missing.Add($name) }
    }
    # The pinned Git distribution has its own upstream documentation. Rocket's
    # provenance notes live under runtime/ and are checked with all other pages.
    foreach ($entry in $zip.Entries) {
        $name = $entry.FullName
        if ($name -notlike '*.md' -or $name -like 'git/*') { continue }
        $base = [Uri]::new("file:///$name")
        $reader = [IO.StreamReader]::new($entry.Open())
        try { $markdown = $reader.ReadToEnd() } finally { $reader.Dispose() }
        foreach ($match in [regex]::Matches($markdown, '\]\((?<target><[^>]+>|[^\s)]+)')) {
            $target = $match.Groups['target'].Value.Trim('<', '>')
            if ($target -match '^(?:[a-z][a-z0-9+.-]*:|//)') { continue }
            $target = ($target -split '[?#]', 2)[0]
            if (-not $target) { continue }
            $relative = [Uri]::UnescapeDataString([Uri]::new($base, $target).AbsolutePath.TrimStart('/'))
            if ($zip.GetEntry($relative)) { continue }
            # The update archive stores files only, without directory entries.
            if ($relative.EndsWith('/') -and ($zip.Entries | Where-Object {
                $_.FullName.StartsWith($relative, [StringComparison]::Ordinal)
            } | Select-Object -First 1)) { continue }
            $missing.Add("$name -> $target")
        }
    }
    if ($missing.Count) { throw ("Missing linked files in portable ZIP: " + (($missing | Sort-Object -Unique) -join ', ')) }
} finally { $zip.Dispose() }
Write-Output 'Portable ZIP documentation links verified.'
