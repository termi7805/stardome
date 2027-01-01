# Installs or updates Stardome on Windows, only for you and without administrator permissions:
#
#   irm https://raw.githubusercontent.com/termi7805/stardome/main/install.ps1 | iex
#
# It downloads the executable from the releases of GitHub, checks its SHA-256, puts it in
# %LOCALAPPDATA%\Programs\Stardome and adds that folder to your Path. $env:STARDOME_VERSION chooses a
# version, such as 0.1.0-rc.1. Without it, the latest one or, if there is none yet, the newest test
# version.

& {
    $ErrorActionPreference = "Stop"
    $ProgressPreference = "SilentlyContinue"
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor 3072
    $repo = "termi7805/stardome"
    $web = "https://github.com/$repo/releases"

    $processor = (Get-ItemProperty "HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Environment").PROCESSOR_ARCHITECTURE
    $machine = @{ AMD64 = "x86_64"; ARM64 = "aarch64" }[$processor]
    if (-not $machine) { throw "There is no executable for $processor." }
    if ($env:STARDOME_VERSION) {
        $tag = "v" + $env:STARDOME_VERSION.TrimStart("v")
    } else {
        $place = (Invoke-WebRequest "$web/latest" -UseBasicParsing).BaseResponse
        $place = if ($place.ResponseUri) { $place.ResponseUri } else { $place.RequestMessage.RequestUri }
        $tag = if ($place.AbsolutePath -match "/tag/(v.+)$") { $Matches[1] }
        if (-not $tag) {
            $feed = (New-Object Net.WebClient).DownloadString("$web.atom")
            # The list also has tags without files.
            foreach ($found in [regex]::Matches($feed, '/releases/tag/(v[^"]+)"')) {
                $name = $found.Groups[1].Value
                try {
                    Invoke-WebRequest "$web/download/$name/stardome-$($name.Substring(1))-SHA256SUMS" -Method Head -UseBasicParsing | Out-Null
                    $tag = $name
                    break
                } catch { }
            }
        }
    }
    if ($tag -notmatch '^v\d+\.\d+\.\d+(-[0-9A-Za-z.]+)?$') { throw "No version was found." }

    $version = $tag.Substring(1)
    $file = "stardome-$version-windows-$machine.exe"
    $from = "$web/download/$tag"
    $folder = "$env:LOCALAPPDATA\Programs\Stardome"
    $work = Join-Path ([IO.Path]::GetTempPath()) ("stardome-" + [Guid]::NewGuid())
    New-Item -ItemType Directory $work | Out-Null
    try {
        Invoke-WebRequest "$from/stardome-$version-SHA256SUMS" -OutFile "$work\sums" -UseBasicParsing
        Write-Host "Downloading Stardome $version"
        Invoke-WebRequest "$from/$file" -OutFile "$work\$file" -UseBasicParsing
        $sum = (Get-FileHash "$work\$file" -Algorithm SHA256).Hash.ToLower()
        if ((Get-Content "$work\sums") -notcontains "$sum  $file") {
            throw "The SHA-256 of $file does not match. Nothing was installed."
        }
        New-Item -ItemType Directory -Force $folder | Out-Null
        Move-Item -Force "$work\$file" "$folder\stardome.exe"
    } finally {
        Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
    }

    $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey("Environment", $true)
    $path = [string]$key.GetValue("Path", "", "DoNotExpandEnvironmentNames")
    if (($path -split ";") -notcontains $folder) {
        $key.SetValue("Path", (@($path.TrimEnd(";"), $folder) | Where-Object { $_ }) -join ";", "ExpandString")
        [Environment]::SetEnvironmentVariable("STARDOME_INSTALL", $null, "User")
    }
    $key.Close()
    if (($env:Path -split ";") -notcontains $folder) { $env:Path += ";$folder" }
    Write-Host "Stardome $version is in $folder\stardome.exe"
    if (-not (Get-Command git -ErrorAction SilentlyContinue)) { Write-Host "It also needs Git, which is not installed." }
    Write-Host "In a Git project with changes, run: stardome check --changes"
}
