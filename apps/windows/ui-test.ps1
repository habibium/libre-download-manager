<#
.SYNOPSIS
    Drives the published app through UI Automation and saves screenshots in light and dark, narrow and wide.
.DESCRIPTION
    Runs against an engine, state folder and pipe of its own, so regular downloads are safe. It
    switches the app theme of the current user and puts it back afterwards. Needs a desktop: do not
    touch mouse and keyboard while it runs.
.PARAMETER App
    Folder with LibreDownloadManager.exe, as published by build.ps1.
.PARAMETER Programs
    Folder with ldm-testserver.exe, ldm-demo.exe and examples\offer.exe, and ldmd.exe unless that is next
    to the app.
.PARAMETER Screenshots
    Where the pictures go, and after a failure also the tree of controls.
.PARAMETER HighContrast
    Also takes pictures in high contrast. The whole desktop changes its colours for a moment.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string] $App,
    [string] $Programs = (Join-Path $PSScriptRoot '..\..\target\debug'),
    [string] $Screenshots = (Join-Path $PSScriptRoot 'artifacts\screenshots'),
    [switch] $HighContrast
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
[DllImport("user32")] public static extern uint GetDpiForWindow(IntPtr window);
[StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
public struct Contrast { public int Size; public int Flags; public IntPtr Scheme; }
[DllImport("user32", CharSet = CharSet.Unicode)]
public static extern bool SystemParametersInfoW(int action, int size, ref Contrast contrast, int change);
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
$Selection = [System.Windows.Automation.SelectionItemPattern]::Pattern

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

# An entry of a menu with a mark is chosen in another way than one without.
function Select-MenuItem($Element) {
    $pattern = $null
    if ($Element.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref] $pattern)) { $pattern.Invoke() }
    elseif ($Element.TryGetCurrentPattern($Selection, [ref] $pattern)) { $pattern.Select() }
    else { $Element.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern).Toggle() }
}

function Set-Text($Element, [string] $Text) {
    $Element.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).SetValue($Text)
    # The app hears of it a moment later.
    Start-Sleep -Milliseconds 300
}

function Get-Text($Element) {
    # A number and its unit are joined by a space that does not break.
    $Element.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).Current.Value.Replace([char]0xA0, ' ')
}

function Find-Like([string] $Pattern, $Type) {
    $isWanted = [System.Windows.Automation.PropertyCondition]::new($Automation::ControlTypeProperty, $Type)
    foreach ($window in Get-Windows) {
        foreach ($element in $window.FindAll([System.Windows.Automation.TreeScope]::Descendants, $isWanted)) {
            if ($element.Current.Name -like $Pattern) { return $element }
        }
    }
}

