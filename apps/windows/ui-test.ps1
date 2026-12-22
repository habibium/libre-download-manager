<#
.SYNOPSIS
    Drives the published app through UI Automation and saves screenshots in light and dark.
.DESCRIPTION
    Runs against an engine, state folder and pipe of its own, so regular downloads are safe. It
    switches the app theme of the current user and puts it back afterwards. Needs a desktop: do not
    touch mouse and keyboard while it runs.
.PARAMETER App
    Folder with LibreDownloadManager.exe, as published by build.ps1.
.PARAMETER Programs
    Folder with ldm-testserver.exe, and ldmd.exe unless that is next to the app.
.PARAMETER Screenshots
    Where the pictures go, and after a failure also the tree of controls.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string] $App,
    [string] $Programs = (Join-Path $PSScriptRoot '..\..\target\debug'),
    [string] $Screenshots = (Join-Path $PSScriptRoot 'artifacts\screenshots')
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Drawing, System.Windows.Forms
Add-Type -Namespace Native -Name User32 -MemberDefinition @'
[DllImport("user32")] public static extern bool SetProcessDpiAwarenessContext(IntPtr context);
[DllImport("user32")] public static extern bool SetForegroundWindow(IntPtr window);
[DllImport("user32")] public static extern IntPtr GetForegroundWindow();
[DllImport("user32")] public static extern bool ShowWindow(IntPtr window, int command);
[DllImport("user32")] public static extern bool IsIconic(IntPtr window);
[DllImport("user32")] public static extern bool MoveWindow(IntPtr window, int x, int y, int width, int height, bool repaint);
'@
# Otherwise screenshots miss a part of the window on a scaled screen.
[void][Native.User32]::SetProcessDpiAwarenessContext([IntPtr]-4)

$Automation = [System.Windows.Automation.AutomationElement]
$Types = [System.Windows.Automation.ControlType]
$Everything = [System.Windows.Automation.Condition]::TrueCondition
$PatienceSeconds = 30

$App = (Resolve-Path $App).Path
$Programs = (Resolve-Path $Programs).Path
$Executable = Join-Path $App 'LibreDownloadManager.exe'
New-Item $Screenshots -ItemType Directory -Force | Out-Null
$Screenshots = (Resolve-Path $Screenshots).Path
$Work = Join-Path ([IO.Path]::GetTempPath()) "ldm-ui-$PID"
$Downloads = Join-Path $Work 'downloads'
New-Item $Downloads -ItemType Directory -Force | Out-Null
$PipeName = "ldm-ui-test-$PID"
$Process = $null

function Write-Step([string] $Text) { Write-Host "ok    $Text" }

function Assert-That([bool] $Condition, [string] $Otherwise) {
    if (-not $Condition) { throw $Otherwise }
}

function Wait-Until([string] $What, [scriptblock] $Condition, [int] $Seconds = $PatienceSeconds) {
    $deadline = [DateTime]::UtcNow.AddSeconds($Seconds)
    while ($true) {
        $result = & $Condition
        if ($result) { return $result }
        if ([DateTime]::UtcNow -gt $deadline) { throw "Waited $Seconds s in vain for $What" }
        Start-Sleep -Milliseconds 100
    }
}

# The engine, asked directly and not through the app

function Invoke-Engine([string] $Method, $Parameters = @{}) {
    $pipe = [IO.Pipes.NamedPipeClientStream]::new('.', $PipeName, [IO.Pipes.PipeDirection]::InOut)
    try {
        $pipe.Connect(5000)
        $utf8 = [Text.UTF8Encoding]::new($false)
        $request = @{ jsonrpc = '2.0'; id = 1; method = $Method; params = $Parameters } | ConvertTo-Json -Compress -Depth 5
        $bytes = $utf8.GetBytes("$request`n")
        $pipe.Write($bytes, 0, $bytes.Length)
        $answer = [IO.StreamReader]::new($pipe, $utf8).ReadLine() | ConvertFrom-Json
        if ($answer.PSObject.Properties['error']) { throw "$Method`: $($answer.error.message)" }
        return $answer.result
    }
    finally { $pipe.Dispose() }
}

function Get-Download([string] $Name) {
    Invoke-Engine 'download.list' | ForEach-Object { $_ } | Where-Object filename -EQ $Name | Select-Object -Last 1
}

function Wait-ForState([string] $Name, [string] $State) {
    [void](Wait-Until "$Name to be $State" {
        $download = Get-Download $Name
        $download -and $download.state -eq $State
    })
}

