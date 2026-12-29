pub mod policy;

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, RwLock};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use windows::core::{implement, Interface, GUID, PCWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{HWND, LPARAM, S_OK, WPARAM};
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
};
use windows::Win32::Media::Audio::{
    eMultimedia, eRender, AudioSessionDisconnectReason, AudioSessionState,
    AudioSessionStateExpired, EDataFlow, ERole, IAudioSessionControl, IAudioSessionControl2,
    IAudioSessionEvents, IAudioSessionEvents_Impl, IAudioSessionManager2,
    IAudioSessionNotification, IAudioSessionNotification_Impl, IMMDevice, IMMDeviceEnumerator,
    IMMNotificationClient, IMMNotificationClient_Impl, ISimpleAudioVolume, MMDeviceEnumerator,
    AUDIO_VOLUME_NOTIFICATION_DATA, DEVICE_STATE, DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_MULTITHREADED, STGM_READ,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use self::policy::{set_default_playback_device, AudioPolicyRouter};

pub const WM_APP_AUDIO_UPDATED: u32 = WM_APP + 1;
pub const SYSTEM_SOUNDS_KEY: &str = "__system_sounds__";
pub const SYSTEM_SOUNDS_NAME: &str = "System sounds";

#[derive(Clone, Debug, PartialEq)]
pub struct AudioDeviceInfo {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

#[derive(Clone, Debug)]
pub struct AppAudioGroup {
    pub group_key: String,
    pub display_name: String,
    pub exe_path: Option<String>,
    pub icon_path: Option<String>,
    pub is_system_sounds: bool,
    pub primary_pid: u32,
    pub volume: f32,
    pub is_muted: bool,
    pub routed_device_id: Option<String>,
}

#[derive(Clone, Debug)]
pub struct AudioStateSnapshot {
    pub output_devices: Vec<AudioDeviceInfo>,
    pub default_device_name: String,
    pub master_volume: f32,
    pub is_master_muted: bool,
    pub app_groups: Vec<AppAudioGroup>,
    pub routing_available: bool,
}

impl Default for AudioStateSnapshot {
    fn default() -> Self {
        Self {
            output_devices: Vec::new(),
            default_device_name: "No output device".to_string(),
            master_volume: 0.0,
            is_master_muted: false,
            app_groups: Vec::new(),
            routing_available: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct SessionSnapshot {
    pub pid: u32,
    pub is_system_sounds: bool,
    pub display_name: String,
    pub exe_path: Option<String>,
    pub icon_path: Option<String>,
    pub volume: f32,
    pub is_muted: bool,
}

pub fn compute_grouping_key(s: &SessionSnapshot) -> String {
    if s.is_system_sounds || s.pid == 0 {
        return SYSTEM_SOUNDS_KEY.to_string();
    }
    if let Some(exe) = s.exe_path.as_deref().filter(|p| !p.trim().is_empty()) {
        return format!("exe:{}", exe.trim().to_ascii_lowercase());
    }
    if !s.display_name.trim().is_empty() {
        return format!("name:{}", s.display_name.trim().to_ascii_lowercase());
    }
    format!("pid:{}", s.pid)
}

pub fn clean_display_name(s: &SessionSnapshot) -> String {
    if s.is_system_sounds || s.pid == 0 {
        return SYSTEM_SOUNDS_NAME.to_string();
    }
    let mut name = s.display_name.trim().to_string();
    if name.starts_with("@%") || name.starts_with("@{") {
        name.clear();
    }
    if name.to_ascii_lowercase().contains("audiosrv.dll") {
        return SYSTEM_SOUNDS_NAME.to_string();
    }
    if name.is_empty() {
        if let Some(exe) = &s.exe_path {
            if let Some(stem) = Path::new(exe).file_stem().and_then(|v| v.to_str()) {
                name = stem.to_string();
            }
        }
    }
    if name.is_empty() {
        return format!("App ({})", s.pid);
    }
    if let Some(stripped) = name.strip_suffix(".exe").or_else(|| name.strip_suffix(".EXE")) {
        name = stripped.to_string();
    }
    if !name.contains(' ') {
        let mut chars = name.chars();
        if let Some(first) = chars.next() {
            if first.is_ascii_lowercase() {
                name = format!("{}{}", first.to_ascii_uppercase(), chars.as_str());
            }
        }
    }
    name
}

pub fn compute_group_volume(sessions: &[SessionSnapshot]) -> f32 {
    let mut max_vol: f32 = -1.0;
    for s in sessions {
        if s.volume > max_vol {
            max_vol = s.volume;
        }
    }
    if max_vol < 0.0 {
        1.0
    } else {
        max_vol.clamp(0.0, 1.0)
    }
}

pub fn compute_group_muted(sessions: &[SessionSnapshot]) -> bool {
    if sessions.is_empty() {
        return false;
    }
    sessions.iter().all(|s| s.is_muted)
}

enum AudioCommand {
    Refresh,
    MasterVolumeNotified(f32, bool),
    SetMasterVolume(f32),
    ToggleMasterMute,
    SetDefaultDevice(String),
    SetGroupVolume(String, f32),
    SetGroupMute(String, bool),
    SetGroupOutputDevice(String, Option<String>),
    ResetAllApps,
    Shutdown,
}

pub struct AudioEngine {
    tx: Sender<AudioCommand>,
    snapshot: Arc<RwLock<AudioStateSnapshot>>,
    worker: Option<JoinHandle<()>>,
}

impl AudioEngine {
    pub fn new(notify_hwnd: isize) -> Self {
        let (tx, rx) = mpsc::channel();
        let snapshot = Arc::new(RwLock::new(AudioStateSnapshot::default()));
        let worker_tx = tx.clone();
        let worker_snap = Arc::clone(&snapshot);
        let (ready_tx, ready_rx) = mpsc::channel();

        let worker = thread::Builder::new()
            .name("WinMixer.AudioMTA".to_string())
            .spawn(move || {
                run_audio_worker(worker_tx, rx, worker_snap, notify_hwnd, ready_tx);
            })
            .expect("failed to spawn audio worker");

        let _ = ready_rx.recv_timeout(Duration::from_secs(5));

        Self {
            tx,
            snapshot,
            worker: Some(worker),
        }
    }

    pub fn snapshot(&self) -> AudioStateSnapshot {
        self.snapshot
            .read()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn refresh(&self) {
        let _ = self.tx.send(AudioCommand::Refresh);
    }

    pub fn set_master_volume(&self, volume01: f32) {
        let _ = self.tx.send(AudioCommand::SetMasterVolume(volume01));
    }

    pub fn toggle_master_mute(&self) {
        let _ = self.tx.send(AudioCommand::ToggleMasterMute);
    }

    pub fn set_default_device(&self, device_id: String) {
        let _ = self.tx.send(AudioCommand::SetDefaultDevice(device_id));
    }

    pub fn set_group_volume(&self, group_key: String, volume01: f32) {
        let _ = self.tx.send(AudioCommand::SetGroupVolume(group_key, volume01));
    }

    pub fn set_group_mute(&self, group_key: String, muted: bool) {
        let _ = self.tx.send(AudioCommand::SetGroupMute(group_key, muted));
    }

    pub fn set_group_output_device(&self, group_key: String, device_id: Option<String>) {
        let _ = self
            .tx
            .send(AudioCommand::SetGroupOutputDevice(group_key, device_id));
    }

    pub fn reset_all_apps(&self) {
        let _ = self.tx.send(AudioCommand::ResetAllApps);
    }
}

impl Drop for AudioEngine {
    fn drop(&mut self) {
        let _ = self.tx.send(AudioCommand::Shutdown);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

struct TrackedSession {
    control: IAudioSessionControl,
    volume: ISimpleAudioVolume,
    events: IAudioSessionEvents,
    snapshot: SessionSnapshot,
}

struct WorkerState {
    tx: Sender<AudioCommand>,
    snapshot_out: Arc<RwLock<AudioStateSnapshot>>,
    notify_hwnd: isize,
    router: AudioPolicyRouter,
    enumerator: Option<IMMDeviceEnumerator>,
    endpoint_client: IMMNotificationClient,
    default_volume: Option<IAudioEndpointVolume>,
    default_volume_cb: IAudioEndpointVolumeCallback,
    managers: Vec<(IAudioSessionManager2, IAudioSessionNotification)>,
    sessions: Vec<TrackedSession>,
    groups: HashMap<String, Vec<usize>>,
}

impl WorkerState {
    fn notify_ui(&self) {
        if self.notify_hwnd != 0 {
            unsafe {
                let _ = PostMessageW(
                    HWND(self.notify_hwnd as *mut _),
                    WM_APP_AUDIO_UPDATED,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    }

    fn cleanup(&mut self) {
        unsafe {
            if let Some(vol) = self.default_volume.take() {
                let _ = vol.UnregisterControlChangeNotify(&self.default_volume_cb);
            }
            for s in self.sessions.drain(..) {
                let _ = s.control.UnregisterAudioSessionNotification(&s.events);
            }
            self.groups.clear();
            for (mgr, cb) in self.managers.drain(..) {
                let _ = mgr.UnregisterSessionNotification(&cb);
            }
        }
    }

    fn rebuild_snapshot(&mut self) {
        self.cleanup();

        let Some(enumerator) = self.enumerator.clone() else {
            return;
        };

        let mut default_id: Option<String> = None;
        let mut default_name = "No output device".to_string();
        let mut master_volume: f32 = 0.0;
        let mut is_master_muted = false;

        unsafe {
            if let Ok(def_dev) = enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia) {
                default_id = get_device_id(&def_dev);
                default_name = get_device_name(&def_dev).unwrap_or_else(|| "Output device".to_string());
                if let Ok(vol) = def_dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
                    master_volume = vol.GetMasterVolumeLevelScalar().unwrap_or(0.0);
                    is_master_muted = vol.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                    let _ = vol.RegisterControlChangeNotify(&self.default_volume_cb);
                    self.default_volume = Some(vol);
                }
            }

            let mut devices = Vec::new();
            if let Ok(collection) = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) {
                let count = collection.GetCount().unwrap_or(0);
                for i in 0..count {
                    let Ok(dev) = collection.Item(i) else {
                        continue;
                    };
                    let Some(dev_id) = get_device_id(&dev) else {
                        continue;
                    };
                    let name = get_device_name(&dev).unwrap_or_else(|| "Audio device".to_string());
                    let is_default = default_id
                        .as_deref()
                        .map(|d| d.eq_ignore_ascii_case(&dev_id))
                        .unwrap_or(false);
                    devices.push(AudioDeviceInfo {
                        id: dev_id,
                        name,
                        is_default,
                    });

                    if let Ok(mgr) = dev.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) {
                        let notif: IAudioSessionNotification =
                            SessionNotification { tx: self.tx.clone() }.into();
                        let _ = mgr.RegisterSessionNotification(&notif);
                        if let Ok(sess_enum) = mgr.GetSessionEnumerator() {
                            let s_count = sess_enum.GetCount().unwrap_or(0);
                            for j in 0..s_count {
                                if let Ok(ctrl) = sess_enum.GetSession(j) {
                                    self.try_track_session(ctrl);
                                }
                            }
                        }
                        self.managers.push((mgr, notif));
                    }
                }
            }

            devices.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));

            let active_device_ids: HashSet<String> =
                devices.iter().map(|d| d.id.to_ascii_lowercase()).collect();

            let mut app_groups = Vec::new();
            for (key, indices) in &self.groups {
                if indices.is_empty() {
                    continue;
                }
                let snaps: Vec<SessionSnapshot> =
                    indices.iter().map(|&idx| self.sessions[idx].snapshot.clone()).collect();
                let primary = snaps
                    .iter()
                    .find(|s| s.exe_path.is_some())
                    .unwrap_or(&snaps[0]);
                let is_system = key == SYSTEM_SOUNDS_KEY;
                let mut routed_id = None;
                if !is_system && self.router.is_available() {
                    for s in &snaps {
                        if s.pid != 0 {
                            if let Some(dev_id) = self.router.get_persisted_output_device(s.pid) {
                                if active_device_ids.contains(&dev_id.to_ascii_lowercase()) {
                                    routed_id = Some(dev_id);
                                    break;
                                }
                            }
                        }
                    }
                }

                app_groups.push(AppAudioGroup {
                    group_key: key.clone(),
                    display_name: clean_display_name(primary),
                    exe_path: primary.exe_path.clone(),
                    icon_path: primary.icon_path.clone(),
                    is_system_sounds: is_system,
                    primary_pid: primary.pid,
                    volume: compute_group_volume(&snaps),
                    is_muted: compute_group_muted(&snaps),
                    routed_device_id: routed_id,
                });
            }

            app_groups.sort_by(|a, b| {
                b.is_system_sounds
                    .cmp(&a.is_system_sounds)
                    .then_with(|| a.display_name.to_lowercase().cmp(&b.display_name.to_lowercase()))
            });

            let snap = AudioStateSnapshot {
                output_devices: devices,
                default_device_name: default_name,
                master_volume,
                is_master_muted,
                app_groups,
                routing_available: self.router.is_available(),
            };

            if let Ok(mut guard) = self.snapshot_out.write() {
                *guard = snap;
            }
            self.notify_ui();
        }
    }

    unsafe fn try_track_session(&mut self, control: IAudioSessionControl) {
        if control.GetState().ok() == Some(AudioSessionStateExpired) {
            return;
        }
        let Ok(ctrl2) = control.cast::<IAudioSessionControl2>() else {
            return;
        };
        let Ok(volume) = control.cast::<ISimpleAudioVolume>() else {
            return;
        };

        let pid = ctrl2.GetProcessId().unwrap_or(0);
        let is_system = ctrl2.IsSystemSoundsSession() == S_OK || pid == 0;
        let exe_path = if !is_system && pid != 0 {
            query_exe_path(pid)
        } else {
            None
        };
        let display_name = pwstr_to_string_opt(control.GetDisplayName().ok()).unwrap_or_default();
        let icon_path = pwstr_to_string_opt(control.GetIconPath().ok());
        let vol = volume.GetMasterVolume().unwrap_or(1.0);
        let muted = volume.GetMute().map(|b| b.as_bool()).unwrap_or(false);

        let snap = SessionSnapshot {
            pid,
            is_system_sounds: is_system,
            display_name,
            exe_path,
            icon_path,
            volume: vol,
            is_muted: muted,
        };
        let key = compute_grouping_key(&snap);
        let events: IAudioSessionEvents = SessionEvents { tx: self.tx.clone() }.into();
        let _ = control.RegisterAudioSessionNotification(&events);

        let idx = self.sessions.len();
        self.sessions.push(TrackedSession {
            control,
            volume,
            events,
            snapshot: snap,
        });
        self.groups.entry(key).or_default().push(idx);
    }

    fn apply_master_volume_notified(&mut self, volume: f32, muted: bool) {
        if let Ok(mut guard) = self.snapshot_out.write() {
            guard.master_volume = volume.clamp(0.0, 1.0);
            guard.is_master_muted = muted;
        }
        self.notify_ui();
    }
}

fn run_audio_worker(
    tx: Sender<AudioCommand>,
    rx: Receiver<AudioCommand>,
    snapshot_out: Arc<RwLock<AudioStateSnapshot>>,
    notify_hwnd: isize,
    ready_tx: Sender<()>,
) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);

        let endpoint_client: IMMNotificationClient =
            EndpointNotification { tx: tx.clone() }.into();
        let default_volume_cb: IAudioEndpointVolumeCallback =
            VolumeCallback { tx: tx.clone() }.into();

        let enumerator =
            CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL).ok();
        if let Some(en) = &enumerator {
            let _ = en.RegisterEndpointNotificationCallback(&endpoint_client);
        }

        let mut state = WorkerState {
            tx: tx.clone(),
            snapshot_out,
            notify_hwnd,
            router: AudioPolicyRouter::new(),
            enumerator,
            endpoint_client,
            default_volume: None,
            default_volume_cb,
            managers: Vec::new(),
            sessions: Vec::new(),
            groups: HashMap::new(),
        };

        state.rebuild_snapshot();
        let _ = ready_tx.send(());

        let mut needs_refresh = false;
        loop {
            let cmd = if needs_refresh {
                match rx.recv_timeout(Duration::from_millis(45)) {
                    Ok(c) => c,
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        needs_refresh = false;
                        state.rebuild_snapshot();
                        continue;
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            } else {
                match rx.recv() {
                    Ok(c) => c,
                    Err(_) => break,
                }
            };

            match cmd {
                AudioCommand::Refresh => {
                    needs_refresh = true;
                }
                AudioCommand::MasterVolumeNotified(v, m) => {
                    state.apply_master_volume_notified(v, m);
                }
                AudioCommand::SetMasterVolume(v) => {
                    if let Some(vol) = &state.default_volume {
                        let _ = vol.SetMasterVolumeLevelScalar(v.clamp(0.0, 1.0), std::ptr::null());
                    }
                }
                AudioCommand::ToggleMasterMute => {
                    if let Some(vol) = &state.default_volume {
                        let cur = vol.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                        let _ = vol.SetMute(!cur, std::ptr::null());
                    }
                }
                AudioCommand::SetDefaultDevice(id) => {
                    if set_default_playback_device(&id) {
                        needs_refresh = true;
                    }
                }
                AudioCommand::SetGroupVolume(key, v) => {
                    let clamped = v.clamp(0.0, 1.0);
                    if let Some(indices) = state.groups.get(&key) {
                        for &idx in indices {
                            let _ = state.sessions[idx]
                                .volume
                                .SetMasterVolume(clamped, std::ptr::null());
                            state.sessions[idx].snapshot.volume = clamped;
                        }
                    }
                    if let Ok(mut guard) = state.snapshot_out.write() {
                        if let Some(g) = guard.app_groups.iter_mut().find(|g| g.group_key == key) {
                            g.volume = clamped;
                        }
                    }
                }
                AudioCommand::SetGroupMute(key, m) => {
                    if let Some(indices) = state.groups.get(&key) {
                        for &idx in indices {
                            let _ = state.sessions[idx].volume.SetMute(m, std::ptr::null());
                            state.sessions[idx].snapshot.is_muted = m;
                        }
                    }
                    if let Ok(mut guard) = state.snapshot_out.write() {
                        if let Some(g) = guard.app_groups.iter_mut().find(|g| g.group_key == key) {
                            g.is_muted = m;
                        }
                    }
                }
                AudioCommand::SetGroupOutputDevice(key, dev_id) => {
                    let mut pids = HashSet::new();
                    if let Some(indices) = state.groups.get(&key) {
                        for &idx in indices {
                            let pid = state.sessions[idx].snapshot.pid;
                            if pid != 0 {
                                pids.insert(pid);
                            }
                        }
                    }
                    for pid in pids {
                        state
                            .router
                            .set_persisted_output_device(pid, dev_id.as_deref());
                    }
                    thread::sleep(Duration::from_millis(120));
                    state.rebuild_snapshot();
                }
                AudioCommand::ResetAllApps => {
                    for s in &mut state.sessions {
                        let _ = s.volume.SetMasterVolume(1.0, std::ptr::null());
                        let _ = s.volume.SetMute(false, std::ptr::null());
                    }
                    state.router.clear_all_persisted_defaults();
                    thread::sleep(Duration::from_millis(120));
                    state.rebuild_snapshot();
                }
                AudioCommand::Shutdown => break,
            }
        }

        state.cleanup();
        if let Some(en) = state.enumerator.take() {
            let _ = en.UnregisterEndpointNotificationCallback(&state.endpoint_client);
        }
        drop(state);
        CoUninitialize();
    }
}

unsafe fn get_device_id(dev: &IMMDevice) -> Option<String> {
    pwstr_to_string_opt(dev.GetId().ok())
}

unsafe fn get_device_name(dev: &IMMDevice) -> Option<String> {
    let store = dev.OpenPropertyStore(STGM_READ).ok()?;
    let mut prop = store.GetValue(&PKEY_Device_FriendlyName).ok()?;
    let res = PropVariantToStringAlloc(&prop)
        .ok()
        .and_then(|p| pwstr_to_string_opt(Some(p)));
    let _ = windows::Win32::System::Com::StructuredStorage::PropVariantClear(&mut prop);
    res
}

unsafe fn pwstr_to_string_opt(ptr: Option<windows::core::PWSTR>) -> Option<String> {
    let p = ptr?;
    if p.is_null() {
        return None;
    }
    let s = p.to_string().ok();
    CoTaskMemFree(Some(p.0 as *const _));
    s
}

fn query_exe_path(pid: u32) -> Option<String> {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = vec![0u16; 1024];
        let mut size = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(buf.as_mut_ptr()),
            &mut size,
        )
        .is_ok();
        let _ = windows::Win32::Foundation::CloseHandle(handle);
        if ok && size > 0 {
            Some(String::from_utf16_lossy(&buf[..size as usize]))
        } else {
            None
        }
    }
}

