[CmdletBinding()]
param(
    [Parameter(Mandatory)]
    [ValidateScript({ Test-Path -LiteralPath $_ -PathType Container })]
    [string] $Root,

    [string[]] $Extensions = @('.json', '.txt', '.csv'),
    [ValidateRange(1, 4096)]
    [int] $MaxFiles = 128
)

Set-StrictMode -Version Latest

function Get-ArtifactRecord {
    [CmdletBinding()]
    param(
        [Parameter(Mandatory, ValueFromPipeline)]
        [System.IO.FileInfo] $File,
        [Parameter(Mandatory)]
        [string] $Base
    )
    process {
        $relative = [System.IO.Path]::GetRelativePath($Base, $File.FullName)
        try {
            $hash = Get-FileHash -LiteralPath $File.FullName -Algorithm SHA256
            [pscustomobject][ordered]@{
                path = $relative.Replace('\', '/')
                size = $File.Length
                modified = $File.LastWriteTimeUtc.ToString('o')
                algorithm = $hash.Algorithm
                digest = $hash.Hash.ToLowerInvariant()
            }
        }
        catch {
            Write-Warning ('Skipping {0}: {1}' -f $relative, $_.Exception.Message)
        }
    }
}

function Test-ArtifactManifest {
    [CmdletBinding()]
    param(
        [Parameter(Mandatory)]
        [object[]] $Records,
        [Parameter(Mandatory)]
        [string] $Base
    )

    foreach ($record in $Records) {
        $path = Join-Path $Base $record.path
        $state = if (Test-Path -LiteralPath $path -PathType Leaf) {
            $digest = (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash
            if ($digest -eq $record.digest) { 'verified' } else { 'changed' }
        }
        else { 'missing' }

        [pscustomobject]@{
            Path = $record.path
            Status = $state
            Valid = $state -eq 'verified'
        }
    }
}

$base = (Resolve-Path -LiteralPath $Root).Path
$scanOptions = @{
    LiteralPath = $base
    File = $true
    Recurse = $true
    ErrorAction = 'Stop'
}

$files = Get-ChildItem @scanOptions |
    Where-Object { $_.Extension.ToLowerInvariant() -in $Extensions } |
    Sort-Object FullName |
    Select-Object -First $MaxFiles
$records = @($files | Get-ArtifactRecord -Base $base)
$manifest = [ordered]@{
    Version = 1
    Created = [datetime]::UtcNow.ToString('o')
    Description = 'Artifact manifest — 档案清单'
    Artifacts = $records
}
$manifest | ConvertTo-Json -Depth 6
Test-ArtifactManifest -Records $records -Base $base
