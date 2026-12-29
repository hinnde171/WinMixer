use std::ffi::c_void;
use windows::core::{IInspectable, Interface, GUID, HSTRING, PCWSTR};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
use windows::Win32::System::WinRT::{
    RoGetActivationFactory, WindowsCreateString, WindowsDeleteString, WindowsGetStringRawBuffer,
};
use windows_core::HRESULT;

const CLSID_POLICY_CONFIG_CLIENT: GUID = GUID::from_u128(0x870AF99C_171D_4F9E_AF0D_E63DF40C2BC9);
const IID_IPOLICY_CONFIG: GUID = GUID::from_u128(0xF8679F50_850A_41CF_9C72_430F290290C8);

const IID_AUDIO_POLICY_21H2: GUID = GUID::from_u128(0xAB3D4648_E242_459F_B02F_541C70306324);
const IID_AUDIO_POLICY_DOWNLEVEL: GUID = GUID::from_u128(0x2A59116D_6C4F_45E0_A74F_707E3FEF9258);

const DEVICE_PREFIX: &str = r"\\?\SWD#MMDEVAPI#";
const RENDER_INTERFACE_GUID: &str = "{e6327cad-dcec-4949-ae8a-991e976a79d2}";

type ReleaseFn = unsafe extern "system" fn(this: *mut c_void) -> u32;
type SetDefaultEndpointFn =
    unsafe extern "system" fn(this: *mut c_void, device_id: PCWSTR, role: i32) -> HRESULT;

type SetPersistedEndpointFn = unsafe extern "system" fn(
    this: *mut c_void,
    process_id: u32,
    flow: i32,
    role: i32,
    device_id: *mut c_void,
) -> HRESULT;

type GetPersistedEndpointFn = unsafe extern "system" fn(
    this: *mut c_void,
    process_id: u32,
    flow: i32,
    role: i32,
    device_id: *mut *mut c_void,
) -> HRESULT;

type ClearAllPersistedFn = unsafe extern "system" fn(this: *mut c_void) -> HRESULT;

pub fn set_default_playback_device(device_id: &str) -> bool {
    if device_id.is_empty() {
        return false;
    }

    unsafe {
        let Ok(unknown) = CoCreateInstance::<_, windows::core::IUnknown>(
            &CLSID_POLICY_CONFIG_CLIENT,
            None,
            CLSCTX_ALL,
        ) else {
            return false;
        };

        let mut policy_ptr: *mut c_void = std::ptr::null_mut();
        let hr = (unknown.vtable().QueryInterface)(
            unknown.as_raw(),
            &IID_IPOLICY_CONFIG,
            &mut policy_ptr,
        );
        if hr.is_err() || policy_ptr.is_null() {
            return false;
        }

        let wide: Vec<u16> = device_id.encode_utf16().chain(std::iter::once(0)).collect();
        let vtable = *(policy_ptr as *const *const usize);
        // IUnknown(3) + 10 methods = slot 13 (SetDefaultEndpoint)
        let set_default: SetDefaultEndpointFn = std::mem::transmute(*vtable.add(13));

        let hr0 = set_default(policy_ptr, PCWSTR(wide.as_ptr()), 0); // eConsole
        let hr1 = set_default(policy_ptr, PCWSTR(wide.as_ptr()), 1); // eMultimedia
        let hr2 = set_default(policy_ptr, PCWSTR(wide.as_ptr()), 2); // eCommunications

        let release: ReleaseFn = std::mem::transmute(*vtable.add(2));
        release(policy_ptr);

        hr0.is_ok() && hr1.is_ok() && hr2.is_ok()
    }
}

pub struct AudioPolicyRouter {
    factory: *mut c_void,
    set_fn: Option<SetPersistedEndpointFn>,
    get_fn: Option<GetPersistedEndpointFn>,
    clear_fn: Option<ClearAllPersistedFn>,
    pub variant: &'static str,
}

unsafe impl Send for AudioPolicyRouter {}

impl AudioPolicyRouter {
    pub fn new() -> Self {
        let mut router = Self {
            factory: std::ptr::null_mut(),
            set_fn: None,
            get_fn: None,
            clear_fn: None,
            variant: "None",
        };
        router.init();
        router
    }

    fn init(&mut self) {
        let class_hs = HSTRING::from("Windows.Media.Internal.AudioPolicyConfig");
        unsafe {
            let Ok(inspectable) = RoGetActivationFactory::<IInspectable>(&class_hs) else {
                return;
            };

            let mut factory_ptr: *mut c_void = std::ptr::null_mut();
            let hr21 = (inspectable.vtable().base.QueryInterface)(
                inspectable.as_raw(),
                &IID_AUDIO_POLICY_21H2,
                &mut factory_ptr,
            );
            if hr21.is_ok() && !factory_ptr.is_null() {
                self.factory = factory_ptr;
                self.bind_vtable(26, 27, 28);
                self.variant = "21H2+";
                return;
            }

            let hr_dl = (inspectable.vtable().base.QueryInterface)(
                inspectable.as_raw(),
                &IID_AUDIO_POLICY_DOWNLEVEL,
                &mut factory_ptr,
            );
            if hr_dl.is_ok() && !factory_ptr.is_null() {
                self.factory = factory_ptr;
                self.bind_vtable(25, 26, 27);
                self.variant = "Downlevel";
            }
        }
    }

