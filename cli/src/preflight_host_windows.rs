//! The free memory and disk of a Windows host for `coor preflight` (NeoTech/agent-swarm#676); from the public Win32 documentation of `GlobalMemoryStatusEx` and `GetDiskFreeSpaceExW`.

use std::ptr::{null, null_mut};

use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

/// The physical memory that is available now, in MB.
pub fn memory_mb() -> Option<u64> {
    // SAFETY: the structure has only numbers, and zero is valid for each.
    let mut status: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    status.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
    // SAFETY: `status` lives during the call and has its size set.
    let ok = unsafe { GlobalMemoryStatusEx(&mut status) };
    (ok != 0).then_some(status.ullAvailPhys / (1024 * 1024))
}

/// The bytes that this user can write on the disk of the current folder.
pub fn disk_bytes() -> Option<u64> {
    let mut free = 0u64;
    // SAFETY: a null name is the disk of the current folder, `free` lives
    // during the call, and the two other results can be null.
    let ok = unsafe { GetDiskFreeSpaceExW(null(), &mut free, null_mut(), null_mut()) };
    (ok != 0).then_some(free)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_free_memory_and_disk_are_measured() {
        assert!(memory_mb().unwrap() > 0);
        assert!(disk_bytes().unwrap() > 0);
    }
}
