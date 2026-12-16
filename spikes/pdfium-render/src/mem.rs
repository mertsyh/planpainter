//! Process memory counters on Windows (peak working set and peak commit).
#![allow(unsafe_code)]

use windows_sys::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

#[derive(Clone, Copy, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Mem {
    pub working_set: u64,
    pub peak_working_set: u64,
    pub private_commit: u64,
    pub peak_commit: u64,
}

pub fn read() -> Option<Mem> {
    let mut c = PROCESS_MEMORY_COUNTERS_EX {
        cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
        ..Default::default()
    };
    // SAFETY: `c` is a correctly sized, writable PROCESS_MEMORY_COUNTERS_EX;
    // the EX struct starts with the base struct layout, as the API documents.
    let ok = unsafe {
        GetProcessMemoryInfo(
            GetCurrentProcess(),
            (&mut c as *mut PROCESS_MEMORY_COUNTERS_EX).cast::<PROCESS_MEMORY_COUNTERS>(),
            c.cb,
        )
    };
    (ok != 0).then_some(Mem {
        working_set: c.WorkingSetSize as u64,
        peak_working_set: c.PeakWorkingSetSize as u64,
        private_commit: c.PrivateUsage as u64,
        peak_commit: c.PeakPagefileUsage as u64,
    })
}
