# Puts a second language into an MSI: the transform is stored inside under the number of its language, and the
# package says that it speaks both. Windows Installer then takes the one of the person's Windows by itself.
# Through the COM object of Windows Installer, which PowerShell can only call by name.

function Invoke-Installer($Object, [string] $Name, [string] $Kind, [object[]] $Arguments) {
    return $Object.GetType().InvokeMember($Name, $Kind, $null, $Object, $Arguments)
}

function Add-Language([string] $Msi, [string] $Transform, [int] $Language, [int] $Base) {
    $held = New-Object System.Collections.ArrayList
    try {
        $installer = New-Object -ComObject WindowsInstaller.Installer
        [void]$held.Add($installer)
        # 1: changes are written together at the commit.
        $database = Invoke-Installer $installer 'OpenDatabase' 'InvokeMethod' @($Msi, 1)
        [void]$held.Add($database)

        $view = Invoke-Installer $database 'OpenView' 'InvokeMethod' @('INSERT INTO `_Storages` (`Name`, `Data`) VALUES (?, ?)')
        [void]$held.Add($view)
        $record = Invoke-Installer $installer 'CreateRecord' 'InvokeMethod' @(2)
        [void]$held.Add($record)
        [void](Invoke-Installer $record 'StringData' 'SetProperty' @(1, "$Language"))
        [void](Invoke-Installer $record 'SetStream' 'InvokeMethod' @(2, $Transform))
        [void](Invoke-Installer $view 'Execute' 'InvokeMethod' @($record))
        [void](Invoke-Installer $view 'Close' 'InvokeMethod' @())

        # Property 7 is "platform;languages"; the first language is the one without a transform.
        $summary = Invoke-Installer $database 'SummaryInformation' 'GetProperty' @(1)
        [void]$held.Add($summary)
        [void](Invoke-Installer $summary 'Property' 'SetProperty' @(7, "x64;$Base,$Language"))
        [void](Invoke-Installer $summary 'Persist' 'InvokeMethod' @())
        [void](Invoke-Installer $database 'Commit' 'InvokeMethod' @())
    } finally {
        # The file stays open until every object is let go, and the bundle could not read it.
        $held.Reverse()
        foreach ($object in $held) { [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($object) }
        [GC]::Collect()
        [GC]::WaitForPendingFinalizers()
    }
}
