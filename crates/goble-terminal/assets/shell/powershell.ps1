# Goble shell integration for PowerShell (Windows PowerShell 5.1 and pwsh 7+).
#
# The pane starts PowerShell with this file dot-sourced (`-NoExit -Command
# ". 'goble.ps1'"`). It reports shell state to the emulator over the DCS
# hex-JSON hook channel decoded by `crates/goble-terminal/src/hooks.rs`; the
# payloads below match that schema field for field.
#
# Every hook is written as the envelope
#
#     ESC P $ d <hex(JSON)> ESC \
#
# so arbitrary characters in a command line or path cannot be mistaken for a
# control sequence by the VT parser. Hooks write directly to the console output
# and produce no pipeline output, so the prompt text stays exactly the shell's
# own.
#
# The user's profile is loaded by PowerShell before this script runs; we do
# not pass `-NoProfile`, so the user's environment and aliases are preserved.
# The prompt function wraps the user's own prompt, and PSConsoleHostReadLine
# wraps PSReadLine's line reader when it is available.

if ($global:__GobleActive) {
    return
}

# ---------------------------------------------------------------------------
# Wire format
# ---------------------------------------------------------------------------

$global:__GobleDcsStart = ([string][char]27) + 'P$d'
$global:__GobleDcsEnd = ([string][char]27) + '\'

function global:__GobleEmit([string]$json) {
    try {
        $bytes = [System.Text.Encoding]::UTF8.GetBytes($json)
        $hex = ([System.BitConverter]::ToString($bytes) -replace '-', '').ToLowerInvariant()
        [Console]::Out.Write($global:__GobleDcsStart + $hex + $global:__GobleDcsEnd)
        [Console]::Out.Flush()
    } catch {
        # A hook must never break the user's shell.
    }
}

# Escape one value as a JSON string literal. Done per character so control
# bytes, backslashes, quotes and non-ASCII text all survive byte-exactly.
function global:__GobleQuote([string]$value) {
    if ($null -eq $value) {
        $value = ''
    }
    $sb = New-Object System.Text.StringBuilder
    [void]$sb.Append('"')
    foreach ($ch in $value.ToCharArray()) {
        $code = [int]$ch
        if ($code -eq 92) {
            [void]$sb.Append('\\')
        } elseif ($code -eq 34) {
            [void]$sb.Append('\"')
        } elseif ($code -eq 13) {
            [void]$sb.Append('\r')
        } elseif ($code -eq 10) {
            [void]$sb.Append('\n')
        } elseif ($code -eq 9) {
            [void]$sb.Append('\t')
        } elseif ($code -lt 32) {
            [void]$sb.Append('\u' + $code.ToString('x4'))
        } else {
            [void]$sb.Append($ch)
        }
    }
    [void]$sb.Append('"')
    return $sb.ToString()
}

function global:__GobleBool([bool]$value) {
    if ($value) {
        return 'true'
    }
    return 'false'
}

# ---------------------------------------------------------------------------
# Session state
# ---------------------------------------------------------------------------

if ($env:GOBLE_SESSION_ID) {
    $global:__GobleSessionId = [string]$env:GOBLE_SESSION_ID
} else {
    $global:__GobleSessionId = ([string]$PID) + '-' + [guid]::NewGuid().ToString('N').Substring(0, 8)
}

$global:__GobleHostName = ''
try {
    $global:__GobleHostName = [string][System.Net.Dns]::GetHostName()
} catch {
    try {
        $global:__GobleHostName = [string]$env:COMPUTERNAME
    } catch {
        $global:__GobleHostName = ''
    }
}

$global:__GobleBlockId = 0
$global:__GobleExecuting = $false
$global:__GobleHonorPs1 = $true
$global:__GobleActive = $true

function global:__GobleCurrentCwd {
    $cwd = ''
    try {
        $cwd = [string](Get-Location).ProviderPath
    } catch {
        $cwd = ''
    }
    if ([string]::IsNullOrEmpty($cwd)) {
        try {
            $cwd = [string](Get-Location).Path
        } catch {
            $cwd = ''
        }
    }
    if ($null -eq $cwd) {
        $cwd = ''
    }
    return $cwd
}

# ---------------------------------------------------------------------------
# Hook payloads
# ---------------------------------------------------------------------------

function global:__GobleEmitInitShell {
    $cwd = __GobleCurrentCwd
    $shellName = 'powershell'
    if ($PSVersionTable.PSEdition -eq 'Core') {
        $shellName = 'pwsh'
    }
    $payload = @(
        '{"hook":"InitShell","value":{"session_id":'
        (__GobleQuote $global:__GobleSessionId)
        ',"shell":'
        (__GobleQuote $shellName)
        ',"host":'
        (__GobleQuote $global:__GobleHostName)
        ',"cwd":'
        (__GobleQuote $cwd)
        ',"honor_ps1":'
        (__GobleBool $global:__GobleHonorPs1)
        '}}'
    ) -join ''
    __GobleEmit $payload
}

function global:__GobleEmitBootstrapped {
    __GobleEmit '{"hook":"Bootstrapped","value":{"version":"1"}}'
}

