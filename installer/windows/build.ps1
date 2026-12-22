<#
.SYNOPSIS
Builds the Windows installer: BlickholmVMS-<version>-x64.exe and the MSI inside it.
.DESCRIPTION
Takes finished release programs, fetches what Microsoft and Postgres give (each checked against a pinned SHA-256),
and runs WiX 5. Works with Windows PowerShell 5.1. README.md beside this file says what is needed.
.EXAMPLE
.\build.ps1 -Binaries ..\..\target\release
#>
[CmdletBinding()]
param(
    # The folder with bh-management.exe, bh-recording.exe, bh-tray.exe, bh-ctl.exe and bh-setup.exe.
    [Parameter(Mandatory = $true)] [string] $Binaries,
    # Without it: the version of the workspace in Cargo.toml.
    [string] $Version,
    [string] $Output,
    # Downloads are kept here and used again.
    [string] $Cache = (Join-Path $env:TEMP 'blickholm-vms-installer-cache')
)
Set-StrictMode -Version 2.0
$ErrorActionPreference = 'Stop'
# The progress bar of PowerShell 5.1 makes a download many times slower.
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$here = $PSScriptRoot
$repository = (Resolve-Path (Join-Path $here '..\..')).Path
. (Join-Path $here 'language.ps1')

# ---------------------------------------------------------------------------------------------------------------
# What is fetched. FILL IN Sha256 after the first download: the script stops while one is empty and prints the hash
# it found. Look at the file before you believe the hash: for Postgres, EDB publishes one at the address plus
# ".sha256"; the files of Microsoft must carry a valid signature of Microsoft, which the script checks and prints.
# WebView2 and the C++ runtime have addresses that always give the newest file: when Microsoft publishes a new one
# and the cache is empty, the hash no longer fits and is looked at and filled in again.
# ---------------------------------------------------------------------------------------------------------------
$downloads = @{
    Postgres  = @{
        File   = 'postgresql-16.16-4-windows-x64-binaries.zip'
        Url    = 'https://get.enterprisedb.com/postgresql/postgresql-16.16-4-windows-x64-binaries.zip'
        Sha256 = ''   # <-- FILL IN
        Signer = $null
    }
    WebView2  = @{
        File   = 'MicrosoftEdgeWebView2RuntimeInstallerX64.exe'
        Url    = 'https://go.microsoft.com/fwlink/?linkid=2124701'
        Sha256 = ''   # <-- FILL IN
        Signer = 'O=Microsoft Corporation'
    }
    VcRuntime = @{
        File   = 'vc_redist.x64.exe'
        Url    = 'https://aka.ms/vs/17/release/vc_redist.x64.exe'
        Sha256 = ''   # <-- FILL IN
        Signer = 'O=Microsoft Corporation'
    }
}
$wixVersion = '5.0.2'
$programs = 'bh-management.exe', 'bh-recording.exe', 'bh-tray.exe', 'bh-ctl.exe', 'bh-setup.exe'

function Invoke-Program([string] $Program, [string[]] $Arguments) {
    & $Program @Arguments | Out-Host
    if ($LASTEXITCODE -ne 0) { throw "$Program $($Arguments[0]) ended with exit code $LASTEXITCODE. Its output above says why." }
}

# ===============================================================================================================
# SIGNING GOES HERE. Every file of ours passes this one place: the five programs before they are packed, the MSI
# before it goes into the bundle, the bundle at the end. Nothing is signed yet.
# The bundle needs two steps, or Windows refuses it after the signing: take its engine out, sign that, put it back,
# then sign the whole file:
#   wix burn detach <bundle> -engine <engine>;  sign <engine>;  wix burn reattach <bundle> -engine <engine> -o <bundle>
# ===============================================================================================================
function Invoke-Signing([string[]] $Files, [switch] $IsBundle) {
    foreach ($file in $Files) { Write-Host "Not signed: $(Split-Path -Leaf $file)" }
}