# In units of 1/96 inch, as in the design. The screen may be smaller.
function Set-WindowSize([int] $Width, [int] $Height) {
    $scale = [Native.User32]::GetDpiForWindow($Process.MainWindowHandle) / 96
    $screen = [System.Windows.Forms.Screen]::PrimaryScreen.WorkingArea
    [void][Native.User32]::MoveWindow($Process.MainWindowHandle, $screen.X, $screen.Y,
        [Math]::Min([int]($Width * $scale), $screen.Width), [Math]::Min([int]($Height * $scale), $screen.Height), $true)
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
    # The app takes no shortcuts while a dialog is on its way out.
    Start-Sleep -Milliseconds 700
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

# UI Automation knows where something would be, even if the window cuts it off.
function Assert-InWindow($Element) {
    $area = $Element.Current.BoundingRectangle
    $window = $Automation::FromHandle($Process.MainWindowHandle).Current.BoundingRectangle
    Assert-That ($area.Left -ge $window.Left -and $area.Right -le $window.Right) "'$($Element.Current.AutomationId)' from $($area.Left) to $($area.Right) is outside of the window from $($window.Left) to $($window.Right)"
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

function Select-Row([string] $Name) {
    (Get-Row $Name).GetCurrentPattern($Selection).Select()
}

# Where the details have no room next to the list, they are not in the tree.
function Wait-Details([string] $Name) {
    [void](Wait-Until "the details of $Name" {
        $title = Find-Element -Id 'DetailsTitle'
        $title -and $title.Current.Name -eq $Name
    })
}

function Move-Details([double] $Percent) {
    $pattern = [System.Windows.Automation.ScrollPattern]
    $scroll = Wait-Until 'the details to have more than fits' {
        $found = (Wait-Element -Id 'Details').GetCurrentPattern($pattern::Pattern)
        if ($found.Current.VerticallyScrollable) { $found }
    }
    $scroll.SetScrollPercent($pattern::NoScroll, $Percent)
}

function Save-Dialog([string] $Name, [string] $Id) {
    [void](Wait-Element -Id $Id)
    Save-Screenshot $Name
}

# The entries of the menu in the toolbar are only there while it is open.
function Open-Overflow {
    Invoke-Element (Wait-Element -Id 'MoreButton')
    [void](Wait-Element -Id 'SlowMode')
}

function Move-Settings([double] $Percent) {
    $pattern = [System.Windows.Automation.ScrollPattern]
    (Wait-Element -Name 'Settings' -Type $Types::Pane).GetCurrentPattern($pattern::Pattern).SetScrollPercent($pattern::NoScroll, $Percent)
}

function Switch-Element([string] $Id) {
    (Wait-Element -Id $Id).GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern).Toggle()
}

function Expand-Element([string] $Id) {
    # The header of the expander can carry the same id, but only the expander can expand.
    [void](Wait-Until "'$Id' to expand" {
        $pattern = $null
        $condition = [System.Windows.Automation.PropertyCondition]::new($Automation::AutomationIdProperty, $Id)
        foreach ($element in (Get-MainWindow).FindAll([System.Windows.Automation.TreeScope]::Descendants, $condition)) {
            if ($element.TryGetCurrentPattern([System.Windows.Automation.ExpandCollapsePattern]::Pattern, [ref] $pattern)) {
                $pattern.Expand()
                return $true
            }
        }
    })
}

function Get-RowButton([string] $Row, [string] $Button) {
    Wait-Until "the button '$Button' of $Row" { Find-Element -Name $Button -Type $Types::Button -In (Get-Row $Row) }
}

function Set-Theme([int] $Light) {
    if (-not (Test-Path $ThemeKey)) { New-Item $ThemeKey -Force | Out-Null }
    Set-ItemProperty $ThemeKey AppsUseLightTheme $Light -Type DWord
}

function Set-HighContrast([bool] $On) {
    $contrast = [Native.User32+Contrast]::new()
    $contrast.Size = [Runtime.InteropServices.Marshal]::SizeOf($contrast)
    $get, $set, $isOn, $tellEverybody = 0x42, 0x43, 1, 2
    [void][Native.User32]::SystemParametersInfoW($get, $contrast.Size, [ref] $contrast, 0)
    if ([bool]($contrast.Flags -band $isOn) -eq $On) { return }
    $contrast.Flags = $contrast.Flags -bxor $isOn
    [void][Native.User32]::SystemParametersInfoW($set, $contrast.Size, [ref] $contrast, $tellEverybody)
    # Windows loads another theme, which says nothing when it is done.
    Start-Sleep -Seconds 5
}

# Takes the place of the engine for the next start of the app.
function Start-Demo([string] $Scene) {
    if ($script:Demo -and -not $Demo.HasExited) { Stop-Process $Demo -Force }
    $script:PipeName = "ldm-ui-test-$PID-$Scene-$([Environment]::TickCount)"
    $env:LDM_SOCKET = "\\.\pipe\$PipeName"
    $env:LDM_STATE_DIR = Join-Path $Work "demo-$PipeName"
    $script:Demo = Start-Process (Join-Path $Programs 'ldm-demo.exe') $Scene -PassThru -WindowStyle Hidden
    [void](Wait-Until 'the engine that pretends' { try { Invoke-Engine 'engine.info' } catch { $false } })
}

function Save-Tree {
    $lines = foreach ($window in Get-Windows) {
        foreach ($element in @($window) + @($window.FindAll([System.Windows.Automation.TreeScope]::Descendants, $Everything))) {
            $current = $element.Current
            $kind = if ($current.ControlType) { $current.ControlType.ProgrammaticName } else { 'unknown' }
            '{0} id="{1}" name="{2}" enabled={3} {4}' -f $kind, $current.AutomationId,
                $current.Name, $current.IsEnabled, $current.BoundingRectangle
        }
    }
    $lines | Set-Content (Join-Path $Screenshots 'failure.txt')
}

$ThemeKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize'
$OldTheme = try { Get-ItemPropertyValue $ThemeKey AppsUseLightTheme } catch { $null }
$ServerLog = Join-Path $Work 'server.log'
$Server = $null
$Offer = $null
$Demo = $null
$Succeeded = $false

# A wide window does not fit on the screen of a build server.
if ($env:CI -and (Get-Command Set-DisplayResolution -ErrorAction SilentlyContinue)) {
    try { Set-DisplayResolution -Width 1920 -Height 1080 -Force }
    catch { Write-Host "      the screen keeps its size: $($_.Exception.Message)" }
}

try {
    # Nobody outside of this computer hears of the torrents. PowerShell would drop an empty list.
    $env:LDM_TORRENT_NODES = ','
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
    Expand-Element 'MoreOptions'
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
    Invoke-Element (Wait-Until 'the entry to limit the speed' { Find-Like 'Limit speed*' $Types::MenuItem })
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
    Set-Text (Wait-Element -Id 'Links') 'gopher://example.com/file'
    Invoke-Element (Wait-Element -Id 'PrimaryButton')
    [void](Wait-Element -Id 'AddError')
    Save-Screenshot 'light-add-error'
    Add-Download "$Index/small.bin`r$Index/error-404.bin"
    Wait-ForState 'small.bin' 'completed'
    [void](Get-RowButton 'small.bin' 'Show in Explorer')
    Wait-ForState 'error-404.bin' 'failed'
    # Which of them depends on whether the engine thinks that another link helps.
    [void](Wait-Until 'a remedy for error-404.bin' {
        foreach ($remedy in 'Open in browser', 'Enter new link…') {
            Find-Element -Name $remedy -Type $Types::Button -In (Get-Row 'error-404.bin')
        }
    })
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
    (Wait-Element -Id 'FilterFinished').GetCurrentPattern($Selection).Select()
    Wait-NoElement -Name 'slow.bin' -Type $Types::ListItem
    (Wait-Element -Id 'FilterAll').GetCurrentPattern($Selection).Select()
    [void](Get-Row 'slow.bin')
    Write-Step 'searches and filters'

    Select-Row 'error-404.bin'
    Wait-Details 'error-404.bin'
    [void](Wait-Element -Name 'Retry' -Type $Types::Button -In (Wait-Element -Id 'Details'))
    Save-Screenshot 'light-problem'
    Write-Step 'explains a failure'

    (Get-Row 'slow.bin').SetFocus()
    Send-Keys '{ADD}'
    [void](Wait-Until 'a high priority' { (Get-Download 'slow.bin').priority -eq 'high' })
    Send-Keys '{SUBTRACT}'
    [void](Wait-Until 'a normal priority' { (Get-Download 'slow.bin').priority -eq 'normal' })
    Send-Keys '{ENTER}'
    Wait-ForState 'slow.bin' 'paused'
    Send-Keys '{ENTER}'
    Wait-ForState 'slow.bin' 'downloading'
    Write-Step 'changes the priority, pauses and resumes by keyboard'

    Select-Row 'small.bin'
    (Get-Row 'error-404.bin').GetCurrentPattern($Selection).AddToSelection()
    $remove = Wait-Element -Id 'RemoveChosen'
    Save-Screenshot 'light-several'
    Invoke-Element $remove
    # Within the few seconds in which it can be undone.
    Invoke-Element (Wait-Element -Id 'NoticeAction' -Seconds 8)
    [void](Get-Row 'small.bin')
    [void](Get-Row 'error-404.bin')
    Assert-That ([bool](Get-Download 'small.bin')) 'The engine has removed a download before the time to undo was over'
    Select-Row 'error-404.bin'
    (Get-Row 'error-404.bin').SetFocus()
    Send-Keys '{DELETE}'
    Wait-NoElement -Name 'error-404.bin' -Type $Types::ListItem
    [void](Wait-Until 'the engine to forget the download' { -not (Get-Download 'error-404.bin') })
    Write-Step 'removes several downloads, brings them back, and removes one for good'

    Invoke-Element (Wait-Element -Id 'AddDownload')
    Set-Text (Wait-Element -Id 'Links') "$Index/mirrored.bin"
    Expand-Element 'MoreOptions'
    Set-Text (Wait-Element -Id 'Checksum') '12345'
    [void](Wait-Until 'the button to be disabled' { -not (Wait-Element -Id 'PrimaryButton').Current.IsEnabled })
    Save-Screenshot 'light-add-options'
    Set-Text (Wait-Element -Id 'Checksum') ''
    Set-Text (Wait-Element -Id 'Mirrors') "$Index/mirror-a.bin`r$Index/mirror-b.bin"
    Invoke-Element (Wait-Element -Id 'PrimaryButton')
    Wait-NoElement -Id 'Links'
    [void](Get-Row 'mirrored.bin')
    $mirrored = (Get-Download 'mirrored.bin').id
    [void](Wait-Until 'a mirror to help' {
        $sources = (Invoke-Engine 'download.details' @{ id = $mirrored }).sources
        @($sources | Where-Object downloaded -GT 0).Count -gt 1
    })
    Wait-Details 'mirrored.bin'
    [void](Wait-Element -Id 'SpeedChart')
    Save-Screenshot 'light-details'
    [void](Invoke-Engine 'download.set_speed_limit' @{ id = $mirrored; speed_limit = 0 })
    Wait-ForState 'mirrored.bin' 'completed'
    Write-Step 'refuses a wrong checksum, and loads one file from several servers'

    $offerLog = Join-Path $Work 'offer.log'
    $Offer = Start-Process (Join-Path $Programs 'examples\offer.exe') '0' -PassThru -WindowStyle Hidden -RedirectStandardOutput $offerLog
    $torrent = Wait-Until 'somebody who offers a torrent' {
        Get-Content $offerLog -ErrorAction SilentlyContinue | Where-Object { $_ -match '^http.+/folder\.torrent$' }
    }
    Invoke-Element (Wait-Element -Id 'AddDownload')
    Set-Text (Wait-Element -Id 'Links') $torrent
    $talks = Wait-Until 'the files of the torrent' { Find-Like 'Talks,*' $Types::CheckBox }
    $talks.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern).Toggle()
    Save-Screenshot 'light-add-torrent'
    Invoke-Element (Wait-Element -Id 'PrimaryButton')
    Wait-NoElement -Id 'Links'
    $folder = 'Conference 2026'
    Wait-ForState $folder 'seeding'
    Assert-That ((Get-Item (Join-Path $Downloads "$folder\readme.txt")).Length -eq 2000) 'readme.txt has the wrong size'
    Assert-That (-not (Test-Path (Join-Path $Downloads "$folder\Talks"))) 'Files that were not chosen are there'
    Wait-Details $folder
    Save-Screenshot 'light-torrent'
    Invoke-Element (Get-RowButton $folder 'Stop seeding')
    Wait-ForState $folder 'completed'
    Write-Step 'fetches the chosen files of a torrent, and stops sending them'

    Send-Keys '^2'
    [void](Wait-Element -Id 'DaysChart')
    Send-Keys '%{LEFT}'
    [void](Get-Row 'slow.bin')
    Write-Step 'shows the statistics'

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
    Assert-InWindow $number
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

    Set-WindowSize 380 600
    Save-Screenshot 'light-narrow'
    Set-WindowSize 1120 740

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
    [void](Invoke-Engine 'engine.shutdown')
    Write-Step 'starts with a link, in dark'

    # With an engine that only pretends, because torrents need other people and statistics a month

    Start-Demo 'everyday'
    [void](Start-App)
    Set-WindowSize 1280 860
    Select-Row 'blender-5.1.0-linux-x64.tar.xz'
    Wait-Details 'blender-5.1.0-linux-x64.tar.xz'
    [void](Wait-Element -Id 'PartsChart')
    Save-Screenshot 'dark-demo-details'
    Move-Details 50
    Save-Screenshot 'dark-demo-sources'
    Write-Step 'shows speed, parts and sources'

    Select-Row 'Big Buck Bunny'
    Wait-Details 'Big Buck Bunny'
    $file = Wait-Until 'the files of the torrent' { Find-Like 'readme.txt,*' $Types::CheckBox }
    Move-Details 60
    Save-Screenshot 'dark-demo-torrent'
    $file.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern).Toggle()
    $torrent = (Get-Download 'Big Buck Bunny').id
    [void](Wait-Until 'the engine to leave out a file' {
        (Invoke-Engine 'download.details' @{ id = $torrent }).torrent.files |
            Where-Object { $_.path -like '*readme.txt' -and -not $_.selected }
    })
    Write-Step 'shows a torrent and chooses its files'

    Invoke-Element (Wait-Element -Id 'OpenStatistics')
    $days = Wait-Element -Id 'DaysChart'
    Save-Screenshot 'dark-demo-statistics'
    Assert-InWindow $days
    Send-Keys '%{LEFT}'
    [void](Get-Row 'Big Buck Bunny')

    $second = Start-Process $Executable "magnet:?xt=urn:btih:$('ab' * 20)&dn=Big+Buck+Bunny" -PassThru
    Assert-That $second.WaitForExit(15000) 'A second start with a magnet link does not hand over to the first window'
    [void](Wait-Element -Id 'Links')
    [void](Wait-Element -Id 'AllFiles')
    Save-Screenshot 'dark-demo-add-torrent'
    Invoke-Element (Wait-Element -Id 'CloseButton')
    Wait-NoElement -Id 'Links'
    Write-Step 'takes a magnet link and lists its files'

    # Videos, links and plans

    Set-Clipboard -Value 'no link'
    Send-Keys '^n'
    Set-Text (Wait-Element -Id 'Links') 'https://youtu.be/bunny'
    [void](Wait-Element -Id 'VideoTitle')
    Expand-Element 'Subtitles'
    Save-Screenshot 'dark-demo-add-video'
    Expand-Element 'Quality'
    $quality = Wait-Until 'a quality' { Find-Like '1080p*' $Types::ListItem }
    Save-Screenshot 'dark-demo-video-qualities'
    $quality.GetCurrentPattern($Selection).Select()
    Invoke-Element (Wait-Element -Id 'PrimaryButton')
    # Another download of the scene comes from the same page.
    Save-Dialog 'dark-demo-known' 'AddAgain'
    Invoke-Element (Wait-Element -Id 'AddAgain')
    Wait-NoElement -Id 'Links'
    $video = 'Big Buck Bunny.mp4'
    Wait-Details $video
    Assert-That ((Get-Download $video).kind -eq 'media') 'The video was added as a file'
    [void](Wait-Element -Name '1080p60')
    Move-Details 100
    Save-Screenshot 'dark-demo-video'
    Write-Step 'adds a video in the chosen quality, and asks because it is in the list already'

    Send-Keys '^n'
    Set-Text (Wait-Element -Id 'Links') 'https://youtu.be/list'
    [void](Wait-Element -Name 'All 24 videos')
    Save-Screenshot 'dark-demo-playlist'
    Set-Text (Wait-Element -Id 'Links') 'https://example.org/scan-[001-120].jpg'
    [void](Wait-Element -Name 'All 120 links')
    Expand-Element 'FoundLinks'
    [void](Wait-Until 'the first link of the pattern' { Find-Like 'scan-001.jpg,*' $Types::CheckBox })
    Save-Screenshot 'dark-demo-pattern'
    Set-Text (Wait-Element -Id 'Links') 'https://example.org/scan.jpg'
    Expand-Element 'MoreOptions'
    Switch-Element 'StartLater'
    Save-Dialog 'dark-demo-start-later' 'StartDay'
    Invoke-Element (Wait-Element -Id 'CloseButton')
    Wait-NoElement -Id 'Links'
    Write-Step 'shows playlists, patterns and a time to start'

    Send-Keys '^l'
    Set-Text (Wait-Element -Id 'PageAddress') 'https://example.org/course'
    Invoke-Element (Wait-Element -Id 'FindLinks')
    $handbook = Wait-Until 'the links on the page' { Find-Like 'handbook.pdf,*' $Types::CheckBox }
    $handbook.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern).Toggle()
    [void](Wait-Element -Name 'Add 1 download' -Type $Types::Button)
    Save-Screenshot 'dark-demo-page'
    Invoke-Element (Wait-Element -Id 'CloseButton')
    Wait-NoElement -Id 'PageAddress'
    Write-Step 'lists the links on a page'

    Set-Clipboard -Value 'https://example.org/copied.zip'
    [void][Native.User32]::ShowWindow($Process.MainWindowHandle, 6)
    [void][Native.User32]::ShowWindow($Process.MainWindowHandle, 9)
    Show-Window
    Save-Dialog 'dark-demo-clipboard' 'AddFromClipboard'
    Invoke-Element (Wait-Element -Id 'AddFromClipboard')
    Assert-That ((Get-Text (Wait-Element -Id 'Links')) -eq 'https://example.org/copied.zip') 'The dialog lacks the link from the clipboard'
    Invoke-Element (Wait-Element -Id 'CloseButton')
    Wait-NoElement -Id 'Links'
    Set-Clipboard -Value 'no link'
    Write-Step 'offers a link that was copied elsewhere'

    [void](Invoke-Engine 'engine.when_done' @{ action = 'shut_down' })
    Save-Dialog 'dark-demo-countdown' 'CancelCountdown'
    Invoke-Element (Wait-Element -Id 'CancelCountdown')
    Wait-NoElement -Id 'CancelCountdown'
    Open-Overflow
    Save-Screenshot 'dark-demo-overflow'
    Switch-Element 'SlowMode'
    [void](Wait-Until 'the slow mode' { (Invoke-Engine 'settings.get').slow_now })
    [System.Windows.Forms.SendKeys]::SendWait('{ESC}')
    Save-Dialog 'dark-demo-slow' 'EndSlowMode'
    Invoke-Element (Wait-Element -Id 'EndSlowMode')
    [void](Wait-Until 'the end of the slow mode' { -not (Invoke-Engine 'settings.get').slow_now })
    Write-Step 'counts down, and is slow only when asked'

    Expand-Element 'Categories'
    $archives = Wait-Until 'the category' { Find-Like 'Archives *' $Types::MenuItem }
    Save-Screenshot 'dark-demo-categories'
    Select-MenuItem $archives
    Wait-NoElement -Name 'Big Buck Bunny' -Type $Types::ListItem
    [void](Get-Row 'icon set.zip')
    Expand-Element 'Categories'
    Select-MenuItem (Wait-Element -Name 'All types' -Type $Types::MenuItem)
    [void](Get-Row 'Big Buck Bunny')
    Write-Step 'filters by category'

    (Get-Row 'budget 2026.xlsx').SetFocus()
    Send-Keys '{F2}'
    $name = Wait-Element -Id 'Answer'
    Save-Screenshot 'dark-demo-rename'
    Set-Text $name 'budget 2027.xlsx'
    Invoke-Element (Wait-Element -Id 'PrimaryButton')
    [void](Get-Row 'budget 2027.xlsx')
    [void](Get-RowButton 'Invoice archive.zip' 'Get new link')
    [void](Get-RowButton 'results' 'Look for a video')
    [void](Get-RowButton 'nightly image.img.xz' 'Start now')
    Select-Row 'Invoice archive.zip'
    Wait-Details 'Invoice archive.zip'
    Save-Screenshot 'dark-demo-new-link'
    Write-Step 'renames, and offers what helps'

    Send-Keys '^,'
    Expand-Element 'CategoryList'
    foreach ($id in 'SlowHours', 'DownloadHours') { Switch-Element $id }
    foreach ($percent in 0, 25, 50, 75, 100) {
        Move-Settings $percent
        Save-Screenshot "dark-demo-settings-$percent"
    }
    Move-Settings 0
    Invoke-Element (Wait-Element -Id 'AddCategory')
    Save-Dialog 'dark-demo-category' 'CategoryName'
    Invoke-Element (Wait-Element -Id 'CloseButton')
    Wait-NoElement -Id 'CategoryName'
    Invoke-Element (Wait-Element -Id 'AddLogin')
    Save-Dialog 'dark-demo-login' 'LoginSite'
    Invoke-Element (Wait-Element -Id 'CloseButton')
    Wait-NoElement -Id 'LoginSite'
    foreach ($id in 'SlowHours', 'DownloadHours') { Switch-Element $id }
    Set-WindowSize 400 760
    foreach ($percent in 0, 30, 60, 90) {
        Move-Settings $percent
        Save-Screenshot "dark-demo-narrow-settings-$percent"
    }
    Send-Keys '%{LEFT}'
    Write-Step 'has all settings in wide and narrow windows'

    Set-WindowSize 400 760
    Send-Keys '^n'
    Set-Text (Wait-Element -Id 'Links') 'https://youtu.be/bunny'
    Save-Dialog 'dark-demo-narrow-video' 'VideoTitle'
    Invoke-Element (Wait-Element -Id 'CloseButton')
    Wait-NoElement -Id 'Links'
    Save-Screenshot 'dark-demo-narrow-list'
    (Get-Row 'Big Buck Bunny').SetFocus()
    Send-Keys '%{ENTER}'
    Wait-Details 'Big Buck Bunny'
    Save-Screenshot 'dark-demo-narrow-details'
    Send-Keys '%{LEFT}'
    [void](Get-Row 'Big Buck Bunny')
    Close-App
    Write-Step 'has details in place of the list in a narrow window'

    # This scene starts without the programs for videos.
    Set-Theme 1
    Start-Demo 'empty'
    [void](Start-App 'https://youtu.be/bunny')
    [void](Wait-Element -Id 'ToolsInvitation')
    Save-Dialog 'light-demo-tools' 'GetTools'
    Invoke-Element (Wait-Element -Id 'GetTools')
    [void](Wait-Element -Name 'Getting the programs')
    Save-Screenshot 'light-demo-getting-tools'
    [void](Wait-Element -Id 'VideoTitle')
    Save-Screenshot 'light-demo-add-video'
    Close-App
    Write-Step 'gets the programs for videos when asked, and then shows the video'

    foreach ($scene in 'extreme', 'failed', 'many') {
        Start-Demo $scene
        [void](Start-App)
        Set-WindowSize 1280 860
        Wait-Until 'a row' { Find-Element -Type $Types::ListItem -In (Wait-Element -Id 'Downloads') } | Out-Null
        [void](Wait-Element -Id 'DetailsTitle')
        Save-Screenshot "light-demo-$scene"
        Set-WindowSize 400 760
        Save-Screenshot "light-demo-$scene-narrow"
        $Process.Refresh()
        Write-Host ('      memory with "{0}": {1:N0} MB private' -f $scene, ($Process.PrivateMemorySize64 / 1MB))
        Close-App
        Write-Step "shows the scene '$scene'"
    }

    if ($HighContrast) {
        Start-Demo 'everyday'
        Set-HighContrast $true
        [void](Start-App)
        Set-WindowSize 1280 860
        [void](Wait-Element -Id 'PartsChart')
        Save-Screenshot 'contrast-demo-details'
        Send-Keys '^n'
        Set-Text (Wait-Element -Id 'Links') 'https://youtu.be/bunny'
        Save-Dialog 'contrast-demo-add-video' 'VideoTitle'
        Invoke-Element (Wait-Element -Id 'CloseButton')
        Wait-NoElement -Id 'Links'
        Send-Keys '^,'
        Save-Dialog 'contrast-demo-settings' 'SortIntoFolders'
        Send-Keys '%{LEFT}'
        Send-Keys '^2'
        [void](Wait-Element -Id 'DaysChart')
        Save-Screenshot 'contrast-demo-statistics'
        Close-App
        Write-Step 'has high contrast'
    }
    $Succeeded = $true
}
catch {
    Write-Host "FAIL  $($_.Exception.Message)"
    Write-Host $_.ScriptStackTrace
    try { Save-Screenshot 'failure'; Save-Tree } catch { Write-Host "      no picture of the failure: $($_.Exception.Message)" }
}
finally {
    if ($HighContrast) { Set-HighContrast $false }
    if ($null -ne $OldTheme) { Set-Theme $OldTheme } else { Remove-ItemProperty $ThemeKey AppsUseLightTheme -ErrorAction SilentlyContinue }
    if ($Process -and -not $Process.HasExited) { Stop-Process $Process -Force }
    try { [void](Invoke-Engine 'engine.shutdown') } catch { Write-Host '      the engine was not running any more' }
    if ($Server) { Stop-Process $Server -Force }
    foreach ($helper in $Offer, $Demo) {
        if ($helper -and -not $helper.HasExited) { Stop-Process $helper -Force }
    }
    if (-not $Succeeded) {
        Get-Content (Join-Path $Work 'state\windows-app-error.log') -ErrorAction SilentlyContinue | ForEach-Object { Write-Host "      app: $_" }
        Get-Content (Join-Path $Work 'state\engine.log') -ErrorAction SilentlyContinue | Select-Object -Last 20 | ForEach-Object { Write-Host "      engine: $_" }
    }
    Start-Sleep -Milliseconds 500
    Remove-Item $Work -Recurse -Force -ErrorAction SilentlyContinue
}
if (-not $Succeeded) { exit 1 }
