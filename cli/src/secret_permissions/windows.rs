//! Credential DACLs using Microsoft Learn's Creating a DACL and Security Descriptor Operations.

use std::ffi::c_void;
use std::fs::File;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::path::{Component, Path, Prefix};
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{
    LocalFree, GENERIC_ALL, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo, SetSecurityInfo,
    SDDL_REVISION_1, SE_FILE_OBJECT,
};
use windows_sys::Win32::Security::{
    EqualSid, GetAce, GetSecurityDescriptorControl, GetSecurityDescriptorDacl, IsWellKnownSid,
    WinBuiltinAdministratorsSid, WinCreatorOwnerRightsSid, WinLocalSystemSid, ACCESS_ALLOWED_ACE,
    ACE_HEADER, ACL, DACL_SECURITY_INFORMATION, INHERIT_ONLY_ACE, OWNER_SECURITY_INFORMATION,
    PROTECTED_DACL_SECURITY_INFORMATION, SECURITY_ATTRIBUTES, SE_DACL_PROTECTED,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, CREATE_NEW, FILE_ALL_ACCESS, FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_REPARSE_POINT,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_DATA, FILE_SHARE_DELETE,
    FILE_SHARE_READ, FILE_SHARE_WRITE, READ_CONTROL, WRITE_DAC, WRITE_OWNER,
};
use windows_sys::Win32::System::SystemServices::{ACCESS_ALLOWED_ACE_TYPE, ACCESS_DENIED_ACE_TYPE};

const OWNER_ONLY: &str = "D:P(A;;FA;;;OW)";

struct LocalDescriptor(*mut c_void);

impl Drop for LocalDescriptor {
    fn drop(&mut self) {
        // Both Win32 descriptor allocation functions require LocalFree.
        unsafe { LocalFree(self.0) };
    }
}

impl LocalDescriptor {
    fn from_sddl(sddl: &str) -> io::Result<Self> {
        let wide: Vec<_> = sddl.encode_utf16().chain([0]).collect();
        let mut descriptor = Self(null_mut());
        // The input is NUL-terminated and descriptor receives a LocalAlloc pointer.
        if unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                wide.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor.0,
                null_mut(),
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(descriptor)
    }
}

struct FileSecurity {
    descriptor: LocalDescriptor,
    owner: *mut c_void,
    dacl: *mut ACL,
}

fn status(code: u32) -> io::Result<()> {
    if code == 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(code as i32))
    }
}

fn descriptor(file: &File) -> io::Result<FileSecurity> {
    let mut info = FileSecurity {
        descriptor: LocalDescriptor(null_mut()),
        owner: null_mut(),
        dacl: null_mut(),
    };
    // The returned owner and DACL point into the owned descriptor.
    status(unsafe {
        GetSecurityInfo(
            file.as_raw_handle() as HANDLE,
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &mut info.owner,
            null_mut(),
            &mut info.dacl,
            null_mut(),
            &mut info.descriptor.0,
        )
    })?;
    Ok(info)
}