#[implement(IMMNotificationClient)]
struct EndpointNotification {
    tx: Sender<AudioCommand>,
}

impl IMMNotificationClient_Impl for EndpointNotification_Impl {
    fn OnDeviceStateChanged(&self, _id: &PCWSTR, _state: DEVICE_STATE) -> windows::core::Result<()> {
        let _ = self.tx.send(AudioCommand::Refresh);
        Ok(())
    }
    fn OnDeviceAdded(&self, _id: &PCWSTR) -> windows::core::Result<()> {
        let _ = self.tx.send(AudioCommand::Refresh);
        Ok(())
    }
    fn OnDeviceRemoved(&self, _id: &PCWSTR) -> windows::core::Result<()> {
        let _ = self.tx.send(AudioCommand::Refresh);
        Ok(())
    }
    fn OnDefaultDeviceChanged(
        &self,
        flow: EDataFlow,
        _role: ERole,
        _id: &PCWSTR,
    ) -> windows::core::Result<()> {
        if flow == eRender {
            let _ = self.tx.send(AudioCommand::Refresh);
        }
        Ok(())
    }
    fn OnPropertyValueChanged(
        &self,
        _id: &PCWSTR,
        _key: &windows::Win32::UI::Shell::PropertiesSystem::PROPERTYKEY,
    ) -> windows::core::Result<()> {
        Ok(())
    }
}