# The app

function Get-Windows {
    # Menus are windows of their own.
    $own = [System.Windows.Automation.PropertyCondition]::new($Automation::ProcessIdProperty, $Process.Id)
    $Automation::RootElement.FindAll([System.Windows.Automation.TreeScope]::Children, $own)
}

function Find-Element([string] $Id, [string] $Name, $Type, $In) {
    $conditions = @(
        if ($Id) { [System.Windows.Automation.PropertyCondition]::new($Automation::AutomationIdProperty, $Id) }
        if ($Name) { [System.Windows.Automation.PropertyCondition]::new($Automation::NameProperty, $Name) }
        if ($Type) { [System.Windows.Automation.PropertyCondition]::new($Automation::ControlTypeProperty, $Type) }
    )
    $condition = if ($conditions.Count -gt 1) { [System.Windows.Automation.AndCondition]::new($conditions) } else { $conditions[0] }
    foreach ($root in $(if ($In) { $In } else { Get-Windows })) {
        $found = $root.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condition)
        if ($found) { return $found }
    }
}

function Wait-Element([string] $Id, [string] $Name, $Type, $In, [int] $Seconds = $PatienceSeconds) {
    Wait-Until "the element '$Id$Name'" { Find-Element -Id $Id -Name $Name -Type $Type -In $In } $Seconds
}

function Wait-NoElement([string] $Id, [string] $Name, $Type) {
    [void](Wait-Until "the element '$Id$Name' to disappear" { -not (Find-Element -Id $Id -Name $Name -Type $Type) })
}

function Invoke-Element($Element) {
    [void](Wait-Until "'$($Element.Current.Name)' to be enabled" { $Element.Current.IsEnabled })
    $Element.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
}

function Set-Text($Element, [string] $Text) {
    $Element.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).SetValue($Text)
    # The app hears of it a moment later.
    Start-Sleep -Milliseconds 300
}

function Get-Text($Element) {
    $Element.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).Current.Value
}

function Find-MenuItem([string] $Pattern) {
    $isItem = [System.Windows.Automation.PropertyCondition]::new($Automation::ControlTypeProperty, $Types::MenuItem)
    foreach ($window in Get-Windows) {
        foreach ($item in $window.FindAll([System.Windows.Automation.TreeScope]::Descendants, $isItem)) {
            if ($item.Current.Name -like $Pattern) { return $item }
        }
    }
}

function Get-MainWindow { $Automation::FromHandle($Process.MainWindowHandle) }

function Show-Window {
    [void](Wait-Until 'the window in the foreground' {
        [void][Native.User32]::SetForegroundWindow($Process.MainWindowHandle)
        [Native.User32]::GetForegroundWindow() -eq $Process.MainWindowHandle
    } 10)
}

function Send-Keys([string] $Keys) {
    Show-Window
    [System.Windows.Forms.SendKeys]::SendWait($Keys)
}

function Save-Screenshot([string] $Name) {
    # Lets animations end.
    Start-Sleep -Milliseconds 700
    $area = (Get-MainWindow).Current.BoundingRectangle
    $picture = [Drawing.Bitmap]::new([int]$area.Width, [int]$area.Height)
    $canvas = [Drawing.Graphics]::FromImage($picture)
    try {
        $canvas.CopyFromScreen([int]$area.X, [int]$area.Y, 0, 0, $picture.Size)
        $picture.Save((Join-Path $Screenshots "$Name.png"), [Drawing.Imaging.ImageFormat]::Png)
    }
    finally { $canvas.Dispose(); $picture.Dispose() }
}

function Start-App([string[]] $Arguments = @()) {
    $watch = [Diagnostics.Stopwatch]::StartNew()
    $start = @{ FilePath = $Executable; PassThru = $true }
    if ($Arguments) { $start.ArgumentList = $Arguments }
    $script:Process = Start-Process @start
    # Without it, the exit code gets lost.
    [void]$Process.Handle
    [void](Wait-Until 'the main window' {
        $Process.Refresh()
        if ($Process.HasExited) { throw "The app has stopped with exit code $($Process.ExitCode)" }
        $Process.MainWindowHandle -ne [IntPtr]::Zero
    })
    if ($Arguments) {
        [void](Wait-Element -Id 'Links')
    }
    else {
        $add = Wait-Element -Id 'AddDownload'
        [void](Wait-Until 'the connection to the engine' { $add.Current.IsEnabled })
    }
    [Math]::Round($watch.Elapsed.TotalSeconds, 1)
}