    unsafe fn bind_vtable(&mut self, set_slot: usize, get_slot: usize, clear_slot: usize) {
        let vtable = *(self.factory as *const *const usize);
        self.set_fn = Some(std::mem::transmute(*vtable.add(set_slot)));
        self.get_fn = Some(std::mem::transmute(*vtable.add(get_slot)));
        self.clear_fn = Some(std::mem::transmute(*vtable.add(clear_slot)));
    }

    pub fn is_available(&self) -> bool {
        !self.factory.is_null() && self.set_fn.is_some() && self.get_fn.is_some()
    }

    pub fn get_persisted_output_device(&self, process_id: u32) -> Option<String> {
        if process_id == 0 || !self.is_available() {
            return None;
        }
        let get_fn = self.get_fn?;
        unsafe {
            let mut raw_hs: *mut c_void = std::ptr::null_mut();
            let hr = get_fn(
                self.factory,
                process_id,
                0, /* eRender */
                1, /* eMultimedia */
                &mut raw_hs,
            );
            if hr.is_err() || raw_hs.is_null() {
                return None;
            }
            let hs: HSTRING = std::mem::transmute(raw_hs);
            let mut len: u32 = 0;
            let buf_ptr = WindowsGetStringRawBuffer(&hs, Some(&mut len));
            let parsed = if !buf_ptr.is_null() && len > 0 {
                let slice = std::slice::from_raw_parts(buf_ptr.0, len as usize);
                let full = String::from_utf16_lossy(slice);
                parse_mm_device_id(&full)
            } else {
                None
            };
            let _ = WindowsDeleteString(&hs);
            std::mem::forget(hs); // already deleted above
            parsed
        }
    }

    pub fn set_persisted_output_device(&self, process_id: u32, mm_device_id: Option<&str>) -> bool {
        if process_id == 0 || !self.is_available() {
            return false;
        }
        let Some(set_fn) = self.set_fn else {
            return false;
        };
        unsafe {
            let created_hs = if let Some(id) = mm_device_id.filter(|s| !s.is_empty()) {
                let formatted = format_swd_device_id(id);
                let wide: Vec<u16> = formatted.encode_utf16().collect();
                match WindowsCreateString(Some(&wide)) {
                    Ok(hs) => Some(hs),
                    Err(_) => return false,
                }
            } else {
                None
            };

            let raw_arg = match &created_hs {
                Some(hs) => std::mem::transmute_copy::<HSTRING, *mut c_void>(hs),
                None => std::ptr::null_mut(),
            };

            let hr0 = set_fn(self.factory, process_id, 0, 0, raw_arg); // eConsole
            let hr1 = set_fn(self.factory, process_id, 0, 1, raw_arg); // eMultimedia

            if let Some(hs) = created_hs {
                let _ = WindowsDeleteString(&hs);
                std::mem::forget(hs);
            }
            hr0.is_ok() && hr1.is_ok()
        }
    }

    pub fn clear_all_persisted_defaults(&self) -> bool {
        let Some(clear_fn) = self.clear_fn else {
            return false;
        };
        if self.factory.is_null() {
            return false;
        }
        unsafe { clear_fn(self.factory).is_ok() }
    }
}

impl Drop for AudioPolicyRouter {
    fn drop(&mut self) {
        if !self.factory.is_null() {
            unsafe {
                let vtable = *(self.factory as *const *const usize);
                let release: ReleaseFn = std::mem::transmute(*vtable.add(2));
                release(self.factory);
            }
            self.factory = std::ptr::null_mut();
        }
    }
}

pub fn format_swd_device_id(mm_id: &str) -> String {
    if mm_id.len() >= DEVICE_PREFIX.len()
        && mm_id[..DEVICE_PREFIX.len()].eq_ignore_ascii_case(DEVICE_PREFIX)
    {
        mm_id.to_string()
    } else {
        format!("{DEVICE_PREFIX}{mm_id}#{RENDER_INTERFACE_GUID}")
    }
}

pub fn parse_mm_device_id(swd_id: &str) -> Option<String> {
    let trimmed = swd_id.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.len() >= DEVICE_PREFIX.len()
        && trimmed[..DEVICE_PREFIX.len()].eq_ignore_ascii_case(DEVICE_PREFIX)
    {
        let rest = &trimmed[DEVICE_PREFIX.len()..];
        let hash_idx = rest.rfind('#')?;
        if hash_idx == 0 {
            return None;
        }
        Some(rest[..hash_idx].to_string())
    } else {
        Some(trimmed.to_string())
    }
}
