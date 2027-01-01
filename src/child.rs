//! Child processes that should end when Periscope ends.

use std::process::{Child, Command};

/// Purpose: Ask the OS to kill the child if Periscope dies without running destructors.
/// Rationale: A leftover QEMU or GDB server keeps the port or the probe, and the next Run then fails.
/// Reference: Req: SSS-014, plans/20261231_202833_github-actions-deb-and-windows-exe.md
/// Reference: Req: SSS-074, plans/20261231_202833_github-actions-deb-and-windows-exe.md
pub fn prepare(cmd: &mut Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        unsafe {
            cmd.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                Ok(())
            });
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        cmd.creation_flags(CREATE_NEW_PROCESS_GROUP);
    }
}

/// Holds a Windows job that kills assigned children when Periscope exits. Empty on Unix.
pub struct KillJob {
    #[cfg(windows)]
    handle: windows_sys::Win32::Foundation::HANDLE,
}

impl KillJob {
    /// Purpose: Put `child` in a job that dies with this process.
    /// Reference: Req: SSS-014, plans/20261231_202833_github-actions-deb-and-windows-exe.md
    pub fn attach(child: &Child) -> std::io::Result<Self> {
        #[cfg(not(windows))]
        {
            let _ = child;
            Ok(Self {})
        }
        #[cfg(windows)]
        {
            use std::os::windows::io::AsRawHandle;
            use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
            use windows_sys::Win32::System::JobObjects::{
                AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
                SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            };
            unsafe {
                let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if handle.is_null() {
                    return Err(std::io::Error::last_os_error());
                }
                let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let ok = SetInformationJobObject(
                    handle,
                    JobObjectExtendedLimitInformation,
                    &info as *const _ as *const _,
                    std::mem::size_of_val(&info) as u32,
                );
                if ok == 0 {
                    CloseHandle(handle);
                    return Err(std::io::Error::last_os_error());
                }
                if AssignProcessToJobObject(handle, child.as_raw_handle() as HANDLE) == 0 {
                    CloseHandle(handle);
                    return Err(std::io::Error::last_os_error());
                }
                Ok(Self { handle })
            }
        }
    }
}

#[cfg(windows)]
impl Drop for KillJob {
    fn drop(&mut self) {
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.handle);
        }
    }
}
