Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

enum EventSeverity {
    Debug
    Info
    Warning
    Critical
}

class ReportEvent {
    [datetime] $Timestamp
    [string] $Station
    [EventSeverity] $Level
    [string] $Message

    ReportEvent([datetime] $timestamp, [string] $station, [EventSeverity] $level, [string] $message) {
        $this.Timestamp = $timestamp
        $this.Station = $station
        $this.Level = $level
        $this.Message = $message
    }

    [string] Describe() {
        return ('{0:yyyy-MM-dd HH:mm:ss} [{1}] {2}: {3}' -f $this.Timestamp, $this.Level, $this.Station, $this.Message)
    }
}

function ConvertFrom-ReportLine {
    [CmdletBinding()]
    param(
        [Parameter(Mandatory, ValueFromPipeline)]
        [ValidateNotNullOrEmpty()]
        [string] $InputObject
    )
    process {
        $pattern = '^(?<timestamp>\S+)\s+(?<station>[\p{L}\p{N}_-]+)\s+(?<severity>\w+)\s+(?<message>.+)$'
        if ($InputObject -notmatch $pattern) {
            Write-Warning "Skipping malformed line: $InputObject"
            return
        }
        try {
            $time = [datetime]::Parse($Matches.timestamp)
            $level = [EventSeverity][System.Enum]::Parse([EventSeverity], $Matches.severity, $true)
            [ReportEvent]::new($time, $Matches.station, $level, $Matches.message)
        }
        catch {
            Write-Warning ('Unable to parse record: {0}' -f $_.Exception.Message)
        }
    }
}

function Get-ReportSummary {
    [CmdletBinding(DefaultParameterSetName = 'Data')]
    param(
        [Parameter(Mandatory, ParameterSetName='Path')]
        [ValidateScript({ Test-Path -LiteralPath $_ -PathType Leaf })]
        [string] $Path,

        [Parameter(Mandatory, ValueFromPipeline, ParameterSetName='Data')]
        [ReportEvent[]] $InputObject,

        [ValidateRange(1, 200)]
        [int] $Limit = 10
    )

    begin {
        $events = [System.Collections.Generic.List[ReportEvent]]::new()
    }
    process {
        switch ($PSCmdlet.ParameterSetName) {
            'Path' {
                foreach ($event in (Get-Content -LiteralPath $Path | ConvertFrom-ReportLine)) {
                    $events.Add($event)
                }
            }
            'Data' {
                foreach ($event in $InputObject) { $events.Add($event) }
            }
        }
    }
    end {
        $groups = $events | Group-Object Station
        foreach ($group in $groups | Sort-Object Count -Descending | Select-Object -First $Limit) {
            $latest = $group.Group | Sort-Object Timestamp -Descending | Select-Object -First 1
            $critical = @($group.Group | Where-Object Level -EQ Critical).Count
            [pscustomobject]@{
                Station = $group.Name
                Events = $group.Count
                Critical = $critical
                Latest = $latest.Timestamp
                Example = $latest.Describe()
            }
        }
    }
}

function Export-ReportText {
    [CmdletBinding(SupportsShouldProcess)]
    param(
        [Parameter(Mandatory)]
        [string] $Destination,
        [Parameter(Mandatory)]
        [object[]] $Summary
    )
    if ($PSCmdlet.ShouldProcess($Destination, 'Write event report')) {
        $header = @"
Fixture event report — Bericht
Created: $(Get-Date -Format 'yyyy-MM-ddTHH:mm:ssK')
"@
        $table = $Summary | Format-Table -AutoSize | Out-String
        Set-Content -LiteralPath $Destination -Value ($header + $table) -Encoding utf8
    }
}

$Sample = @'
2025-03-01T10:20:00Z north Info Initialization successful
2025-03-01T10:22:12Z south Warning Reading delayed
2025-03-01T10:24:00Z 北 Critical Link lost
malformed record
'@

$Sample -split '\r?\n' | ConvertFrom-ReportLine | Get-ReportSummary
