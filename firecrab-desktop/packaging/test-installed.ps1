param([Parameter(Mandatory)][string]$Msi)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'msi.ps1')
$package = (Resolve-Path $Msi).Path
$root = Join-Path $env:ProgramFiles 'Firecrab Desktop'
$link = Join-Path ([Environment]::GetFolderPath('CommonPrograms')) 'Firecrab Desktop\Firecrab.lnk'
function Invoke-DesktopInstaller([string]$Operation) {
    $argsLine = "/$Operation `"$package`" /qn /norestart"
    $result = Start-Process msiexec.exe -ArgumentList $argsLine -Wait -PassThru
    if ($result.ExitCode -ne 0) { throw "Installer $Operation returned $($result.ExitCode)" }
}
if (@(Get-RelatedProducts).Count -or (Test-Path $root) -or (Test-Path $link)) {
    throw 'Use a clean Windows runner'
}
$version = Get-MsiProperty $package ProductVersion
$code = Get-MsiProperty $package ProductCode
Invoke-DesktopInstaller i
try {
    $products = @(Get-RelatedProducts)
    $entries = @(Get-FirecrabUninstallEntries)
    if ($products.Count -ne 1 -or $products[0] -ne $code -or $entries.Count -ne 1 -or
        $entries[0].PSChildName -ne $code -or $entries[0].DisplayVersion -ne $version) {
        throw 'Expected a single installed Firecrab Desktop product'
    }
    if ((Get-ProductInfo $code VersionString) -ne $version -or
        (Get-ProductInfo $code InstallLocation).TrimEnd('\') -ne $root) {
        throw 'Wrong installed version or folder'
    }
    $programs = @{ 'firecrab-desktop.exe' = 'Firecrab'; 'firecrab-ui.exe' = 'Firecrab UI' }
    foreach ($name in $programs.Keys) {
        $bin = Join-Path $root $name
        Assert-PeMachine $bin x86_64
        Assert-NoDynamicMsvcCrt $bin
        $info = (Get-Item $bin).VersionInfo
        if ($info.FileDescription -ne $programs[$name] -or $info.ProductName -ne 'Firecrab' -or
            $info.ProductVersion -ne $version -or $info.FileVersion -ne $version -or !$info.LegalCopyright) {
            throw "Incorrect version information for $name"
        }
    }
    foreach ($file in 'LICENSE', 'THIRD_PARTY_NOTICES', 'fc-screen\LICENSE', 'fc-screen\THIRD_PARTY_NOTICES',
                      'fc-window\LICENSE', 'fc-window\THIRD_PARTY_NOTICES', 'fc-wire\LICENSE', 'fc-wire\THIRD_PARTY_NOTICES') {
        if ((Get-Item (Join-Path $root $file)).Length -eq 0) { throw "Empty $file" }
    }
    if (!(Test-Path $link)) { throw 'Start menu shortcut missing' }
    $shortcut = (New-Object -ComObject WScript.Shell).CreateShortcut($link)
    if ($shortcut.TargetPath -ne (Join-Path $root 'firecrab-desktop.exe')) {
        throw "Unexpected shortcut target $($shortcut.TargetPath)"
    }
    foreach ($helper in 'fc-screen', 'fc-window') {
        $guest = Get-Content -Raw (Join-Path $root "$helper\THIRD_PARTY_NOTICES")
        if ($guest -notmatch 'Rich Felker' -or $guest -notmatch 'The Rust Project Developers') {
            throw "Incomplete $helper notices"
        }
    }
    $gui = Start-Process (Join-Path $root 'firecrab-desktop.exe') -ArgumentList '--mock' -PassThru
    try {
        for ($n = 0; $n -lt 90; $n++) {
            $gui.Refresh()
            if ($gui.HasExited) { throw 'Window exited during startup' }
            if ($gui.MainWindowHandle -ne 0 -and $gui.MainWindowTitle -like '*Firecrab*') { break }
            Start-Sleep -Milliseconds 500
        }
        if ($n -eq 90) { throw 'No Firecrab window appeared' }
    } finally {
        if (!$gui.HasExited) { $gui.Kill(); $gui.WaitForExit() }
    }
} finally {
    Invoke-DesktopInstaller x
}
if ((Test-Path $link) -or (Test-Path $root) -or @(Get-RelatedProducts).Count -or
    @(Get-FirecrabUninstallEntries).Count) {
    throw 'Installer left the application or shortcut behind'
}