function Close-App {
    (Get-MainWindow).GetCurrentPattern([System.Windows.Automation.WindowPattern]::Pattern).Close()
    Assert-That $Process.WaitForExit(10000) 'The app is still running after its window was closed'
    Assert-That ($Process.ExitCode -eq 0) "The app ended with exit code $($Process.ExitCode)"
}

function Add-Download([string] $Link) {
    Set-Text (Wait-Element -Id 'Links') $Link
    Invoke-Element (Wait-Element -Id 'PrimaryButton')
    Wait-NoElement -Id 'Links'
}

function Get-Row([string] $Name) { Wait-Element -Name $Name -Type $Types::ListItem }

function Get-RowButton([string] $Row, [string] $Button) {
    Wait-Until "the button '$Button' of $Row" { Find-Element -Name $Button -Type $Types::Button -In (Get-Row $Row) }
}

function Set-Theme([int] $Light) {
    if (-not (Test-Path $ThemeKey)) { New-Item $ThemeKey -Force | Out-Null }
    Set-ItemProperty $ThemeKey AppsUseLightTheme $Light -Type DWord
}

function Save-Tree {
    $lines = foreach ($window in Get-Windows) {
        foreach ($element in @($window) + @($window.FindAll([System.Windows.Automation.TreeScope]::Descendants, $Everything))) {
            $current = $element.Current
            '{0} id="{1}" name="{2}" enabled={3} {4}' -f $current.ControlType.ProgrammaticName, $current.AutomationId,
                $current.Name, $current.IsEnabled, $current.BoundingRectangle
        }
    }
    $lines | Set-Content (Join-Path $Screenshots 'failure.txt')
}

$ThemeKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize'
$OldTheme = try { Get-ItemPropertyValue $ThemeKey AppsUseLightTheme } catch { $null }
$ServerLog = Join-Path $Work 'server.log'
$Server = $null
$Succeeded = $false

