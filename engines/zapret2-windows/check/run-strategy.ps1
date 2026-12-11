param(
    [Parameter(Mandatory = $true)][string]$WorkDir,
    [Parameter(Mandatory = $true)][string]$Binary,
    [Parameter(Mandatory = $true)][int]$TimeoutSeconds,
    [Parameter(Mandatory = $true)][string]$ServiceName
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$resultsPath = Join-Path $WorkDir 'results.tsv'
$utf8 = New-Object System.Text.UTF8Encoding($false)
Remove-Item -LiteralPath $resultsPath -ErrorAction SilentlyContinue

function Write-Result([string]$Line) {
    [System.IO.File]::AppendAllText($resultsPath, $Line + "`n", $utf8)
}

function Stop-Winws {
    Get-Process -Name 'winws', 'winws2' -ErrorAction SilentlyContinue |
        Stop-Process -Force -ErrorAction SilentlyContinue
}

function Quote-Arg([string]$Value) {
    if ($Value -match '[\s"]') {
        '"' + ($Value -replace '"', '\"') + '"'
    } else {
        $Value
    }
}

$probeScript = {
    param($Id, $Name, $Url, $TimeoutSeconds)

    $protocols = @(
        @{ Label = 'HTTP'; Args = @('--http1.1') },
        @{ Label = 'TLS1.2'; Args = @('--tlsv1.2', '--tls-max', '1.2') },
        @{ Label = 'TLS1.3'; Args = @('--tlsv1.3', '--tls-max', '1.3') }
    )
    $base = @(
        '-q', '--noproxy', '*', '-I', '-s', '-m', "$TimeoutSeconds",
        '--connect-timeout', ([Math]::Min(3, $TimeoutSeconds)),
        '-o', 'NUL', '-w', '%{http_code}', '--show-error'
    )

    foreach ($protocol in $protocols) {
        $stderr = ''
        $curlArgs = $base + $protocol.Args + @($Url)
        $output = & curl.exe @curlArgs 2>&1 | ForEach-Object {
            if ($_ -is [System.Management.Automation.ErrorRecord]) {
                $stderr = $stderr + $_.ToString() + ' '
            } else {
                $_
            }
        }
        $code = $LASTEXITCODE
        $state = 'ERROR'
        if ($stderr -match 'could not resolve host|certificate|self[- ]?signed') {
            $state = 'SSL'
        } elseif ($code -eq 35 -or $stderr -match 'does not support|not supported|unsupported|unrecognized option|unknown option|schannel') {
            $state = 'UNSUP'
        } elseif ($code -eq 0) {
            $state = 'OK'
        }
        "probe`t$Id`t$Name`t$($protocol.Label)`t$state"
    }
}

$service = Get-Service -Name $ServiceName -ErrorAction SilentlyContinue
$wasRunning = $false
if ($service) {
    $wasRunning = $service.Status -eq 'Running'
    if ($wasRunning) {
        Stop-Service -Name $ServiceName -Force -ErrorAction SilentlyContinue
    }
}
Stop-Winws

try {
    $targets = @()
    foreach ($line in Get-Content -LiteralPath (Join-Path $WorkDir 'targets.tsv') -Encoding UTF8) {
        $parts = $line -split "`t", 2
        if ($parts.Length -eq 2 -and $parts[1]) {
            $targets += , @($parts[0], $parts[1])
        }
    }

    foreach ($id in Get-Content -LiteralPath (Join-Path $WorkDir 'order.txt') -Encoding UTF8) {
        $id = $id.Trim()
        if (-not $id) {
            continue
        }

        $argsFile = Join-Path $WorkDir "$id.args"
        if (-not (Test-Path -LiteralPath $argsFile)) {
            Write-Result "failed`t$id`tmissing args file"
            continue
        }
        $argumentList = @(Get-Content -LiteralPath $argsFile -Encoding UTF8 | Where-Object { $_ -ne '' })
        if ($argumentList.Count -eq 0) {
            Write-Result "failed`t$id`tengine has no arguments"
            continue
        }
        $argumentLine = ($argumentList | ForEach-Object { Quote-Arg $_ }) -join ' '

        try {
            $process = Start-Process -FilePath $Binary -ArgumentList $argumentLine `
                -WorkingDirectory (Split-Path -Path $Binary -Parent) `
                -WindowStyle Hidden -PassThru
        } catch {
            Write-Result "failed`t$id`t$($_.Exception.Message)"
            continue
        }

        Start-Sleep -Seconds 2
        if ($process.HasExited) {
            Write-Result "failed`t$id`tengine exited"
            continue
        }

        if ($targets.Count -gt 0) {
            $parallel = [Math]::Max(1, [Math]::Min(8, $targets.Count))
            $pool = [runspacefactory]::CreateRunspacePool(1, $parallel)
            $pool.Open()
            $jobs = @()

            foreach ($target in $targets) {
                $powershell = [powershell]::Create()
                $powershell.RunspacePool = $pool
                $command = $powershell.AddScript($probeScript.ToString())
                [void]$command.AddArgument($id)
                [void]$command.AddArgument($target[0])
                [void]$command.AddArgument($target[1])
                [void]$command.AddArgument($TimeoutSeconds)
                $jobs += @{ PowerShell = $powershell; Handle = $powershell.BeginInvoke() }
            }

            foreach ($job in $jobs) {
                try {
                    foreach ($line in $job.PowerShell.EndInvoke($job.Handle)) {
                        Write-Result ([string]$line)
                    }
                } catch {
                    Write-Result "failed`t$id`tprobe error: $($_.Exception.Message)"
                }
                $job.PowerShell.Dispose()
            }

            $pool.Close()
            $pool.Dispose()
        }

        if (-not $process.HasExited) {
            Stop-Process -Id $process.Id -Force -ErrorAction SilentlyContinue
        }
        Stop-Winws
        Start-Sleep -Milliseconds 300
    }
} catch {
    $message = $_.Exception.Message.Replace("`t", ' ')
    Write-Result "failed`t*`t$message"
    exit 1
} finally {
    Stop-Winws
    Start-Sleep -Milliseconds 500
    if ($wasRunning) {
        Start-Service -Name $ServiceName -ErrorAction SilentlyContinue
    }
}
