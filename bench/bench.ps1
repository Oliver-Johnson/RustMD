param([int]$Runs = 5)
# Opens the same Markdown files in RustMD and Notepad, in turn, and times how long each takes
# to show a window titled with the file's name. Also records memory after the window settles.
# Writes everything to results.txt next to this script.
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$A = [System.Windows.Automation.AutomationElement]
$Scope = [System.Windows.Automation.TreeScope]
$here = $PSScriptRoot
$rustmd = (Resolve-Path (Join-Path $here '..\dist\rustmd.exe')).Path
$out = Join-Path $here 'results.txt'
Set-Content $out "run,app,file,ms,working_set_mb,private_mb,tabs" -Encoding utf8

# Test files: the sample page, and a long page made of 60 copies of it (about 85 KB).
$sample = Get-Content (Join-Path $here '..\samples\sample.md') -Raw
Copy-Item (Join-Path $here '..\samples\diagram.svg') $here -Force
Set-Content (Join-Path $here 'small.md') $sample -Encoding utf8 -NoNewline
$long = 1..60 | ForEach-Object { $sample -replace '(?m)^(#+ .*)$', "`$1 (part $_)" }
Set-Content (Join-Path $here 'large.md') ($long -join "`n`n") -Encoding utf8 -NoNewline

function Close-NotepadTab($proc, $name) {
    $win = $A::FromHandle($proc.MainWindowHandle)
    $tabs = @($win.FindAll($Scope::Descendants, (New-Object System.Windows.Automation.PropertyCondition($A::ControlTypeProperty, [System.Windows.Automation.ControlType]::TabItem))))
    foreach ($tab in $tabs) {
        if ($tab.Current.Name -like "*$name*") {
            $button = $tab.FindFirst($Scope::Descendants, (New-Object System.Windows.Automation.PropertyCondition($A::ControlTypeProperty, [System.Windows.Automation.ControlType]::Button)))
            if ($button) { $button.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke(); Start-Sleep -Milliseconds 300 }
        }
    }
    $tabs.Count
}

function Measure-One($run, $app, $file) {
    $path = Join-Path $here $file
    $before = @(Get-Process -Name Notepad, rustmd -ErrorAction SilentlyContinue | ForEach-Object Id)
    $sw = [Diagnostics.Stopwatch]::StartNew()
    if ($app -eq 'RustMD') { Start-Process -FilePath $rustmd -ArgumentList "`"$path`"" }
    else { Start-Process -FilePath 'notepad.exe' -ArgumentList "`"$path`"" }
    $proc = $null
    while ($sw.ElapsedMilliseconds -lt 20000 -and -not $proc) {
        $proc = Get-Process -Name Notepad, rustmd -ErrorAction SilentlyContinue |
            Where-Object { $before -notcontains $_.Id -and $_.MainWindowTitle -like "$file*" } | Select-Object -First 1
        if (-not $proc) { Start-Sleep -Milliseconds 5 }
    }
    $ms = $sw.ElapsedMilliseconds
    if (-not $proc) { Add-Content $out "$run,$app,$file,timeout,,,"; return }
    Start-Sleep -Seconds 3
    $all = @(Get-Process -Name Notepad, rustmd -ErrorAction SilentlyContinue | Where-Object { $before -notcontains $_.Id })
    $ws = ($all | Measure-Object WorkingSet64 -Sum).Sum / 1MB
    $priv = ($all | Measure-Object PrivateMemorySize64 -Sum).Sum / 1MB
    $tabs = ''
    if ($app -eq 'Notepad') { $tabs = Close-NotepadTab $proc $file }
    $null = $proc.CloseMainWindow()
    if (-not $proc.WaitForExit(5000)) { "Warning: $app didn't close" }
    Add-Content $out ("{0},{1},{2},{3},{4:N1},{5:N1},{6}" -f $run, $app, $file, $ms, $ws, $priv, $tabs)
    Start-Sleep -Milliseconds 800
}

foreach ($run in 1..$Runs) {
    foreach ($file in 'small.md', 'large.md') {
        Measure-One $run 'RustMD' $file
        Measure-One $run 'Notepad' $file
    }
    "Run $run of $Runs done"
}
"Finished"
