# Lekha installer for Windows 10 and 11. Installs for the current user, no administrator needed.
#
#   irm https://raw.githubusercontent.com/siraxuth/Lekha/main/install.ps1 | iex
#
# To remove:  $env:LEKHA_REMOVE=1; irm https://raw.githubusercontent.com/siraxuth/Lekha/main/install.ps1 | iex
# Notes and settings are never touched.
& {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

    $site = if ($env:LEKHA_SITE) { $env:LEKHA_SITE } else { 'https://github.com/siraxuth/Lekha/releases' }
    $dir = Join-Path $env:LOCALAPPDATA 'Programs\Lekha'
    $exe = Join-Path $dir 'lekha.exe'
    $link = Join-Path ([Environment]::GetFolderPath('Programs')) 'Lekha.lnk'

    if ($env:LEKHA_REMOVE) {
        if (Test-Path $link) { Remove-Item $link }
        foreach ($f in 'lekha.exe', 'lekha.old', 'lekha.new') {
            $p = Join-Path $dir $f
            if (Test-Path $p) { Remove-Item $p }
        }
        Write-Host 'Lekha is removed. Your notes are still where they were.'
        return
    }

    $files = if ($env:LEKHA_VERSION) { "$site/download/v$env:LEKHA_VERSION" } else { "$site/latest/download" }
    $name = 'lekha-windows-x86_64.exe'
    New-Item -ItemType Directory -Force $dir | Out-Null
    $new = Join-Path $dir 'lekha.new'
    $list = Join-Path $dir 'SHA256SUMS'
    try {
        Write-Host '==> Downloading Lekha'
        try { Invoke-WebRequest -UseBasicParsing "$files/SHA256SUMS" -OutFile $list }
        catch { throw 'No ready-made program could be found. Check the connection, or see the releases page.' }
        $line = Get-Content $list | Where-Object { $_ -match "^[0-9a-f]{64}  $([regex]::Escape($name))$" } | Select-Object -First 1
        if (-not $line) { throw 'This release has no program for Windows.' }
        Invoke-WebRequest -UseBasicParsing "$files/$name" -OutFile $new
        if ((Get-FileHash $new -Algorithm SHA256).Hash -ne $line.Substring(0, 64)) { throw 'The download is damaged; please try again.' }

        # A running program can be renamed but not overwritten.
        $old = Join-Path $dir 'lekha.old'
        if (Test-Path $old) { Remove-Item $old -ErrorAction SilentlyContinue }
        if (Test-Path $exe) { Move-Item $exe $old -Force }
        Move-Item $new $exe
    } finally {
        foreach ($f in $new, $list) { if (Test-Path $f) { Remove-Item $f } }
    }

    $s = (New-Object -ComObject WScript.Shell).CreateShortcut($link)
    $s.TargetPath = $exe
    $s.Description = 'Handwriting notebook'
    $s.Save()
    Write-Host '==> Lekha is installed. Open it from the Start menu.'
    if (-not $env:CI) { Start-Process $exe }
}
