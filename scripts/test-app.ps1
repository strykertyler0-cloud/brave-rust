<#
.SYNOPSIS
    Starts the real browser again and again and checks what it does: over four hundred checks
    in twenty-three areas, against websites that run on this machine only.
.DESCRIPTION
    Nothing appears on the screen, and no profile but the ones made for the tests is touched.
    The browsers have the rights of a normal user even if this script runs as administrator:
    WebView2 takes no options from outside in a program with more.
    Two browsers run at a time unless -AtOnce allows more. When a test is over or takes too long, everything
    it started ends with it.
.EXAMPLE
    ./scripts/test-app.ps1 target/release/brave-rust.exe
    ./scripts/test-app.ps1 target/release/brave-rust.exe -Only tabs, privacy
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Program,
    # The names of files in tests/app/cases.
    [string[]]$Only = @(),
    # Show the browsers, to watch them.
    [switch]$Visible,
    # Measure how fast it is instead, see tests/app/measure.ps1.
    [switch]$Measure,
    [int]$SecondsEach = 180,
    # So many browsers run side by side, as long as there is enough memory.
    [int]$AtOnce = 2
)
Set-StrictMode -Version 2
$ErrorActionPreference = 'Stop'

Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Text;

/// Runs a command with the rights of a normal user, on a desktop that is not shown, in a
/// job that ends all it started.
public sealed class HiddenRun : IDisposable {
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct StartupInfo { public int size; public string reserved, desktop, title; public int x, y, w, h, cx, cy, fill, flags; public short show, extra; public IntPtr more, input, output, error; }
    [StructLayout(LayoutKind.Sequential)] struct ProcessInfo { public IntPtr process, thread; public int processId, threadId; }
    [StructLayout(LayoutKind.Sequential)] struct Limits { public long time, jobTime; public uint flags; public UIntPtr min, max; public uint active; public UIntPtr affinity; public uint priority, scheduling; }
    [StructLayout(LayoutKind.Sequential)] struct AllLimits { public Limits basic; public ulong a, b, c, d, e, f; public UIntPtr g, h, i, j; }
    [DllImport("user32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern IntPtr CreateDesktop(string name, IntPtr a, IntPtr b, int flags, uint access, IntPtr security);
    [StructLayout(LayoutKind.Sequential)] struct Security { public int size; public IntPtr descriptor; public int inherit; }
    [StructLayout(LayoutKind.Sequential)] struct Label { public IntPtr sid; public uint attributes; }
    [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern bool ConvertStringSecurityDescriptorToSecurityDescriptor(string text, int revision, out IntPtr descriptor, IntPtr size);
    [DllImport("advapi32.dll")] static extern bool GetSecurityDescriptorDacl(IntPtr descriptor, out bool isThere, out IntPtr list, out bool isDefault);
    [DllImport("advapi32.dll", CharSet = CharSet.Unicode)] static extern bool ConvertStringSidToSid(string text, out IntPtr sid);
    [DllImport("advapi32.dll", SetLastError = true)] static extern bool OpenProcessToken(IntPtr process, uint access, out IntPtr token);
    [DllImport("advapi32.dll", SetLastError = true)] static extern bool CreateRestrictedToken(IntPtr token, uint flags, uint a, IntPtr b, uint c, IntPtr d, uint e, IntPtr f, out IntPtr made);
    [DllImport("advapi32.dll", SetLastError = true)] static extern bool SetTokenInformation(IntPtr token, int kind, ref IntPtr value, int size);
    [DllImport("advapi32.dll", SetLastError = true)] static extern bool SetTokenInformation(IntPtr token, int kind, ref Label value, int size);
    [DllImport("kernel32.dll")] static extern IntPtr GetCurrentProcess();
    [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern bool CreateProcessAsUser(IntPtr token, string app, StringBuilder command, IntPtr a, IntPtr b, bool inherit, uint flags, IntPtr environment, string folder, ref StartupInfo startup, out ProcessInfo process);
    [DllImport("kernel32.dll")] static extern IntPtr CreateJobObject(IntPtr security, IntPtr name);
    [DllImport("kernel32.dll")] static extern bool SetInformationJobObject(IntPtr job, int kind, ref AllLimits limits, int size);
    [DllImport("kernel32.dll")] static extern bool AssignProcessToJobObject(IntPtr job, IntPtr process);
    [DllImport("kernel32.dll")] static extern bool TerminateJobObject(IntPtr job, uint code);
    [DllImport("kernel32.dll")] static extern uint ResumeThread(IntPtr thread);
    [DllImport("kernel32.dll")] static extern uint WaitForSingleObject(IntPtr handle, uint milliseconds);
    [DllImport("kernel32.dll")] static extern bool GetExitCodeProcess(IntPtr process, out int code);
    [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr handle);

    IntPtr job; ProcessInfo child;

    static readonly string Desktop = "BraveRustTests" + System.Diagnostics.Process.GetCurrentProcess().Id;
    static readonly string User = System.Security.Principal.WindowsIdentity.GetCurrent().User.Value;
    static readonly string Access = "D:(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;" + User + ")";

    static void Check(bool worked, string what) { if (!worked) throw new Exception(what + ": " + Marshal.GetLastWin32Error()); }
    static IntPtr Descriptor(string text) {
        IntPtr made; Check(ConvertStringSecurityDescriptorToSecurityDescriptor(text, 1, out made, IntPtr.Zero), "no descriptor"); return made;
    }
    /// What this script may do, without what only an administrator may.
    static IntPtr NormalRights() {
        IntPtr own, made, list, user, medium; bool isThere, isDefault;
        Check(OpenProcessToken(GetCurrentProcess(), 0x2000000, out own), "no token");
        Check(CreateRestrictedToken(own, 4, 0, IntPtr.Zero, 0, IntPtr.Zero, 0, IntPtr.Zero, out made), "no lesser token");
        ConvertStringSidToSid(User, out user); ConvertStringSidToSid("S-1-16-8192", out medium);
        GetSecurityDescriptorDacl(Descriptor(Access), out isThere, out list, out isDefault);
        Check(SetTokenInformation(made, 4, ref user, IntPtr.Size), "no owner");
        Check(SetTokenInformation(made, 6, ref list, IntPtr.Size), "no access list");
        var label = new Label(); label.sid = medium; label.attributes = 0x20;
        Check(SetTokenInformation(made, 25, ref label, Marshal.SizeOf(label)), "no level");
        CloseHandle(own);
        return made;
    }

    public HiddenRun(string command, string folder, bool visible) {
        var startup = new StartupInfo(); startup.size = Marshal.SizeOf(startup);
        if (!visible) {
            var security = new Security(); security.size = Marshal.SizeOf(security); security.descriptor = Descriptor(Access + "S:(ML;;NW;;;LW)");
            var pointer = Marshal.AllocHGlobal(security.size); Marshal.StructureToPtr(security, pointer, false);
            Check(CreateDesktop(Desktop, IntPtr.Zero, IntPtr.Zero, 0, 0x10000000, pointer) != IntPtr.Zero, "no desktop");
            startup.desktop = "winsta0\\" + Desktop;
        }
        job = CreateJobObject(IntPtr.Zero, IntPtr.Zero);
        var limits = new AllLimits(); limits.basic.flags = 0x2000; // Ends with the job.
        SetInformationJobObject(job, 9, ref limits, Marshal.SizeOf(limits));
        const uint noWindow = 0x08000000, suspended = 4, belowNormal = 0x4000;
        var rights = NormalRights();
        Check(CreateProcessAsUser(rights, null, new StringBuilder(command), IntPtr.Zero, IntPtr.Zero, false, noWindow | suspended | belowNormal, IntPtr.Zero, folder, ref startup, out child), "not started");
        CloseHandle(rights);
        AssignProcessToJobObject(job, child.process);
        ResumeThread(child.thread);
    }
    public bool IsDone { get { return WaitForSingleObject(child.process, 0) == 0; } }
    public int ExitCode { get { int code; GetExitCodeProcess(child.process, out code); return code; } }
    public void Dispose() { TerminateJobObject(job, 1); CloseHandle(job); CloseHandle(child.process); CloseHandle(child.thread); }
}
'@

$root = Split-Path $PSScriptRoot
# `powershell -File` passes a list as one text.
$Only = @($Only -split "[, ]+" | Where-Object { $_ })
$Program = (Resolve-Path $Program).Path
$cases = @(Get-ChildItem "$root\tests\app\cases\*.ps1" | Where-Object { -not $Only -or $_.BaseName -in $Only })
if ($Measure) { $cases = @(Get-Item "$root\tests\app\measure.ps1"); $SecondsEach = 600 }
if (-not $cases) { throw 'There is no such test.' }

Push-Location $root
try { cargo build --quiet --locked --example test-server; if ($LASTEXITCODE) { throw 'The test server could not be built.' } }
finally { Pop-Location }
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { "$root\target" }

$work = Join-Path ([IO.Path]::GetTempPath()) "brave-rust-tests-$PID"
New-Item -ItemType Directory "$work\files" | Out-Null
$sitePort = 8950 + $PID % 40
$server = [HiddenRun]::new("`"$target\debug\examples\test-server.exe`" $sitePort `"$work\files`"", $work, $false)

$waiting = [Collections.Queue]::new($cases); $running = @(); $failed = @(); $clock = [Diagnostics.Stopwatch]::StartNew()
try {
    while ($waiting.Count -or $running) {
        # A browser with a few tabs takes about half a gigabyte.
        $free = (Get-CimInstance Win32_OperatingSystem).FreePhysicalMemory / 1MB
        if ($waiting.Count -and ($running.Count -eq 0 -or ($running.Count -lt $AtOnce -and $free -gt 3))) {
            $case = $waiting.Dequeue(); $name = $case.BaseName; $log = "$work\$name.txt"
            $inner = "try { & '$($case.FullName)' -Program '$Program' -SitePort $sitePort -Folder '$work\$name' *> '$log'; exit `$LASTEXITCODE } catch { `$_ | Out-File -Append '$log'; exit 1 }"
            $encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($inner))
            $run = [HiddenRun]::new("powershell.exe -NoProfile -ExecutionPolicy Bypass -EncodedCommand $encoded", $root, $Visible)
            $running += [pscustomobject]@{ Name = $name; Log = $log; Run = $run; Clock = [Diagnostics.Stopwatch]::StartNew() }
        }
        foreach ($test in @($running)) {
            $late = $test.Clock.Elapsed.TotalSeconds -gt $SecondsEach
            if (-not $test.Run.IsDone -and -not $late) { continue }
            $code = if ($late) { 1 } else { $test.Run.ExitCode }
            $test.Run.Dispose()
            $running = @($running | Where-Object { $_ -ne $test })
            $lines = @(Get-Content $test.Log -ErrorAction SilentlyContinue)
            $isDone = [bool]($lines -match '^result: 0 failed')
            Write-Host ("{0}  {1}  ({2} checks, {3:n0} s)" -f $(if ($code -eq 0 -and $isDone) { 'passed' } else { 'FAILED' }), $test.Name, @($lines -match '^  (ok|FAIL) ').Count, $test.Clock.Elapsed.TotalSeconds)
            if ($Measure) { $lines -match "^  = " | ForEach-Object { Write-Host $_ } }
            if ($code -ne 0 -or -not $isDone) {
                $failed += $test.Name
                $lines | ForEach-Object { Write-Host "    $_" }
                if ($late) { Write-Host "    It took longer than $SecondsEach seconds." }
                # Shown on the page of the run, where everybody can read it.
                if ($env:GITHUB_ACTIONS) { Write-Host "::error title=$($test.Name)::$(@($lines -notmatch "^  ok " | Select-Object -First 40) -join "%0A")" }
            }
        }
        Start-Sleep -Milliseconds 250
    }
} finally {
    $running | ForEach-Object { $_.Run.Dispose() }
    $server.Dispose()
    Start-Sleep -Milliseconds 800
    Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
}
Write-Host ("{0} of {1} passed in {2:n0} s" -f ($cases.Count - $failed.Count), $cases.Count, $clock.Elapsed.TotalSeconds)
if ($failed) { exit 1 }