function global:__GobleEmitPreexec([string]$command) {
    $payload = @(
        '{"hook":"Preexec","value":{"command":'
        (__GobleQuote $command)
        '}}'
    ) -join ''
    __GobleEmit $payload
}

function global:__GobleEmitCommandFinished([int]$code) {
    $global:__GobleBlockId = $global:__GobleBlockId + 1
    $next = 'precmd-' + $global:__GobleSessionId + '-' + [string]$global:__GobleBlockId
    $payload = @(
        '{"hook":"CommandFinished","value":{"exit_code":'
        ([string]$code)
        ',"next_block_id":'
        (__GobleQuote $next)
        '}}'
    ) -join ''
    __GobleEmit $payload
}

function global:__GobleEmitPrecmd {
    $cwd = __GobleCurrentCwd
    $branch = ''
    try {
        $git = Get-Command git -ErrorAction SilentlyContinue
        if ($null -ne $git) {
            $branch = & git symbolic-ref --short HEAD 2>$null
            if ($LASTEXITCODE -ne 0 -or [string]::IsNullOrWhiteSpace([string]$branch)) {
                $branch = & git rev-parse --short HEAD 2>$null
            }
            if ($null -eq $branch) {
                $branch = ''
            }
            $branch = ([string]$branch).Trim()
        }
    } catch {
        $branch = ''
    }
    $venv = ''
    if ($env:VIRTUAL_ENV) {
        $venv = [string]$env:VIRTUAL_ENV
    }
    $conda = ''
    if ($env:CONDA_DEFAULT_ENV) {
        $conda = [string]$env:CONDA_DEFAULT_ENV
    }
    $payload = @(
        '{"hook":"Precmd","value":{"pwd":'
        (__GobleQuote $cwd)
        ',"git_branch":'
        (__GobleQuote $branch)
        ',"rprompt":"","session_id":'
        (__GobleQuote $global:__GobleSessionId)
        ',"virtual_env":'
        (__GobleQuote $venv)
        ',"conda_env":'
        (__GobleQuote $conda)
        ',"node_version":"","honor_ps1":'
        (__GobleBool $global:__GobleHonorPs1)
        '}}'
    ) -join ''
    __GobleEmit $payload
}

# ---------------------------------------------------------------------------
# Command lifecycle
# ---------------------------------------------------------------------------

$global:__GobleOriginalPrompt = $null
if (Get-Command prompt -ErrorAction SilentlyContinue) {
    $global:__GobleOriginalPrompt = $function:prompt
}

function global:prompt {
    # Read the previous command's status before any helper below can change it.
    $gobleSuccess = $?
    $gobleLastExit = $global:LASTEXITCODE
    $gobleCode = 0
    if (-not $gobleSuccess) {
        # A native command failure carries its exit code in $LASTEXITCODE; a
        # cmdlet or command-not-found error leaves it unset or stale (often 0),
        # so only a non-zero value is trusted and everything else is status 1.
        if ($null -ne $gobleLastExit -and [int]$gobleLastExit -ne 0) {
            $gobleCode = [int]$gobleLastExit
        } else {
            $gobleCode = 1
        }
    }
    if ($global:__GobleExecuting) {
        $global:__GobleExecuting = $false
        __GobleEmitCommandFinished $gobleCode
    }
    __GobleEmitPrecmd
    # Hook helpers and git can change the automatic variables; restore the
    # exit code the user's next `$LASTEXITCODE` query expects.
    if ($null -ne $gobleLastExit) {
        $global:LASTEXITCODE = $gobleLastExit
    }
    if ($null -ne $global:__GobleOriginalPrompt) {
        $result = & $global:__GobleOriginalPrompt
        return $result
    }
    return 'PS ' + (__GobleCurrentCwd) + '> '
}

# Capture the command line just before PowerShell executes it. PSReadLine
# provides PSConsoleHostReadLine; importing it when it is not loaded yet keeps
# line editing (including bracketed paste) intact.
$global:__GobleOriginalReadLine = $null
if (Get-Command PSConsoleHostReadLine -ErrorAction SilentlyContinue) {
    $global:__GobleOriginalReadLine = $function:PSConsoleHostReadLine
} else {
    try {
        Import-Module PSReadLine -ErrorAction SilentlyContinue | Out-Null
    } catch {
    }
    if (Get-Command PSConsoleHostReadLine -ErrorAction SilentlyContinue) {
        $global:__GobleOriginalReadLine = $function:PSConsoleHostReadLine
    }
}

function global:PSConsoleHostReadLine {
    $line = $null
    if ($null -ne $global:__GobleOriginalReadLine) {
        $line = & $global:__GobleOriginalReadLine
    } else {
        $line = $host.UI.ReadLine()
    }
    if ($null -ne $line) {
        $text = [string]$line
        # Continuation lines of one multi-line command arrive through the same
        # reader; only the first non-empty line starts the block.
        if (-not [string]::IsNullOrWhiteSpace($text) -and -not $global:__GobleExecuting) {
            $global:__GobleExecuting = $true
            __GobleEmitPreexec $text
        }
    }
    return $line
}

# ---------------------------------------------------------------------------
# Bootstrap
# ---------------------------------------------------------------------------

__GobleEmitInitShell
__GobleEmitBootstrapped
__GobleEmitPrecmd
