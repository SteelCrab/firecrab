# Helpers for build-msi.ps1 and test-installed.ps1: Windows Installer through its COM
# API, and PE checks. Dot-source it.

$FirecrabUpgradeCode = '{AB1A46DE-356E-46EF-8183-A5DBEE5DD346}'

function Invoke-Com($Object, [string]$Name, [string]$Kind, [object[]]$Arguments = @()) {
    # The comma keeps a collection (such as the StringList of RelatedProducts) whole; without
    # it, PowerShell unrolls the result, and an empty list comes back as $null.
    return , ($Object.GetType().InvokeMember($Name, [Reflection.BindingFlags]$Kind, $null, $Object, $Arguments))
}

function New-Installer {
    New-Object -ComObject WindowsInstaller.Installer
}

# The rows of a query on an .msi, each a string with its columns joined by tabs.
function Get-MsiRows([string]$Msi, [string]$Sql) {
    $installer = New-Installer
    $db = Invoke-Com $installer OpenDatabase InvokeMethod @((Resolve-Path $Msi).Path, 0)
    $view = Invoke-Com $db OpenView InvokeMethod @($Sql)
    try {
        [void](Invoke-Com $view Execute InvokeMethod)
        while ($null -ne ($record = Invoke-Com $view Fetch InvokeMethod)) {
            $n = Invoke-Com $record FieldCount GetProperty
            # A for loop: ForEach-Object wraps $_ in a PSObject, which COM rejects.
            $fields = for ($i = 1; $i -le $n; $i++) { Invoke-Com $record StringData GetProperty @($i) }
            @($fields) -join "`t"
        }
    } finally {
        [void](Invoke-Com $view Close InvokeMethod)
        [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($view)
        [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($db)
    }
}

function Get-MsiProperty([string]$Msi, [string]$Name) {
    Get-MsiRows $Msi "SELECT ``Value`` FROM ``Property`` WHERE ``Property`` = '$Name'"
}

# The template of the summary information: "<platform>;<language>", such as x64;1033.
function Get-MsiTemplate([string]$Msi) {
    $installer = New-Installer
    $info = Invoke-Com $installer SummaryInformation GetProperty @((Resolve-Path $Msi).Path, 0)
    try { Invoke-Com $info Property GetProperty @(7) }
    finally { [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($info) }
}

# The product codes installed with the UpgradeCode.
function Get-RelatedProducts([string]$UpgradeCode = $FirecrabUpgradeCode) {
    $list = Invoke-Com (New-Installer) RelatedProducts GetProperty @($UpgradeCode)
    $n = Invoke-Com $list Count GetProperty
    for ($i = 0; $i -lt $n; $i++) { Invoke-Com $list Item GetProperty @($i) }
}

function Get-ProductInfo([string]$ProductCode, [string]$Name) {
    Invoke-Com (New-Installer) ProductInfo GetProperty @($ProductCode, $Name)
}

# The Add or remove programs entries named Firecrab Desktop.
function Get-FirecrabUninstallEntries {
    $keys = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall',
        'HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall',
        'HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall'
    foreach ($key in $keys) {
        if (Test-Path $key) {
            Get-ChildItem $key | Get-ItemProperty | Where-Object { $_.DisplayName -eq 'Firecrab Desktop' }
        }
    }
}

# Stop when a PE file is not for the CPU: x86_64 or aarch64.
function Assert-PeMachine([string]$Path, [string]$Arch) {
    $expected = @{ x86_64 = 0x8664; aarch64 = 0xaa64 }[$Arch]
    $stream = [IO.File]::OpenRead((Resolve-Path $Path).Path)
    try {
        $reader = [IO.BinaryReader]::new($stream)
        $stream.Position = 0x3c
        $stream.Position = $reader.ReadUInt32()
        if ($reader.ReadUInt32() -ne 0x4550 -or $reader.ReadUInt16() -ne $expected) {
            throw "$Path is not a Windows $Arch program"
        }
    } finally {
        $stream.Dispose()
    }
}

# Convert an address from the import directory into a file offset using the PE sections.
function Get-PeFileOffset([uint32]$Address, [object[]]$Sections) {
    foreach ($section in $Sections) {
        if ($Address -ge $section.Address -and ($Address - $section.Address) -lt $section.RawSize) {
            return $section.RawOffset + ($Address - $section.Address)
        }
    }
    throw "PE address $Address does not belong to a file-backed section"
}

# The Windows loader must be able to start the program without a separately installed VC runtime.
function Assert-NoDynamicMsvcCrt([string]$Path) {
    $stream = [IO.File]::OpenRead((Resolve-Path $Path).Path)
    try {
        $reader = [IO.BinaryReader]::new($stream)
        $stream.Position = 0x3c
        $stream.Position = $reader.ReadUInt32()
        if ($reader.ReadUInt32() -ne 0x4550) { throw "$Path is not a PE file" }
        $stream.Position += 2 # Machine
        $sectionCount = $reader.ReadUInt16()
        $stream.Position += 12 # Timestamp and symbol table
        $optionalSize = $reader.ReadUInt16()
        $stream.Position += 2 # Characteristics
        $optionalStart = $stream.Position
        if ($reader.ReadUInt16() -ne 0x20b -or $optionalSize -lt 128) { throw "$Path is not a 64-bit PE image" }
        $stream.Position = $optionalStart + 120 # PE32+ import data directory
        $importAddress = $reader.ReadUInt32()
        $importSize = $reader.ReadUInt32()
        if ($importAddress -eq 0) { return }
        $stream.Position = $optionalStart + $optionalSize
        $sections = @(
            for ($i = 0; $i -lt $sectionCount; $i++) {
                $stream.Position += 12 # Name and virtual size
                [pscustomobject]@{
                    Address = $reader.ReadUInt32()
                    RawSize = $reader.ReadUInt32()
                    RawOffset = $reader.ReadUInt32()
                }
                $stream.Position += 16 # Remaining section fields
            }
        )
        $imports = Get-PeFileOffset $importAddress $sections
        for ($offset = 0; $offset + 20 -le $importSize; $offset += 20) {
            $stream.Position = $imports + $offset + 12 # Name address in the import descriptor
            $nameAddress = $reader.ReadUInt32()
            if ($nameAddress -eq 0) { break }
            $stream.Position = Get-PeFileOffset $nameAddress $sections
            $bytes = [Collections.Generic.List[byte]]::new()
            while (($byte = $reader.ReadByte()) -ne 0) { $bytes.Add($byte) }
            $name = [Text.Encoding]::ASCII.GetString($bytes.ToArray())
            if ($name -match '^(vcruntime|msvcp|msvcr|concrt|vccorlib)[0-9].*\.dll$') {
                throw "$Path imports $name and needs a separately installed Visual C++ runtime"
            }
        }
    } finally {
        $stream.Dispose()
    }
}
