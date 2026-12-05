//! Use the SDK's cross-process local memory query with a read-only inherited process.
use super::{ProbeIdentity, ProbeObservation, ProbeStage, ProbeVersion};
use nw_domain::execution::wddm_probe::ProcessLocalMemory;
use std::{
    ffi::{OsString, c_char},
    os::windows::ffi::OsStringExt,
    ptr,
};
use windows_sys::{
    Wdk::Graphics::Direct3D::{
        D3DKMT_CLOSEADAPTER, D3DKMT_MEMORY_SEGMENT_GROUP_LOCAL, D3DKMT_OPENADAPTERFROMLUID,
        D3DKMT_PHYSICAL_ADAPTER_COUNT, D3DKMT_QUERYADAPTERINFO, D3DKMT_QUERYVIDEOMEMORYINFO,
        D3DKMTCloseAdapter, D3DKMTOpenAdapterFromLuid, D3DKMTQueryAdapterInfo,
        D3DKMTQueryVideoMemoryInfo, KMTQAITYPE_PHYSICALADAPTERCOUNT,
    },
    Win32::{
        Foundation::{
            FILETIME, FreeLibrary, GetLastError, HANDLE, HMODULE, LUID, STATUS_SUCCESS,
            STILL_ACTIVE,
        },
        System::{
            LibraryLoader::{
                GetModuleFileNameW, GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
            },
            SystemInformation::GetSystemDirectoryW,
            Threading::{GetCurrentProcessId, GetExitCodeProcess, GetProcessId, GetProcessTimes},
        },
    },
};

type ProbeError = (ProbeStage, Option<u32>);
type ProbeResult<T> = std::result::Result<T, ProbeError>;

#[expect(
    unsafe_code,
    reason = "Capture the failure from the immediately preceding Win32 call"
)]
fn win32(stage: ProbeStage) -> ProbeError {
    // SAFETY: this reads the caller thread's error value without dereferencing memory.
    let code = unsafe { GetLastError() };
    (stage, (code != 0).then_some(code))
}

fn checked_status(status: i32, success: i32, stage: ProbeStage) -> ProbeResult<()> {
    if status == success {
        Ok(())
    } else {
        Err((stage, Some(status as u32)))
    }
}

#[expect(
    unsafe_code,
    reason = "Read process identity from the existing inherited process handle using query-only calls"
)]
fn verify_process(process: HANDLE, expected_creation: u64) -> ProbeResult<()> {
    let stage = ProbeStage::InheritedProcess;
    // SAFETY: Windows validates this opaque handle. The worker does not
    // dereference, reopen, transfer or modify the referenced process.
    let id = unsafe { GetProcessId(process) };
    if id == 0 {
        return Err(win32(stage));
    }
    // SAFETY: Windows reports only the current worker's identifier here.
    if id == unsafe { GetCurrentProcessId() } {
        return Err((stage, None));
    }
    let [mut creation, mut exit, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: all four distinct FILETIME values are writable for this call.
    if unsafe { GetProcessTimes(process, &mut creation, &mut exit, &mut kernel, &mut user) } == 0 {
        return Err(win32(stage));
    }
    let actual_creation =
        (u64::from(creation.dwHighDateTime) << 32) | u64::from(creation.dwLowDateTime);
    if expected_creation != actual_creation {
        return Err((stage, None));
    }
    let mut code = 0;
    // SAFETY: the buffer is a writable DWORD. The parent independently
    // checks the signal state of its original process handle around the probe.
    if unsafe { GetExitCodeProcess(process, &mut code) } == 0 {
        return Err(win32(stage));
    }
    if code != STILL_ACTIVE as u32 {
        return Err((stage, None));
    }
    Ok(())
}

struct CudaLibrary(HMODULE);

impl CudaLibrary {
    #[expect(
        unsafe_code,
        reason = "Load a fixed NVIDIA driver DLL solely from the Windows system directory"
    )]
    fn load() -> ProbeResult<Self> {
        let stage = ProbeStage::CudaLibrary;
        let mut system = [0u16; 1024];
        // SAFETY: Windows writes at most the declared number of UTF-16 units.
        let count =
            unsafe { GetSystemDirectoryW(system.as_mut_ptr(), system.len() as u32) } as usize;
        if count == 0 {
            return Err(win32(stage));
        }
        if count >= system.len() {
            return Err((stage, None));
        }
        let mut dll = system[..count].to_vec();
        dll.extend("\\nvcuda.dll".encode_utf16().chain([0]));
        // SAFETY: this is the fixed absolute path in the native system directory.
        // Dependent library lookup is also restricted to that directory.
        let library =
            unsafe { LoadLibraryExW(dll.as_ptr(), ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
        if library.is_null() {
            return Err(win32(stage));
        }
        let library = Self(library);
        let mut loaded = [0u16; 1024];
        // SAFETY: the live module and writable bounded buffer are valid.
        let count =
            unsafe { GetModuleFileNameW(library.0, loaded.as_mut_ptr(), loaded.len() as u32) }
                as usize;
        if count == 0 {
            return Err(win32(stage));
        }
        if count >= loaded.len()
            || !OsString::from_wide(&loaded[..count])
                .eq_ignore_ascii_case(OsString::from_wide(&dll[..dll.len() - 1]))
        {
            return Err((stage, None));
        }
        Ok(library)
    }
}

impl Drop for CudaLibrary {
    #[expect(
        unsafe_code,
        reason = "Release the one successful LoadLibraryExW reference"
    )]
    fn drop(&mut self) {
        // SAFETY: the stored module owns a single reference. All calls have returned.
        let _ = unsafe { FreeLibrary(self.0) };
    }
}

