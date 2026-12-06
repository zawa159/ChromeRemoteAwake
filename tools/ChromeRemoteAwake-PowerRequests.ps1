param(
    [Parameter(Mandatory)]
    [ValidateSet('Present', 'Absent')]
    [string]$Expected
)

$previousPreference = $ErrorActionPreference
try {
    $ErrorActionPreference = 'Continue'
    $lines = @(powercfg.exe /requests 2>$null)
    $powercfgExit = $LASTEXITCODE
} finally {
    $ErrorActionPreference = $previousPreference
}
if ($powercfgExit -ne 0) {
    throw "powercfg /requests failed (exit $powercfgExit). Run this read-only check in an administrator PowerShell."
}

$section = ''
$sections = @{}
$system = 0
$other = 0
foreach ($line in $lines) {
    if ($line -match '^\s*(DISPLAY|SYSTEM|AWAYMODE|EXECUTION|PERFBOOST|ACTIVELOCKSCREEN):\s*$') {
        $section = $Matches[1].ToUpperInvariant()
        $sections[$section] = $true
    } elseif ($line -match '^\s*\[[^\]]+\].*[\\/]chrome-remote-awake\.exe\s*$') {
        if ($section -eq 'SYSTEM') { $system++ } else { $other++ }
        Write-Output "$section $($line.Trim())"
    }
}

if (!$sections.ContainsKey('SYSTEM') -or !$sections.ContainsKey('DISPLAY')) {
    throw 'powercfg output did not contain the required SYSTEM and DISPLAY sections.'
}
Write-Output "ChromeRemoteAwake SYSTEM=$system Other=$other"
if ($other -ne 0 -or ($Expected -eq 'Present' -and $system -ne 1) -or ($Expected -eq 'Absent' -and $system -ne 0)) {
    throw "ChromeRemoteAwake power requests did not match $Expected."
}
