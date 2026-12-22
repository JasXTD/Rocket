# Exercise the actual portable files without building a release or executing any examples.
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression.FileSystem
$tools = Split-Path -Parent $PSScriptRoot
$root = Split-Path -Parent $tools
$check = Join-Path $tools 'Test-PortableDocumentLinks.ps1'
$documents = @(& (Join-Path $tools 'Get-PortableDocuments.ps1'))
$archive = [IO.Path]::GetTempFileName()
try {
    $zip = [IO.Compression.ZipFile]::Open($archive, [IO.Compression.ZipArchiveMode]::Update)
    try {
        foreach ($file in $documents) {
            [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, (Join-Path $root $file), $file)
        }
    } finally { $zip.Dispose() }
    & $check -Archive $archive

    # A newly shipped page may have no incoming links. Its own links still matter.
    $zip = [IO.Compression.ZipFile]::Open($archive, [IO.Compression.ZipArchiveMode]::Update)
    try {
        $zip.GetEntry('CODE_OF_CONDUCT.md').Delete()
        $writer = [IO.StreamWriter]::new($zip.CreateEntry('docs/wiki/test-page.md').Open())
        try { $writer.Write('[missing](../missing.md#heading)') } finally { $writer.Dispose() }
    } finally { $zip.Dispose() }
    try {
        & $check -Archive $archive
        throw 'Broken documentation links were accepted.'
    } catch {
        if (-not $_.Exception.Message.Contains('CONTRIBUTING.md -> CODE_OF_CONDUCT.md') -or
            -not $_.Exception.Message.Contains('docs/wiki/test-page.md -> ../missing.md')) { throw }
    }
    Write-Output "Checked $($documents.Count) packaged files and verified both broken links were rejected."
} finally {
    Remove-Item -LiteralPath $archive -Force
}