try {
    $env:LDM_STATE_DIR = Join-Path $Work 'state'
    $env:LDM_SOCKET = "\\.\pipe\$PipeName"
    if (-not (Test-Path (Join-Path $App 'ldmd.exe'))) {
        $env:LDM_DAEMON = Join-Path $Programs 'ldmd.exe'
    }
    $Server = Start-Process (Join-Path $Programs 'ldm-testserver.exe') '--port', '0' -PassThru -WindowStyle Hidden -RedirectStandardOutput $ServerLog
    $Index = Wait-Until 'the test server' {
        Get-Content $ServerLog -ErrorAction SilentlyContinue | Where-Object { $_ -match '^Index: (.+)/$' } | ForEach-Object { $Matches[1] }
    }
    Set-Clipboard -Value 'no link'

    # Light

    Set-Theme 1
    $seconds = Start-App
    [void](Wait-Element -Name 'No downloads')
    Write-Step "starts together with the engine in $seconds s"
    [void](Invoke-Engine 'settings.update' @{ download_dir = $Downloads })
    Save-Screenshot 'light-empty'

    Send-Keys '^n'
    [void](Wait-Element -Id 'Links')
    Set-Text (Wait-Element -Id 'Links') "$Index/slow.bin"
    # The header of the expander can carry the same id, but only the expander can expand.
    $pattern = $null
    [void](Wait-Until 'the options to expand' {
        $options = [System.Windows.Automation.PropertyCondition]::new($Automation::AutomationIdProperty, 'MoreOptions')
        foreach ($element in (Get-MainWindow).FindAll([System.Windows.Automation.TreeScope]::Descendants, $options)) {
            if ($element.TryGetCurrentPattern([System.Windows.Automation.ExpandCollapsePattern]::Pattern, [ref] $pattern)) {
                $pattern.Expand()
                return $true
            }
        }
    })
    [void](Wait-Element -Id 'StartPaused')
    Save-Screenshot 'light-add'
    Add-Download "$Index/slow.bin"
    [void](Get-Row 'slow.bin')
    Wait-ForState 'slow.bin' 'downloading'
    # Keeps it from finishing before the test is done with it.
    [void](Invoke-Engine 'download.set_speed_limit' @{ id = (Get-Download 'slow.bin').id; speed_limit = 200000 })
    Save-Screenshot 'light-list'
    Write-Step 'adds a download'

    Invoke-Element (Get-RowButton 'slow.bin' 'Pause')
    Wait-ForState 'slow.bin' 'paused'
    $resume = Get-RowButton 'slow.bin' 'Resume'
    Save-Screenshot 'light-paused'
    Write-Step 'pauses'

    Invoke-Element (Get-RowButton 'slow.bin' 'More actions')
    [void](Wait-Element -Name 'Copy link' -Type $Types::MenuItem)
    Save-Screenshot 'light-menu'
    [System.Windows.Forms.SendKeys]::SendWait('{ESC}')
    Wait-NoElement -Name 'Copy link' -Type $Types::MenuItem
    Write-Step 'opens the menu of a download'

    Invoke-Element (Get-RowButton 'slow.bin' 'More actions')
    Invoke-Element (Wait-Until 'the entry to limit the speed' { Find-MenuItem 'Limit speed*' })
    $maximum = Wait-Element -Id 'MaximumSpeed'
    Assert-That ((Get-Text $maximum) -eq '200.0 kB/s') "The dialog shows the limit '$(Get-Text $maximum)'"
    Set-Text $maximum '150k'
    Save-Screenshot 'light-limit'
    Invoke-Element (Wait-Element -Id 'PrimaryButton')
    [void](Wait-Until 'the new speed limit' { (Get-Download 'slow.bin').speed_limit -eq 150000 })
    Write-Step 'limits the speed of a download'

    Invoke-Element $resume
    Wait-ForState 'slow.bin' 'downloading'
    Write-Step 'resumes'

    Invoke-Element (Wait-Element -Id 'AddDownload')
    Set-Text (Wait-Element -Id 'Links') 'ftp://example.com/file'
    Invoke-Element (Wait-Element -Id 'PrimaryButton')
    [void](Wait-Element -Id 'AddError')
    Save-Screenshot 'light-add-error'
    Add-Download "$Index/small.bin`r$Index/error-404.bin"
    Wait-ForState 'small.bin' 'completed'
    [void](Get-RowButton 'small.bin' 'Show in Explorer')
    Wait-ForState 'error-404.bin' 'failed'
    [void](Get-RowButton 'error-404.bin' 'Retry')
    Assert-That ((Get-Item (Join-Path $Downloads 'small.bin')).Length -eq 20000) 'small.bin has the wrong size'
    Save-Screenshot 'light-finished'
    Write-Step 'refuses a bad link, and adds several good ones that finish or fail'

    $search = Wait-Element -Type $Types::Edit -In (Wait-Element -Id 'Search')
    Set-Text $search 'SMALL'
    Wait-NoElement -Name 'slow.bin' -Type $Types::ListItem
    [void](Get-Row 'small.bin')
    Set-Text $search 'nothing like it'
    [void](Wait-Element -Name 'No results found')
    Set-Text $search ''
    [void](Get-Row 'slow.bin')
    $select = [System.Windows.Automation.SelectionItemPattern]::Pattern
    (Wait-Element -Name 'Finished').GetCurrentPattern($select).Select()
    Wait-NoElement -Name 'slow.bin' -Type $Types::ListItem
    (Wait-Element -Name 'All').GetCurrentPattern($select).Select()
    [void](Get-Row 'slow.bin')
    Write-Step 'searches and filters'

    Set-Clipboard -Value "$Index/plain.bin"
    Send-Keys '^n'
    $links = Wait-Element -Id 'Links'
    [void](Wait-Until 'the link from the clipboard' { (Get-Text $links) -eq "$Index/plain.bin" })
    Invoke-Element (Wait-Element -Id 'CloseButton')
    Wait-NoElement -Id 'Links'
    Set-Clipboard -Value 'no link'
    Write-Step 'offers the link in the clipboard'

    [void][Native.User32]::ShowWindow($Process.MainWindowHandle, 6)
    [void](Wait-Until 'the window to be minimized' { [Native.User32]::IsIconic($Process.MainWindowHandle) })
    $second = Start-Process $Executable "$Index/plain.bin" -PassThru
    Assert-That $second.WaitForExit(15000) 'A second start does not hand over to the first window'
    [void](Wait-Until 'the window to come back' { -not [Native.User32]::IsIconic($Process.MainWindowHandle) })
    [void](Wait-Element -Id 'Links')
    Invoke-Element (Wait-Element -Id 'PrimaryButton')
    Wait-NoElement -Id 'Links'
    [void](Get-Row 'plain.bin')
    Write-Step 'a second start brings back the window and hands over its link'

    Send-Keys '^,'
    $number = Wait-Element -Id 'MaxConcurrent'
    Save-Screenshot 'light-settings'
    $number.GetCurrentPattern([System.Windows.Automation.RangeValuePattern]::Pattern).SetValue(5)
    [void](Wait-Until 'the engine to hear of the setting' { (Invoke-Engine 'settings.get').max_concurrent -eq 5 })
    Send-Keys '%{LEFT}'
    [void](Get-Row 'slow.bin')
    Write-Step 'changes a setting'

    [void](Invoke-Engine 'download.pause' @{ id = (Get-Download 'slow.bin').id })
    $first = (Invoke-Engine 'engine.info').pid
    Stop-Process -Id $first -Force
    [void](Wait-Until 'another engine' { try { (Invoke-Engine 'engine.info').pid -ne $first } catch { $false } })
    [void](Get-RowButton 'slow.bin' 'Resume')
    [void](Wait-Until 'the connection to the new engine' { (Wait-Element -Id 'AddDownload').Current.IsEnabled })
    Write-Step 'recovers from a crash of the engine'

    [void](Invoke-Engine 'engine.shutdown')
    $again = Wait-Element -Name 'Start again' -Type $Types::Button
    Save-Screenshot 'light-stopped'
    Invoke-Element $again
    Wait-NoElement -Name 'Start again' -Type $Types::Button
    [void](Invoke-Engine 'engine.info')
    Write-Step 'starts the engine again after it was stopped'

    $area = (Get-MainWindow).Current.BoundingRectangle
    [void][Native.User32]::MoveWindow($Process.MainWindowHandle, 0, 0, 380, 600, $true)
    Save-Screenshot 'light-narrow'
    [void][Native.User32]::MoveWindow($Process.MainWindowHandle, $area.X, $area.Y, $area.Width, $area.Height, $true)

    Invoke-Element (Get-RowButton 'slow.bin' 'Resume')
    Wait-ForState 'slow.bin' 'downloading'
    $Process.Refresh()
    Write-Host ('      memory: {0:N0} MB private, {1:N0} MB working set' -f ($Process.PrivateMemorySize64 / 1MB), ($Process.WorkingSet64 / 1MB))
    Close-App
    $download = Get-Download 'slow.bin'
    Assert-That ($download.state -eq 'downloading') 'The download did not go on without the window'
    [void](Invoke-Engine 'download.set_speed_limit' @{ id = $download.id; speed_limit = 0 })
    Wait-ForState 'slow.bin' 'completed'
    Assert-That ((Get-Item (Join-Path $Downloads 'slow.bin')).Length -eq 30000000) 'slow.bin has the wrong size'
    Write-Step 'finishes a download after the window was closed'

    # Dark

    Set-Theme 0
    # The engine is running already, so its answer can come before the window is complete.
    [void](Start-App "$Index/plain.bin")
    Assert-That ((Get-Text (Wait-Element -Id 'Links')) -eq "$Index/plain.bin") 'The link of the first start is missing'
    Save-Screenshot 'dark-add'
    Invoke-Element (Wait-Element -Id 'CloseButton')
    Wait-NoElement -Id 'Links'
    [void](Get-Row 'slow.bin')
    Save-Screenshot 'dark-list'
    Send-Keys '^,'
    [void](Wait-Element -Id 'MaxConcurrent')
    Save-Screenshot 'dark-settings'
    Close-App
    Write-Step 'starts with a link, in dark'
    $Succeeded = $true
}
catch {
    Write-Host "FAIL  $($_.Exception.Message)"
    Write-Host $_.ScriptStackTrace
    try { Save-Screenshot 'failure'; Save-Tree } catch { Write-Host "      no picture of the failure: $($_.Exception.Message)" }
}
finally {
    if ($null -ne $OldTheme) { Set-Theme $OldTheme } else { Remove-ItemProperty $ThemeKey AppsUseLightTheme -ErrorAction SilentlyContinue }
    if ($Process -and -not $Process.HasExited) { Stop-Process $Process -Force }
    try { [void](Invoke-Engine 'engine.shutdown') } catch { Write-Host '      the engine was not running any more' }
    if ($Server) { Stop-Process $Server -Force }
    if (-not $Succeeded) {
        Get-Content (Join-Path $Work 'state\engine.log') -ErrorAction SilentlyContinue | Select-Object -Last 20 | ForEach-Object { Write-Host "      engine: $_" }
    }
    Start-Sleep -Milliseconds 500
    Remove-Item $Work -Recurse -Force -ErrorAction SilentlyContinue
}
if (-not $Succeeded) { exit 1 }
