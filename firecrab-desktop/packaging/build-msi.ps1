param([Parameter(Mandatory)][string]$Out)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'msi.ps1')
$root = Split-Path $PSScriptRoot
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'target' }
$version = (Select-String '^version = "([^"]+)"' (Join-Path $root Cargo.toml)).Matches[0].Groups[1].Value
$tools = [IO.Directory]::CreateTempSubdirectory('firecrab-wix-').FullName
$wixVersion = '6.0.2'
$expectedSha512 = 'tFNuznTcfqAdXICYE0VpFPZQ0CYHpw/uwIdXQtNHVlFGcwFmWTF3iEELxU1HrrobEx8TZ6zMfyroG9B/5DVg5g=='
$index = 'https://api.nuget.org/v3'
$entry = Invoke-RestMethod "$index/registration5-semver1/wix/$wixVersion.json"
$details = $entry.catalogEntry
if ($details -is [string]) { $details = Invoke-RestMethod $details }
if ($details.id -ne 'wix' -or $details.version -ne $wixVersion) { throw 'Unexpected NuGet package' }
$archive = Join-Path $tools "wix.$wixVersion.nupkg"
Invoke-WebRequest "$index/flatcontainer/wix/$wixVersion/wix.$wixVersion.nupkg" -OutFile $archive
$sum = [Convert]::ToBase64String([Security.Cryptography.SHA512]::HashData([IO.File]::ReadAllBytes($archive)))
if ($sum -cne $expectedSha512 -or $details.packageHashAlgorithm -ne 'SHA512' -or $sum -cne $details.packageHash) {
    throw 'WiX package checksum mismatch'
}
$config = Join-Path $tools 'nuget.config'
'<configuration><packageSources><clear/><add key="local" value="."/></packageSources></configuration>' | Set-Content $config
$previousCache = $env:NUGET_PACKAGES
try {
    $env:NUGET_PACKAGES = Join-Path $tools 'packages'
    dotnet tool install wix --version $wixVersion --tool-path $tools --configfile $config --no-cache
    if ($LASTEXITCODE) { throw 'Could not install WiX' }
} finally {
    $env:NUGET_PACKAGES = $previousCache
}
$dest = New-Item -ItemType Directory -Force $Out
$msi = Join-Path $dest 'firecrab-desktop-x86_64-windows.msi'
& (Join-Path $tools 'wix.exe') build (Join-Path $PSScriptRoot 'desktop.wxs') -arch x64 -pdbtype none -d "Version=$version" -d "Bin=$target\release" -d "Notices=$target\notices" -d "Icon=$root\assets\icon.ico" -o $msi
if ($LASTEXITCODE) { throw 'WiX build failed' }

# The values that make Windows Installer replace an earlier install in place.
$want = [ordered]@{
    UpgradeCode    = $FirecrabUpgradeCode
    ProductName    = 'Firecrab Desktop'
    Manufacturer   = 'SteelCrab'
    ProductVersion = $version
    ALLUSERS       = '1'
}
foreach ($name in $want.Keys) {
    $value = Get-MsiProperty $msi $name
    if ($value -ne $want[$name]) { throw "$name is '$value', want '$($want[$name])'" }
}
$upgrade = @(Get-MsiRows $msi "SELECT ``UpgradeCode``, ``VersionMax``, ``Language``, ``Attributes`` FROM ``Upgrade`` WHERE ``ActionProperty`` = 'WIX_UPGRADE_DETECTED'")
if ($upgrade.Count -ne 1) { throw 'Expected one MSI upgrade rule' }
$upgradeCode, $maxVersion, $language, $attributes = $upgrade[0] -split "`t"
if ($upgradeCode -ne $FirecrabUpgradeCode -or $maxVersion -ne $version -or
    $language -ne '' -or (([int]$attributes -band 512) -eq 0)) {
    throw "Upgrade rule must also replace language-neutral installs up to and including $version. Found $upgrade"
}
$template = Get-MsiTemplate $msi
$wantTemplate = 'x64;1033'
if ($template -ne $wantTemplate) { throw "The platform is '$template', want '$wantTemplate'" }
$dir = Get-MsiRows $msi "SELECT ``Directory_Parent``, ``DefaultDir`` FROM ``Directory`` WHERE ``Directory`` = 'INSTALLDIR'"
if ($dir -notmatch "^ProgramFiles64Folder`t(.*\|)?Firecrab Desktop$") { throw "INSTALLDIR is '$dir'" }