type CuResult = i32;
type CuDevice = i32;
type CuInit = unsafe extern "system" fn(u32) -> CuResult;
type CuDeviceGetCount = unsafe extern "system" fn(*mut i32) -> CuResult;
type CuDeviceGet = unsafe extern "system" fn(*mut CuDevice, i32) -> CuResult;
type CuDeviceGetUuid = unsafe extern "system" fn(*mut CuUuid, CuDevice) -> CuResult;
type CuDeviceGetLuid = unsafe extern "system" fn(*mut c_char, *mut u32, CuDevice) -> CuResult;

#[repr(C)]
struct CuUuid {
    bytes: [c_char; 16],
}

#[expect(
    unsafe_code,
    reason = "Call the CUDA Driver API's documented device management signatures from the pinned system library"
)]
fn reviewed_luid(identity: &ProbeIdentity) -> ProbeResult<[u8; 8]> {
    let library = CudaLibrary::load()?;
    macro_rules! symbol {
        ($name:literal, $signature:ty) => {{
            // SAFETY: the module remains referenced and the export name is terminated.
            let address = unsafe { GetProcAddress(library.0, concat!($name, "\0").as_ptr()) }
                .ok_or_else(|| win32(ProbeStage::CudaSymbol))?;
            // SAFETY: each literal below is paired with its CUDA Driver API ABI
            // on Windows x64 and called only while this module reference is live.
            unsafe {
                std::mem::transmute::<unsafe extern "system" fn() -> isize, $signature>(address)
            }
        }};
    }
    let init = symbol!("cuInit", CuInit);
    let count_devices = symbol!("cuDeviceGetCount", CuDeviceGetCount);
    let get_device = symbol!("cuDeviceGet", CuDeviceGet);
    let get_uuid = symbol!("cuDeviceGetUuid", CuDeviceGetUuid);
    let get_luid = symbol!("cuDeviceGetLuid", CuDeviceGetLuid);

    // SAFETY: the CUDA Driver API requires a zero initialization flag.
    checked_status(unsafe { init(0) }, 0, ProbeStage::CudaInitialization)?;
    let mut count = 0;
    // SAFETY: the writable i32 matches the driver API's int output.
    checked_status(
        unsafe { count_devices(&mut count) },
        0,
        ProbeStage::CudaDeviceCount,
    )?;
    const MAX_CUDA_DEVICES: i32 = 64;
    if !(1..=MAX_CUDA_DEVICES).contains(&count) {
        return Err((ProbeStage::CudaDeviceCount, None));
    }
    let expected = identity
        .gpu_uuid
        .as_str()
        .strip_prefix("GPU-")
        .and_then(|uuid| uuid::Uuid::parse_str(uuid).ok())
        .ok_or((ProbeStage::CudaDeviceIdentity, None))?;
    let mut selected = None;
    for ordinal in 0..count {
        let mut device = 0;
        // SAFETY: this ordinal is within the checked count reported by CUDA.
        checked_status(
            unsafe { get_device(&mut device, ordinal) },
            0,
            ProbeStage::CudaDeviceIdentity,
        )?;
        let mut uuid = CuUuid { bytes: [0; 16] };
        // SAFETY: the returned device handle and the 16-byte UUID buffer match the driver ABI.
        checked_status(
            unsafe { get_uuid(&mut uuid, device) },
            0,
            ProbeStage::CudaDeviceIdentity,
        )?;
        if uuid.bytes.map(|byte| byte as u8) != *expected.as_bytes() {
            continue;
        }
        if selected.replace(device).is_some() {
            return Err((ProbeStage::CudaDeviceIdentity, None));
        }
    }
    let device = selected.ok_or((ProbeStage::CudaDeviceIdentity, None))?;

    let mut luid = [0u8; 8];
    let mut node_mask = 0;
    // SAFETY: both output buffers use the fixed Windows CUDA LUID and UINT layouts.
    checked_status(
        unsafe { get_luid(luid.as_mut_ptr().cast(), &mut node_mask, device) },
        0,
        ProbeStage::CudaLuid,
    )?;
    if node_mask != 1 || luid == [0; 8] {
        return Err((ProbeStage::CudaLuid, None));
    }
    Ok(luid)
}

