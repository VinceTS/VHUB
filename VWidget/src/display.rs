use std::mem::{size_of, zeroed};
use windows_sys::Win32::Graphics::Gdi::{
    ChangeDisplaySettingsExW, EnumDisplayDevicesW, EnumDisplaySettingsW,
    CDS_TEST, CDS_UPDATEREGISTRY, DEVMODEW, DISPLAY_DEVICEW, DISP_CHANGE_BADMODE,
    DISP_CHANGE_SUCCESSFUL, DMDFO_CENTER, DMDFO_DEFAULT, DMDFO_STRETCH,
    DM_DISPLAYFIXEDOUTPUT, DM_DISPLAYFREQUENCY, DM_PELSHEIGHT, DM_PELSWIDTH,
    ENUM_CURRENT_SETTINGS,
};

#[derive(Clone, Debug)]
pub struct MonitorInfo {
    pub device_name: String,
    pub friendly_name: String,
    pub is_primary: bool,
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn from_wide(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

pub fn list_monitors() -> Vec<MonitorInfo> {
    let mut result = Vec::new();
    let mut id = 0u32;

    unsafe {
        loop {
            let mut d: DISPLAY_DEVICEW = zeroed();
            d.cb = size_of::<DISPLAY_DEVICEW>() as u32;
            if EnumDisplayDevicesW(std::ptr::null(), id, &mut d, 0) == 0 {
                break;
            }
            if (d.StateFlags & 0x1) != 0 {
                let mut mon: DISPLAY_DEVICEW = zeroed();
                mon.cb = size_of::<DISPLAY_DEVICEW>() as u32;
                EnumDisplayDevicesW(d.DeviceName.as_ptr(), 0, &mut mon, 0);

                let is_primary = (d.StateFlags & 0x4) != 0;
                let dev_name = from_wide(&d.DeviceName);
                let mon_str = from_wide(&mon.DeviceString);
                let label = format!(
                    "Màn {}: {}{}",
                    id + 1,
                    mon_str,
                    if is_primary { " [Chính]" } else { "" }
                );
                result.push(MonitorInfo {
                    device_name: dev_name,
                    friendly_name: label,
                    is_primary,
                });
            }
            id += 1;
        }
    }
    result
}

pub fn get_current_mode(device_name: &str) -> Option<(u32, u32, u32)> {
    unsafe {
        let wide = to_wide(device_name);
        let mut dm: DEVMODEW = zeroed();
        dm.dmSize = size_of::<DEVMODEW>() as u16;
        if EnumDisplaySettingsW(wide.as_ptr(), ENUM_CURRENT_SETTINGS, &mut dm) != 0 {
            Some((dm.dmPelsWidth, dm.dmPelsHeight, dm.dmDisplayFrequency))
        } else {
            None
        }
    }
}

pub fn set_resolution(
    device_name: &str,
    width: u32,
    height: u32,
    hz: u32,
    stretch: bool,
) -> Result<(), String> {
    unsafe {
        let wide = to_wide(device_name);
        let mut dm: DEVMODEW = zeroed();
        dm.dmSize = size_of::<DEVMODEW>() as u16;

        if EnumDisplaySettingsW(wide.as_ptr(), ENUM_CURRENT_SETTINGS, &mut dm) == 0 {
            return Err("Không thể đọc thông số màn hình.".into());
        }

        dm.dmPelsWidth = width;
        dm.dmPelsHeight = height;
        dm.dmDisplayFrequency = hz;
        dm.Anonymous1.Anonymous2.dmDisplayFixedOutput =
            if stretch { DMDFO_STRETCH } else { DMDFO_CENTER };
        dm.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFREQUENCY | DM_DISPLAYFIXEDOUTPUT;

        let mut ret =
            ChangeDisplaySettingsExW(wide.as_ptr(), &dm, std::ptr::null_mut(), CDS_TEST, std::ptr::null_mut());
        if ret != DISP_CHANGE_SUCCESSFUL {
            dm.Anonymous1.Anonymous2.dmDisplayFixedOutput = DMDFO_DEFAULT;
            dm.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFREQUENCY;
            ret = ChangeDisplaySettingsExW(wide.as_ptr(), &dm, std::ptr::null_mut(), CDS_TEST, std::ptr::null_mut());
        }

        if ret == DISP_CHANGE_BADMODE {
            return Err(format!(
                "Chưa có độ phân giải {}x{}@{}Hz trong NVIDIA/AMD Control Panel.",
                width, height, hz
            ));
        }
        if ret != DISP_CHANGE_SUCCESSFUL {
            return Err(format!("Lỗi không tương thích (Mã: {})", ret));
        }

        ret = ChangeDisplaySettingsExW(
            wide.as_ptr(),
            &dm,
            std::ptr::null_mut(),
            CDS_UPDATEREGISTRY,
            std::ptr::null_mut(),
        );
        if ret == DISP_CHANGE_SUCCESSFUL {
            Ok(())
        } else {
            Err(format!("Không thể áp dụng (Mã: {})", ret))
        }
    }
}