#[implement(IAudioEndpointVolumeCallback)]
struct VolumeCallback {
    tx: Sender<AudioCommand>,
}

impl IAudioEndpointVolumeCallback_Impl for VolumeCallback_Impl {
    fn OnNotify(&self, pnotify: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> windows::core::Result<()> {
        if !pnotify.is_null() {
            unsafe {
                let data = &*pnotify;
                let _ = self
                    .tx
                    .send(AudioCommand::MasterVolumeNotified(
                        data.fMasterVolume,
                        data.bMuted.as_bool(),
                    ));
            }
        }
        Ok(())
    }
}

#[implement(IAudioSessionNotification)]
struct SessionNotification {
    tx: Sender<AudioCommand>,
}

impl IAudioSessionNotification_Impl for SessionNotification_Impl {
    fn OnSessionCreated(
        &self,
        _newsession: Option<&IAudioSessionControl>,
    ) -> windows::core::Result<()> {
        let _ = self.tx.send(AudioCommand::Refresh);
        Ok(())
    }
}

#[implement(IAudioSessionEvents)]
struct SessionEvents {
    tx: Sender<AudioCommand>,
}

impl IAudioSessionEvents_Impl for SessionEvents_Impl {
    fn OnDisplayNameChanged(
        &self,
        _name: &PCWSTR,
        _ctx: *const GUID,
    ) -> windows::core::Result<()> {
        let _ = self.tx.send(AudioCommand::Refresh);
        Ok(())
    }
    fn OnIconPathChanged(
        &self,
        _path: &PCWSTR,
        _ctx: *const GUID,
    ) -> windows::core::Result<()> {
        let _ = self.tx.send(AudioCommand::Refresh);
        Ok(())
    }
    fn OnSimpleVolumeChanged(
        &self,
        _newvolume: f32,
        _newmute: windows::Win32::Foundation::BOOL,
        _ctx: *const GUID,
    ) -> windows::core::Result<()> {
        let _ = self.tx.send(AudioCommand::Refresh);
        Ok(())
    }
    fn OnChannelVolumeChanged(
        &self,
        _count: u32,
        _vols: *const f32,
        _idx: u32,
        _ctx: *const GUID,
    ) -> windows::core::Result<()> {
        Ok(())
    }
    fn OnGroupingParamChanged(
        &self,
        _id: *const GUID,
        _ctx: *const GUID,
    ) -> windows::core::Result<()> {
        let _ = self.tx.send(AudioCommand::Refresh);
        Ok(())
    }
    fn OnStateChanged(&self, _state: AudioSessionState) -> windows::core::Result<()> {
        let _ = self.tx.send(AudioCommand::Refresh);
        Ok(())
    }
    fn OnSessionDisconnected(
        &self,
        _reason: AudioSessionDisconnectReason,
    ) -> windows::core::Result<()> {
        let _ = self.tx.send(AudioCommand::Refresh);
        Ok(())
    }
}
