use gs6_shared::{CLSID_GS6_APO_STR, SHM_DIR};
use std::env;
use std::path::PathBuf;
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(core::iter::once(0)).collect()
}

fn encode_ps_base64(script: &str) -> String {
    const TBL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut bytes = Vec::with_capacity(script.len() * 2);
    for u in script.encode_utf16() {
        bytes.extend_from_slice(&u.to_le_bytes());
    }
    let mut out = String::with_capacity((bytes.len() + 2) / 3 * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TBL[((n >> 18) & 63) as usize] as char);
        out.push(TBL[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 { TBL[((n >> 6) & 63) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { TBL[(n & 63) as usize] as char } else { '=' });
    }
    out
}

fn run_elevated_powershell(script: &str) {
    let b64 = encode_ps_base64(script);
    let args = format!("-NoProfile -ExecutionPolicy Bypass -EncodedCommand {}", b64);
    let verb = to_wide("runas");
    let exe = to_wide("powershell.exe");
    let args_w = to_wide(&args);
    unsafe {
        ShellExecuteW(
            core::ptr::null_mut(),
            verb.as_ptr(),
            exe.as_ptr(),
            args_w.as_ptr(),
            core::ptr::null(),
            SW_HIDE,
        );
    }
}

pub fn register_apo() -> Result<(), String> {
    let exe_dir = env::current_exe()
        .map_err(|e| e.to_string())?
        .parent()
        .ok_or("Không tìm thấy thư mục exe")?
        .to_path_buf();
    let dll_src: PathBuf = exe_dir.join("gs6_apo.dll");
    if !dll_src.exists() {
        return Err("Đặt file gs6_apo.dll cùng thư mục với gs6-app.exe trước khi đăng ký!".into());
    }

    let script = format!(
        r#"
$ErrorActionPreference = 'Stop'
$clsid = '{clsid}'
$dstDir = '{dst_dir}'
$dstDll = "$dstDir\gs6_apo.dll"
$logFile = "$dstDir\register.log"
New-Item -ItemType Directory -Force -Path $dstDir | Out-Null
Remove-Item -Path "$dstDir\apo_trace.log" -Force -ErrorAction SilentlyContinue

try {{
    Stop-Service -Name Audiosrv -Force -ErrorAction SilentlyContinue
    Copy-Item -Path '{src}' -Destination $dstDll -Force

    icacls $dstDir /grant '*S-1-1-0:(OI)(CI)RX' /grant '*S-1-5-11:(OI)(CI)M' /grant '*S-1-5-19:(OI)(CI)M' /grant '*S-1-15-2-1:(OI)(CI)M' /grant '*S-1-15-2-2:(OI)(CI)M' | Out-Null

    New-Item -Path 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Audio' -Force | Out-Null
    Set-ItemProperty -Path 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Audio' -Name 'DisableProtectedAudioDG' -Value 1 -Type DWord

    $comKey = "HKLM:\SOFTWARE\Classes\CLSID\$clsid"
    New-Item -Path "$comKey\InprocServer32" -Force | Out-Null
    Set-ItemProperty -Path $comKey -Name '(Default)' -Value 'Aula GS6 Rust EQ APO'
    Set-ItemProperty -Path "$comKey\InprocServer32" -Name '(Default)' -Value $dstDll
    Set-ItemProperty -Path "$comKey\InprocServer32" -Name 'ThreadingModel' -Value 'Both'

    $apoKey = "HKLM:\SOFTWARE\Classes\AudioEngine\AudioProcessingObjects\$clsid"
    New-Item -Path $apoKey -Force | Out-Null
    Set-ItemProperty -Path $apoKey -Name 'FriendlyName' -Value 'Aula GS6 Rust EQ APO'
    Set-ItemProperty -Path $apoKey -Name 'Copyright' -Value 'Aula GS6 Custom'
    Set-ItemProperty -Path $apoKey -Name 'MajorVersion' -Value 1 -Type DWord
    Set-ItemProperty -Path $apoKey -Name 'MinorVersion' -Value 0 -Type DWord
    Set-ItemProperty -Path $apoKey -Name 'Flags' -Value 0x0000000F -Type DWord
    Set-ItemProperty -Path $apoKey -Name 'MinInputConnections' -Value 1 -Type DWord
    Set-ItemProperty -Path $apoKey -Name 'MaxInputConnections' -Value 1 -Type DWord
    Set-ItemProperty -Path $apoKey -Name 'MinOutputConnections' -Value 1 -Type DWord
    Set-ItemProperty -Path $apoKey -Name 'MaxOutputConnections' -Value 1 -Type DWord
    Set-ItemProperty -Path $apoKey -Name 'MaxInstances' -Value 0xFFFFFFFF -Type DWord
    Set-ItemProperty -Path $apoKey -Name 'NumAPOInterfaces' -Value 5 -Type DWord
    Set-ItemProperty -Path $apoKey -Name 'APOInterface0' -Value '{{FD7F2B29-24D0-4B5C-B177-592C39F9CA10}}'
    Set-ItemProperty -Path $apoKey -Name 'APOInterface1' -Value '{{9E1D6A6D-DDBC-4E95-A4C7-AD64BA37846C}}'
    Set-ItemProperty -Path $apoKey -Name 'APOInterface2' -Value '{{0E5ED805-ABA6-49C3-8F9A-2B8C889C4FA8}}'
    Set-ItemProperty -Path $apoKey -Name 'APOInterface3' -Value '{{5FA00F27-ADD6-499A-8A9D-6B98521FA75B}}'
    Set-ItemProperty -Path $apoKey -Name 'APOInterface4' -Value '{{BAFE99D2-7436-44CE-9E0E-4D89AFBFFF56}}'

    $renderRoot = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Render'
    $targets = @(Get-ChildItem $renderRoot | Where-Object {{
        $devState = (Get-ItemProperty -Path $_.PSPath -Name 'DeviceState' -ErrorAction SilentlyContinue).DeviceState
        $props = Get-ItemProperty -Path "$($_.PSPath)\Properties" -ErrorAction SilentlyContinue
        $joined = ($props.PSObject.Properties.Value -join ' ')
        ($devState -eq 1) -and ($joined -match 'VID_0D8C&PID_0334|AULA|GS6')
    }})

    $code = @'
using System;
using System.Runtime.InteropServices;
public class Tok {{
    [DllImport("advapi32.dll", SetLastError=true)] static extern bool OpenProcessToken(IntPtr h, uint acc, out IntPtr tok);
    [DllImport("advapi32.dll", SetLastError=true)] static extern bool LookupPrivilegeValue(string host, string name, ref long luid);
    [DllImport("advapi32.dll", SetLastError=true)] static extern bool AdjustTokenPrivileges(IntPtr tok, bool dis, ref TP tp, int len, IntPtr prev, IntPtr ret);
    [StructLayout(LayoutKind.Sequential, Pack=1)] struct TP {{ public int Count; public long Luid; public int Attr; }}
    public static void Enable(string priv) {{
        IntPtr t; OpenProcessToken(System.Diagnostics.Process.GetCurrentProcess().Handle, 0x28, out t);
        TP tp = new TP {{ Count = 1, Attr = 2 }};
        LookupPrivilegeValue(null, priv, ref tp.Luid);
        AdjustTokenPrivileges(t, false, ref tp, 0, IntPtr.Zero, IntPtr.Zero);
    }}
}}
'@
    Add-Type $code
    [Tok]::Enable('SeTakeOwnershipPrivilege')
    [Tok]::Enable('SeRestorePrivilege')

    $admin = New-Object System.Security.Principal.NTAccount('BUILTIN\Administrators')
    $names = @()
    foreach ($dev in $targets) {{
        $epId = $dev.PSChildName
        $fxSub = "SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Render\$epId\FxProperties"
        $rk = [Microsoft.Win32.Registry]::LocalMachine.OpenSubKey($fxSub, [Microsoft.Win32.RegistryKeyPermissionCheck]::ReadWriteSubTree, [System.Security.AccessControl.RegistryRights]::TakeOwnership)
        if ($null -eq $rk) {{ continue }}
        $acl = $rk.GetAccessControl(); $acl.SetOwner($admin); $rk.SetAccessControl($acl); $rk.Close()

        $rk = [Microsoft.Win32.Registry]::LocalMachine.OpenSubKey($fxSub, [Microsoft.Win32.RegistryKeyPermissionCheck]::ReadWriteSubTree, [System.Security.AccessControl.RegistryRights]::ChangePermissions)
        $acl = $rk.GetAccessControl()
        $acl.AddAccessRule((New-Object System.Security.AccessControl.RegistryAccessRule($admin, 'FullControl', 'Allow')))
        $rk.SetAccessControl($acl); $rk.Close()

        # Sao luu FxProperties goc truoc khi ghi de (chi luu 1 lan)
        $bakFile = "$dstDir\fx_backup_$epId.reg"
        if (-not (Test-Path $bakFile)) {{
            reg.exe export "HKLM\$fxSub" $bakFile /y | Out-Null
        }}

        $fxPath = "$($dev.PSPath)\FxProperties"
        # Xoa toan bo gia tri APO cu de tranh xung dot SFX/MFX/CompositeFX
        $cur = Get-ItemProperty -Path $fxPath
        foreach ($prop in $cur.PSObject.Properties) {{
            if ($prop.Name -like '{{*}}*') {{
                Remove-ItemProperty -Path $fxPath -Name $prop.Name -ErrorAction SilentlyContinue
            }}
        }}

        # Cau hinh sach theo kieu LFX (pre-mix) + Disable_SysFx = 0
        Set-ItemProperty -Path $fxPath -Name '{{b725f130-47ef-101a-a5f1-02608c9eebac}},10' -Value 'Aula GS6 Rust EQ APO'
        Set-ItemProperty -Path $fxPath -Name '{{d04e05a6-594b-4fb6-a80d-01af5eed7d1d}},0' -Value '{{00000000-0000-0000-0000-000000000000}}'
        Set-ItemProperty -Path $fxPath -Name '{{1da5d803-d492-4edd-8c23-e0c0ffee7f0e}},5' -Value 0 -Type DWord
        Set-ItemProperty -Path $fxPath -Name '{{d04e05a6-594b-4fb6-a80d-01af5eed7d1d}},1' -Value $clsid

        $p = Get-ItemProperty -Path "$($dev.PSPath)\Properties" -ErrorAction SilentlyContinue
        $names += $p.'{{a45c254e-df1c-4efd-8020-67d146a850e0}},2'
    }}
    "OK: matched $($targets.Count) -> $($names -join ', ')" | Out-File $logFile -Encoding utf8
}} catch {{
    "ERROR: $($_.Exception.Message)" | Out-File $logFile -Encoding utf8
}} finally {{
    Start-Service -Name AudioEndpointBuilder -ErrorAction SilentlyContinue
    Start-Service -Name Audiosrv -ErrorAction SilentlyContinue
}}
"#,
        clsid = CLSID_GS6_APO_STR,
        dst_dir = SHM_DIR,
        src = dll_src.display()
    );

    run_elevated_powershell(&script);
    Ok(())
}

pub fn unregister_apo() {
    let script = format!(
        r#"
$clsid = '{clsid}'
$dstDir = '{dst_dir}'
try {{
    Stop-Service -Name Audiosrv -Force -ErrorAction SilentlyContinue
    $renderRoot = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Render'
    Get-ChildItem $renderRoot | ForEach-Object {{
        $epId = $_.PSChildName
        $fxPath = "$($_.PSPath)\FxProperties"
        $bakFile = "$dstDir\fx_backup_$epId.reg"
        if (Test-Path $bakFile) {{
            $cur = Get-ItemProperty -Path $fxPath -ErrorAction SilentlyContinue
            if ($null -ne $cur) {{
                foreach ($prop in $cur.PSObject.Properties) {{
                    if ($prop.Name -like '{{*}}*') {{
                        Remove-ItemProperty -Path $fxPath -Name $prop.Name -ErrorAction SilentlyContinue
                    }}
                }}
            }}
            reg.exe import $bakFile | Out-Null
        }} else {{
            foreach ($idx in @('1', '2', '5', '6', '7')) {{
                $kClsid = "{{d04e05a6-594b-4fb6-a80d-01af5eed7d1d}},$idx"
                $kMode  = "{{d3993a3f-99c2-4402-b5ec-a92a0367664b}},$idx"
                $val = (Get-ItemProperty -Path $fxPath -Name $kClsid -ErrorAction SilentlyContinue).$kClsid
                if ($val -eq $clsid) {{
                    Remove-ItemProperty -Path $fxPath -Name $kClsid -ErrorAction SilentlyContinue
                    Remove-ItemProperty -Path $fxPath -Name $kMode -ErrorAction SilentlyContinue
                }}
            }}
        }}
    }}
    Remove-Item -Path "HKLM:\SOFTWARE\Classes\CLSID\$clsid" -Recurse -Force -ErrorAction SilentlyContinue
    Remove-Item -Path "HKLM:\SOFTWARE\Classes\AudioEngine\AudioProcessingObjects\$clsid" -Recurse -Force -ErrorAction SilentlyContinue
    Remove-Item -Path $dstDir -Recurse -Force -ErrorAction SilentlyContinue
}} finally {{
    Start-Service -Name AudioEndpointBuilder -ErrorAction SilentlyContinue
    Start-Service -Name Audiosrv -ErrorAction SilentlyContinue
}}
"#,
        clsid = CLSID_GS6_APO_STR,
        dst_dir = SHM_DIR
    );
    run_elevated_powershell(&script);
}