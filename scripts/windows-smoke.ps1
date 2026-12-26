[CmdletBinding()]
param([string]$Exe = (Join-Path $PSScriptRoot "..\dist\rastra.exe"))

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$Exe = (Resolve-Path -LiteralPath $Exe).Path
$temp = if ($env:RUNNER_TEMP) { $env:RUNNER_TEMP } else { [IO.Path]::GetTempPath() }
$outDir = Join-Path $temp "rastra-smoke"
New-Item -ItemType Directory -Force -Path $outDir | Out-Null

# G-DPI: extract RT_MANIFEST #1 from the final executable, never from a sidecar.
$mt = Get-Command mt.exe -ErrorAction SilentlyContinue
if ($mt) {
    $tool = $mt.Source
} else {
    $kits = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\bin'
    $tool = Get-ChildItem "$kits\*\x64\mt.exe" -File | Sort-Object FullName -Descending |
        Select-Object -First 1 -ExpandProperty FullName
}
if (!$tool) { throw 'Windows SDK mt.exe required for G-DPI' }
$xmlPath = Join-Path $outDir "embedded.manifest"
if (Test-Path -LiteralPath $xmlPath) { Remove-Item -LiteralPath $xmlPath }
& $tool -nologo "-inputresource:$Exe;#1" "-out:$xmlPath"
if ($LASTEXITCODE -ne 0) { throw 'Cannot extract RT_MANIFEST #1' }
$xml = [xml]::new()
$xml.Load($xmlPath)
$ns = [Xml.XmlNamespaceManager]::new($xml.NameTable)
$ns.AddNamespace("asm", "urn:schemas-microsoft-com:asm.v1")
$ns.AddNamespace("app", "urn:schemas-microsoft-com:asm.v3")
$ns.AddNamespace("dpi", "http://schemas.microsoft.com/SMI/2016/WindowsSettings")
$nodes = $xml.SelectNodes('/asm:assembly/app:application/app:windowsSettings/dpi:dpiAwareness', $ns)
if ($nodes.Count -ne 1 -or ($nodes[0].InnerText.Split(',')[0].Trim() -cne "PerMonitorV2")) {
    throw 'G-DPI: missing primary PerMonitorV2 awareness'
}
Write-Host "G-DPI PASS: PerMonitorV2 in $Exe"

function Invoke-RastraChecked([string[]]$Arguments) {
    # Pipe output so PowerShell waits for the GUI subsystem process.
    $result = (& $Exe @Arguments | Out-String)
    if ($LASTEXITCODE -ne 0) { throw "rastra $Arguments failed ($LASTEXITCODE): $result" }
    Write-Host $result
    return $result
}
function Assert-Png([string]$Path) {
    if ((Get-Item -LiteralPath $Path).Length -le 0) { throw "Empty PNG: $Path" }
}
Invoke-RastraChecked @('--version') | Out-Null
foreach ($mode in @("cpu","gpu")) {
    $png = Join-Path $outDir "aurora-$mode.png"
    $arguments = @("smoke-render","aurora",$png,"--width","320","--height","180","--time","2.0")
    if ($mode -eq "cpu") { $arguments += "--cpu" }
    $report = Invoke-RastraChecked $arguments
    if ($report -notmatch "via $mode") { throw "Did not exercise $mode render path" }
    Assert-Png $png
}
$gui = Join-Path $outDir "gui.png"
Invoke-RastraChecked @("gui","--headless-render",$gui,"--frames","15") | Out-Null
Assert-Png $gui
Invoke-RastraChecked @("shader-qa","--render-dir",(Join-Path $outDir "gallery"),"--json") | Out-Null
Invoke-RastraChecked @("gui","--selftest-resize",(Join-Path $outDir "resize")) | Out-Null