struct Adapter(u32);

impl Adapter {
    #[expect(
        unsafe_code,
        reason = "Map and close only the exact CUDA-matched Windows adapter"
    )]
    fn open(luid: [u8; 8]) -> ProbeResult<Self> {
        let [a, b, c, d, e, f, g, h] = luid;
        let mut info = D3DKMT_OPENADAPTERFROMLUID {
            AdapterLuid: LUID {
                LowPart: u32::from_le_bytes([a, b, c, d]),
                HighPart: i32::from_le_bytes([e, f, g, h]),
            },
            hAdapter: 0,
        };
        // SAFETY: the SDK struct is initialized and writable for its native call.
        let status = unsafe { D3DKMTOpenAdapterFromLuid(&mut info) };
        checked_status(status, STATUS_SUCCESS, ProbeStage::AdapterOpen)?;
        if info.hAdapter == 0 {
            return Err((ProbeStage::AdapterOpen, None));
        }
        Ok(Self(info.hAdapter))
    }

    #[expect(
        unsafe_code,
        reason = "Query one physical adapter and its local usage for the inherited process without modifying video-memory state"
    )]
    fn local_memory(&self, process: HANDLE) -> ProbeResult<ProcessLocalMemory> {
        let mut physical = D3DKMT_PHYSICAL_ADAPTER_COUNT::default();
        let mut topology = D3DKMT_QUERYADAPTERINFO {
            hAdapter: self.0,
            Type: KMTQAITYPE_PHYSICALADAPTERCOUNT,
            pPrivateDriverData: ptr::from_mut(&mut physical).cast(),
            PrivateDriverDataSize: std::mem::size_of::<D3DKMT_PHYSICAL_ADAPTER_COUNT>() as u32,
        };
        // SAFETY: the typed data buffer covers exactly the requested topology record.
        let status = unsafe { D3DKMTQueryAdapterInfo(&mut topology) };
        checked_status(status, STATUS_SUCCESS, ProbeStage::AdapterTopology)?;
        if physical.Count != 1 {
            return Err((ProbeStage::AdapterTopology, None));
        }

        let mut info = D3DKMT_QUERYVIDEOMEMORYINFO {
            hProcess: process,
            hAdapter: self.0,
            MemorySegmentGroup: D3DKMT_MEMORY_SEGMENT_GROUP_LOCAL,
            PhysicalAdapterIndex: 0,
            ..Default::default()
        };
        // SAFETY: the app supplied a non-null query-only handle for the exact
        // process and the SDK requires PROCESS_QUERY_INFORMATION on this field.
        // Physical index zero is the only index of the verified unlinked adapter.
        let status = unsafe { D3DKMTQueryVideoMemoryInfo(&mut info) };
        checked_status(status, STATUS_SUCCESS, ProbeStage::LocalUsage)?;
        Ok(ProcessLocalMemory {
            budget_bytes: info.Budget,
            current_usage_bytes: info.CurrentUsage,
            current_reservation_bytes: info.CurrentReservation,
            available_for_reservation_bytes: info.AvailableForReservation,
        })
    }

    #[expect(
        unsafe_code,
        reason = "Release the exact WDDM adapter handle with the SDK close call"
    )]
    fn close(self) -> ProbeResult<()> {
        // SAFETY: the handle is the one successfully opened in this worker.
        let status = unsafe { D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: self.0 }) };
        checked_status(status, STATUS_SUCCESS, ProbeStage::AdapterClose)
    }
}

fn measure(
    process: HANDLE,
    identity: &ProbeIdentity,
    version: ProbeVersion,
) -> ProbeResult<ProbeObservation> {
    verify_process(process, identity.creation_filetime)?;
    let luid = reviewed_luid(identity)?;
    let adapter = Adapter::open(luid)?;
    let result = adapter.local_memory(process);
    adapter.close()?;
    let memory = result?;
    verify_process(process, identity.creation_filetime)?;
    let adapter_luid = hex::encode(luid);
    Ok(match version {
        ProbeVersion::Usage => ProbeObservation::Measured {
            adapter_luid,
            current_usage_bytes: memory.current_usage_bytes,
        },
        ProbeVersion::Budget => ProbeObservation::MeasuredBudget {
            adapter_luid,
            memory,
        },
    })
}

pub(super) fn observe(
    handle: usize,
    identity: &ProbeIdentity,
    version: ProbeVersion,
) -> ProbeObservation {
    // Borrow the inherited handle instead of adopting an arbitrary numeric
    // value. The parent accepts closure only after Windows reaps this worker.
    measure(handle as HANDLE, identity, version).unwrap_or_else(|(stage, native_status)| {
        ProbeObservation::Failed {
            stage,
            native_status,
        }
    })
}