function Get-Download([hashtable] $Item) {
    $path = Join-Path $Cache $Item.File
    if (-not (Test-Path -LiteralPath $path)) {
        Write-Host "Fetching $($Item.Url)"
        # Under another name until it is whole, so a cut off download is not taken for the file.
        $part = "$path.part"
        Invoke-WebRequest -Uri $Item.Url -OutFile $part -UseBasicParsing
        Move-Item -LiteralPath $part -Destination $path -Force
    }
    $found = (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash
    if ($Item.Signer) {
        $signature = Get-AuthenticodeSignature -LiteralPath $path
        $subject = if ($signature.SignerCertificate) { $signature.SignerCertificate.Subject } else { 'nobody' }
        Write-Host "$($Item.File): signature $($signature.Status), by $subject"
        if ($signature.Status -ne 'Valid' -or $subject -notlike "*$($Item.Signer)*") {
            throw "$path is not signed by Microsoft. Delete it and look at where it came from: $($Item.Url)"
        }
    }
    if (-not $Item.Sha256) {
        Write-Warning "$($Item.File) has no pinned SHA-256 in build.ps1. The file in the cache has:`n  $found"
        return $null
    }
    if ($found -ne $Item.Sha256) {
        throw "$path has the SHA-256 $found, but build.ps1 expects $($Item.Sha256). Nothing was built. If the maker published a new file, check it and change the value; otherwise delete the file."
    }
    return $path
}

# Of the zip only what a server needs: programs, libraries, the files initdb reads, and the licence texts.
function Expand-Postgres([string] $Zip, [string] $Target) {
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $unwanted = @(
        '^bin/stackbuilder', '^bin/wx',               # StackBuilder and the window library only it uses
        '^bin/pgbench', '^bin/ecpg', '\.pdb$',         # measuring, building programs, symbols
        '^lib/.*\.(lib|a)$', '^lib/pkgconfig/', '^lib/pgxs/', '^lib/cmake/',
        '^share/doc/', '^share/man/'
    )
    $root = [IO.Path]::GetFullPath($Target) + '\'
    $archive = [IO.Compression.ZipFile]::OpenRead($Zip)
    $all = 0L; $kept = 0L
    try {
        foreach ($entry in $archive.Entries) {
            $all += $entry.Length
            if ($entry.FullName -notmatch '^pgsql/(.+[^/])$') { continue }
            $name = $Matches[1]
            # The folders pgAdmin 4, StackBuilder, doc, include and symbols are left out by not being named here.
            if ($name -notmatch '^(bin|lib|share)/' -and $name -notmatch '^[^/]*licen[sc]e[^/]*$') { continue }
            if ($unwanted | Where-Object { $name -match $_ }) { continue }
            $file = [IO.Path]::GetFullPath((Join-Path $Target $name))
            if (-not $file.StartsWith($root, [StringComparison]::OrdinalIgnoreCase)) { throw "The archive wants to write outside its folder: $name" }
            [void][IO.Directory]::CreateDirectory((Split-Path -Parent $file))
            [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $file, $true)
            $kept += $entry.Length
        }
    } finally { $archive.Dispose() }
    foreach ($needed in 'initdb.exe', 'pg_ctl.exe', 'postgres.exe', 'psql.exe') {
        if (-not (Test-Path (Join-Path $Target "bin\$needed"))) { throw "$needed is not in $Zip. Its layout has changed: look at Expand-Postgres." }
    }
    Write-Host ('Postgres: {0:N0} MB of {1:N0} MB are left.' -f ($kept / 1MB), ($all / 1MB))
}

# The page without its galleries and fake data: they are loaded only when the address asks for them ("?fake").
function Copy-Web([string] $Source, [string] $Target) {
    $root = (Resolve-Path $Source).Path
    foreach ($file in Get-ChildItem -LiteralPath $root -Recurse -File) {
        $name = $file.FullName.Substring($root.Length + 1)
        if ($name -match '(^|\\)fake\\' -or $name -match '^app\\icons\.html$' -or $name -match '\\gallery\.html$') { continue }
        $to = Join-Path $Target $name
        [void][IO.Directory]::CreateDirectory((Split-Path -Parent $to))
        Copy-Item -LiteralPath $file.FullName -Destination $to
    }
}

# Plain white, so that nothing red of WiX is seen and nothing of ours is drawn.
function New-WhitePicture([string] $Path, [int] $Width, [int] $Height) {
    Add-Type -AssemblyName System.Drawing
    $picture = New-Object System.Drawing.Bitmap $Width, $Height, ([System.Drawing.Imaging.PixelFormat]::Format24bppRgb)
    $canvas = [System.Drawing.Graphics]::FromImage($picture)
    $canvas.Clear([System.Drawing.Color]::White)
    $canvas.Dispose()
    $picture.Save($Path, [System.Drawing.Imaging.ImageFormat]::Bmp)
    $picture.Dispose()
}

# --- What must be there -----------------------------------------------------------------------------------------
if (-not $Version) {
    $manifest = [IO.File]::ReadAllText((Join-Path $repository 'Cargo.toml'))
    if ($manifest -notmatch '(?ms)^\[workspace\.package\][^\[]*?^version\s*=\s*"([^"]+)"') { throw 'Cargo.toml names no version in [workspace.package].' }
    $Version = $Matches[1]
}
if ($Version -notmatch '^\d{1,3}\.\d{1,3}\.\d{1,5}$') { throw "Windows Installer compares three numbers, such as 1.2.3. '$Version' is something else." }
$Binaries = (Resolve-Path $Binaries).Path
foreach ($program in $programs) {
    if (-not (Test-Path (Join-Path $Binaries $program))) { throw "$program is not in ${Binaries}: build the release first (cargo build --release --workspace --locked)." }
}
$assets = Join-Path $here 'assets'
foreach ($asset in 'blickholm.ico', 'blickholm.png') {
    if (-not (Test-Path (Join-Path $assets $asset))) { throw "$asset is not in ${assets}. It is made from web\brand\favicon.svg; README.md says in which sizes." }
}
if (-not (Get-Command wix -ErrorAction SilentlyContinue)) { throw "WiX is missing: dotnet tool install --global wix --version $wixVersion" }
$installed = (& wix --version | Out-String).Trim()
if ($installed -notlike "$wixVersion*") { throw "WiX $wixVersion is needed, $installed is installed." }

# --- Fetch and check --------------------------------------------------------------------------------------------
[void][IO.Directory]::CreateDirectory($Cache)
$fetched = @{}
foreach ($name in 'Postgres', 'WebView2', 'VcRuntime') { $fetched[$name] = Get-Download $downloads[$name] }
if (@($fetched.Values) -contains $null) { throw 'A pinned SHA-256 is empty. Check the files named above, fill the values in at the top of build.ps1, and start again.' }
$have = & wix extension list --global | Out-String
$extensions = 'WixToolset.UI.wixext', 'WixToolset.Util.wixext', 'WixToolset.Firewall.wixext', 'WixToolset.BootstrapperApplications.wixext'
foreach ($extension in $extensions) {
    if ($have -notmatch ([regex]::Escape("$extension $wixVersion") + '(\s|$)')) {
        Invoke-Program wix @('extension', 'add', '--global', "$extension/$wixVersion")
    }
}

# --- Build ------------------------------------------------------------------------------------------------------
if (-not $Output) { $Output = Join-Path $repository 'installer\out' }
[void][IO.Directory]::CreateDirectory($Output)
$Output = (Resolve-Path $Output).Path
$work = Join-Path $env:TEMP ('blickholm-vms-installer-' + [guid]::NewGuid().ToString('N'))
$stage = Join-Path $work 'stage'
try {
    [void][IO.Directory]::CreateDirectory((Join-Path $stage 'bin'))
    foreach ($program in $programs) { Copy-Item -LiteralPath (Join-Path $Binaries $program) -Destination (Join-Path $stage 'bin') }
    Invoke-Signing ($programs | ForEach-Object { Join-Path $stage "bin\$_" })
    Copy-Item -LiteralPath (Join-Path $repository 'LICENSE.md') -Destination $stage
    Copy-Web (Join-Path $repository 'web') (Join-Path $stage 'web')
    Expand-Postgres $fetched.Postgres (Join-Path $stage 'postgres')
    New-WhitePicture (Join-Path $work 'banner.bmp') 493 58
    New-WhitePicture (Join-Path $work 'dialog.bmp') 493 312

    # The German package is built only to be compared: the difference, its texts, goes into the English one. For
    # that both must be the same product.
    $productCode = [guid]::NewGuid().ToString().ToUpperInvariant()
    $sources = @(Get-ChildItem (Join-Path $here 'product') -Filter '*.wxs' | ForEach-Object { $_.FullName })
    $common = @('build', '-arch', 'x64', '-pdbtype', 'none',
        '-ext', "WixToolset.UI.wixext/$wixVersion", '-ext', "WixToolset.Util.wixext/$wixVersion", '-ext', "WixToolset.Firewall.wixext/$wixVersion",
        '-d', "Version=$Version", '-d', "ProductCode=$productCode", '-d', "Stage=$stage", '-d', "Work=$work", '-d', "Assets=$assets")
    $msi = Join-Path $Output "BlickholmVMS-$Version-x64.msi"
    $german = Join-Path $work 'german.msi'
    foreach ($language in @(@('en-US', $msi, 'high'), @('de-DE', $german, 'none'))) {
        $culture, $target, $compression = $language
        $arguments = $common + @('-culture', $culture, '-dcl', $compression,
            '-intermediatefolder', (Join-Path $work "obj-$culture"), '-o', $target, (Join-Path $here "texts\$culture.wxl")) + $sources
        Invoke-Program wix $arguments
    }
    $transform = Join-Path $work '1031.mst'
    Invoke-Program wix @('msi', 'transform', '-t', 'language', '-intermediateFolder', (Join-Path $work 'obj-transform'), $msi, $german, '-out', $transform)
    Add-Language -Msi $msi -Transform $transform -Language 1031 -Base 1033
    Invoke-Signing @($msi)

    $bundle = Join-Path $Output "BlickholmVMS-$Version-x64.exe"
    Invoke-Program wix @('build', '-arch', 'x64', '-pdbtype', 'none',
        '-ext', "WixToolset.BootstrapperApplications.wixext/$wixVersion", '-ext', "WixToolset.Util.wixext/$wixVersion",
        '-d', "Version=$Version", '-d', "Msi=$msi", '-d', "WebView2=$($fetched.WebView2)", '-d', "VcRuntime=$($fetched.VcRuntime)",
        '-d', "Assets=$assets", '-d', "Here=$(Join-Path $here 'bundle')",
        '-intermediatefolder', (Join-Path $work 'obj-bundle'), '-o', $bundle, (Join-Path $here 'bundle\Bundle.wxs'))
    Invoke-Signing @($bundle) -IsBundle
    foreach ($made in $msi, $bundle) { Write-Host ('{0}  {1:N0} MB' -f $made, ((Get-Item -LiteralPath $made).Length / 1MB)) }
} finally {
    if (Test-Path -LiteralPath $work) { Remove-Item -LiteralPath $work -Recurse -Force }
}
