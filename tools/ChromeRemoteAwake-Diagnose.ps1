function Invoke-ChromeRemoteAwakeDiagnostic {
    [CmdletBinding()]
    param(
        [ValidateRange(1, 1800)]
        [int]$Seconds = 180,

        [ValidateRange(1, 30)]
        [int]$IntervalSeconds = 2,

        [switch]$IncludeNetworkCounts
    )

    $provider = 'chromoting'
    $eventKinds = @{
        1 = 'ClientAuthenticated'
        2 = 'ClientDisconnected'
        3 = 'AccessDenied'
        4 = 'RouteChanged'
        5 = 'HostStarted'
    }

    # Start at the end of Application so old sessions cannot appear as new ones.
    $anchor = Get-WinEvent -LogName Application -MaxEvents 1 -ErrorAction Stop
    $cursor = [long]$anchor.RecordId
    $anchor.Dispose()
    $watch = [Diagnostics.Stopwatch]::StartNew()
    $previous = ''
    $nextHeartbeat = 0
    Write-Output ("Start {0:o} duration={1}s provider={2}" -f (Get-Date), $Seconds, $provider)

    while ($true) {
        $xpath = "*[System[Provider[@Name='$provider'] and (EventID=1 or EventID=2 or EventID=3 or EventID=4 or EventID=5) and EventRecordID > $cursor]]"
        try {
            $events = @(Get-WinEvent -LogName Application -FilterXPath $xpath -Oldest -ErrorAction Stop)
        } catch {
            if ($_.FullyQualifiedErrorId -notlike 'NoMatchingEventsFound,*') {
                throw 'Cannot read the Chrome Remote Desktop event metadata.'
            }
            $events = @()
        }

        foreach ($event in $events) {
            Write-Output ("{0:o} event={1} kind={2} record={3}" -f $event.TimeCreated, $event.Id, $eventKinds[[int]$event.Id], $event.RecordId)
            $cursor = [long]$event.RecordId
            $event.Dispose()
        }

        try {
            $service = (Get-Service -Name $provider -ErrorAction Stop).Status.ToString()
        } catch {
            if ($_.FullyQualifiedErrorId -like 'NoServiceFoundForGivenName,*') { $service = 'Missing' } else { $service = 'Unknown' }
        }
        $processQuery = "Name='remoting_host.exe' OR Name='remoting_network.exe' OR Name='remoting_desktop.exe' OR Name='remoting_peer_connection.exe'"
        try {
            $processes = @(Get-CimInstance -ClassName Win32_Process -Filter $processQuery -Property Name,ProcessId,ParentProcessId,SessionId -ErrorAction Stop | Sort-Object ProcessId)
        } catch {
            $processes = $null
        }

        $processSummary = 'none'
        if ($null -eq $processes) {
            $processSummary = 'unavailable'
        } elseif ($processes.Count -gt 0) {
            $processSummary = (@(foreach ($process in $processes) {
                $procId = [uint32]$process.ProcessId
                $label = "{0}[pid={1},ppid={2},session={3}]" -f $process.Name, $procId, $process.ParentProcessId, $process.SessionId
                if ($IncludeNetworkCounts) {
                    try {
                        $tcp = @(Get-CimInstance -Namespace root/StandardCimv2 -ClassName MSFT_NetTCPConnection -Filter "OwningProcess=$procId" -Property State -ErrorAction Stop)
                        $udp = @(Get-CimInstance -Namespace root/StandardCimv2 -ClassName MSFT_NetUDPEndpoint -Filter "OwningProcess=$procId" -Property OwningProcess -ErrorAction Stop)
                        $established = @($tcp | Where-Object State -eq 5).Count
                        $label += "(TcpTotal=$($tcp.Count),TcpEstablished=$established,UdpBound=$($udp.Count))"
                    } catch {
                        $label += '(socketCounts=unavailable)'
                    }
                }
                $label
            }) -join ' ')
        }
        $summary = "service=$service processes=$processSummary"
        if ($summary -ne $previous -or $watch.Elapsed.TotalSeconds -ge $nextHeartbeat -or $events.Count -gt 0) {
            Write-Output ("{0:o} {1}" -f (Get-Date), $summary)
            $previous = $summary
            $nextHeartbeat = $watch.Elapsed.TotalSeconds + 10
        }
        $remaining = $Seconds - $watch.Elapsed.TotalSeconds
        if ($remaining -le 0) { break }
        Start-Sleep -Milliseconds ([int][Math]::Ceiling(1000 * [Math]::Min($remaining, $IntervalSeconds)))
    }

    Write-Output ("End {0:o}" -f (Get-Date))
}