impl FileSecurity {
    fn ace(&self, index: u32) -> io::Result<*const ACE_HEADER> {
        let mut ace = null_mut();
        // The caller enumerates indices of this descriptor's non-null DACL.
        if unsafe { GetAce(self.dacl, index, &mut ace) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(ace.cast())
    }

    fn allows_private_read(&self) -> io::Result<bool> {
        if self.dacl.is_null() || self.owner.is_null() {
            return Ok(false);
        }
        // Win32 supplies the validated ACL and ACE layouts. The descriptor
        // keeps the ACL, owner and variable-length SIDs alive for this loop.
        unsafe {
            for index in 0..u32::from((*self.dacl).AceCount) {
                let header = self.ace(index)?;
                if u32::from((*header).AceFlags) & INHERIT_ONLY_ACE != 0 {
                    continue;
                }
                match u32::from((*header).AceType) {
                    ACCESS_DENIED_ACE_TYPE => {}
                    ACCESS_ALLOWED_ACE_TYPE => {
                        let ace = header.cast::<ACCESS_ALLOWED_ACE>();
                        let sid = (&raw const (*ace).SidStart).cast_mut().cast();
                        let sensitive =
                            FILE_READ_DATA | GENERIC_READ | GENERIC_ALL | WRITE_DAC | WRITE_OWNER;
                        if (*ace).Mask & sensitive != 0
                            && EqualSid(sid, self.owner) == 0
                            && IsWellKnownSid(sid, WinCreatorOwnerRightsSid) == 0
                            && IsWellKnownSid(sid, WinLocalSystemSid) == 0
                            && IsWellKnownSid(sid, WinBuiltinAdministratorsSid) == 0
                        {
                            return Ok(false);
                        }
                    }
                    // Refuse ACE types whose access rules this check cannot verify.
                    _ => return Ok(false),
                }
            }
        }
        Ok(true)
    }

    fn owner_only(&self) -> io::Result<bool> {
        let mut control = 0;
        let mut revision = 0;
        // Win32 provides the descriptor, ACL and ACE layouts and lifetimes.
        unsafe {
            if GetSecurityDescriptorControl(self.descriptor.0, &mut control, &mut revision) == 0 {
                return Err(io::Error::last_os_error());
            }
            if control & SE_DACL_PROTECTED == 0 || self.dacl.is_null() || (*self.dacl).AceCount != 1
            {
                return Ok(false);
            }
            let header = self.ace(0)?;
            if u32::from((*header).AceType) != ACCESS_ALLOWED_ACE_TYPE || (*header).AceFlags != 0 {
                return Ok(false);
            }
            let ace = header.cast::<ACCESS_ALLOWED_ACE>();
            let sid = (&raw const (*ace).SidStart).cast_mut().cast();
            Ok(
                (*ace).Mask == FILE_ALL_ACCESS
                    && IsWellKnownSid(sid, WinCreatorOwnerRightsSid) != 0,
            )
        }
    }
}

pub(super) fn check(file: &File) -> io::Result<bool> {
    descriptor(file)?.allows_private_read()
}

pub(crate) fn open_new_private(path: &Path) -> io::Result<File> {
    let path = std::path::absolute(path)?;
    let mut wide: Vec<_> = path.as_os_str().encode_wide().collect();
    if wide.contains(&0) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "NUL in path"));
    }
    // Verbatim drive and UNC paths bypass the legacy MAX_PATH limit, as
    // with Rust's standard Windows file operations.
    if wide.len() >= 248 {
        if let Some(Component::Prefix(prefix)) = path.components().next() {
            match prefix.kind() {
                Prefix::Disk(_) => drop(wide.splice(..0, r"\\?\".encode_utf16())),
                Prefix::UNC(..) => drop(wide.splice(..2, r"\\?\UNC\".encode_utf16())),
                _ => {}
            }
        }
    }
    wide.push(0);
    let descriptor_for_create = LocalDescriptor::from_sddl(OWNER_ONLY)?;
    let security = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor_for_create.0,
        bInheritHandle: 0,
    };
    // CREATE_NEW refuses existing names. The protected DACL applies at creation.
    let handle = unsafe {
        CreateFileW(
            wide.as_ptr(),
            GENERIC_WRITE | READ_CONTROL,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            &security,
            CREATE_NEW,
            FILE_ATTRIBUTE_NORMAL,
            0,
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // A successful CreateFileW returns a handle owned by this File.
    let file = unsafe { File::from_raw_handle(handle as _) };
    match descriptor(&file).and_then(|info| info.owner_only()) {
        Ok(true) => Ok(file),
        result => {
            drop(file);
            let _ = std::fs::remove_file(&path);
            Err(result.err().unwrap_or_else(acl_not_applied))
        }
    }
}

fn acl_not_applied() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "owner-only Windows ACL did not apply",
    )
}

fn open_for_repair(path: &Path) -> io::Result<File> {
    let file = File::options()
        .access_mode(WRITE_DAC | READ_CONTROL)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected a regular file without a reparse point",
        ));
    }
    Ok(file)
}

fn set_dacl(file: &File, sddl: &str) -> io::Result<()> {
    let descriptor = LocalDescriptor::from_sddl(sddl)?;
    let mut present = 0;
    let mut dacl = null_mut();
    let mut defaulted = 0;
    // dacl points into descriptor, which stays alive through SetSecurityInfo.
    if unsafe { GetSecurityDescriptorDacl(descriptor.0, &mut present, &mut dacl, &mut defaulted) }
        == 0
    {
        return Err(io::Error::last_os_error());
    }
    if present == 0 || dacl.is_null() {
        return Err(acl_not_applied());
    }
    status(unsafe {
        SetSecurityInfo(
            file.as_raw_handle() as HANDLE,
            SE_FILE_OBJECT,
            PROTECTED_DACL_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            dacl,
            null_mut(),
        )
    })
}

pub(crate) fn repair(path: &Path) -> io::Result<bool> {
    let file = match open_for_repair(path) {
        Ok(file) => file,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(err) => return Err(err),
    };
    set_dacl(&file, OWNER_ONLY)?;
    if !descriptor(&file)?.owner_only()? {
        return Err(acl_not_applied());
    }
    Ok(true)
}

#[cfg(test)]
#[path = "windows_tests.rs"]
mod tests;
