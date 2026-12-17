use std::{
    io,
    mem::size_of_val,
    os::windows::ffi::OsStrExt,
    path::Path,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, ERROR_SUCCESS},
    Security::{
        ACL, ACL_REVISION, AddAccessAllowedAceEx,
        Authorization::{SE_FILE_OBJECT, SetNamedSecurityInfoW},
        DACL_SECURITY_INFORMATION, GetTokenInformation, InitializeAcl,
        PROTECTED_DACL_SECURITY_INFORMATION, SUB_CONTAINERS_AND_OBJECTS_INHERIT, TOKEN_QUERY,
        TOKEN_USER, TokenUser,
    },
    Storage::FileSystem::FILE_ALL_ACCESS,
    System::Threading::{GetCurrentProcess, OpenProcessToken},
};

// Install one inheritable ACE before creating files in this directory.
pub(super) fn protect(root: &Path) -> io::Result<()> {
    let path: Vec<u16> = root.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut token = null_mut();
    // Both buffers have pointer alignment and room for a maximum-sized user SID.
    let mut user = [0usize; 64];
    let mut storage = [0usize; 64];
    let acl = storage.as_mut_ptr().cast::<ACL>();
    let mut length = 0;
    // SAFETY: the path is NUL-terminated. The SID is borrowed from user and
    // the ACL from storage. Both outlive the calls, including the final setter.
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err(io::Error::last_os_error());
        }
        let ok = GetTokenInformation(
            token,
            TokenUser,
            user.as_mut_ptr().cast(),
            size_of_val(&user) as u32,
            &mut length,
        );
        let error = io::Error::last_os_error();
        CloseHandle(token);
        if ok == 0 {
            return Err(error);
        }
        let sid = (*user.as_ptr().cast::<TOKEN_USER>()).User.Sid;
        if InitializeAcl(acl, size_of_val(&storage) as u32, ACL_REVISION) == 0
            || AddAccessAllowedAceEx(
                acl,
                ACL_REVISION,
                SUB_CONTAINERS_AND_OBJECTS_INHERIT,
                FILE_ALL_ACCESS,
                sid,
            ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let result = SetNamedSecurityInfoW(
            path.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            acl,
            null(),
        );
        if result != ERROR_SUCCESS {
            return Err(io::Error::from_raw_os_error(result as i32));
        }
    }
    Ok(())
}
