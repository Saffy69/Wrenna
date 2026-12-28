use super::{SHELL_NAME, shell};
use std::{
    io::{self, PipeReader, Read},
    os::windows::{
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::{ChildExt, CommandExt},
    },
    path::{Path, PathBuf},
    process::Child,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::ERROR_BROKEN_PIPE,
    System::{
        JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject, TerminateJobObject,
        },
        Pipes::PeekNamedPipe,
        Threading::{CREATE_NO_WINDOW, CREATE_SUSPENDED, ResumeThread},
    },
};

/// Only Wrenna owns the job handle. Closing it also cleans up any remaining
/// descendants when a command finishes or the workbench exits.
pub(super) struct Group(OwnedHandle);

impl Group {
    fn new() -> io::Result<Self> {
        // SAFETY: Null arguments request default security and an unnamed job.
        let handle = unsafe { CreateJobObjectW(null(), null()) };
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: CreateJobObjectW returned a fresh handle owned by this process.
        let job = Self(unsafe { OwnedHandle::from_raw_handle(handle) });
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: The job stays open and the input matches the requested class.
        let ok = unsafe {
            SetInformationJobObject(
                job.0.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of_val(&limits) as u32,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(job)
    }

    fn attach_and_resume(&self, child: &Child) -> io::Result<()> {
        // SAFETY: Both handles remain valid for the call. The shell is still
        // suspended, so it cannot create children before joining our job.
        if unsafe { AssignProcessToJobObject(self.0.as_raw_handle(), child.as_raw_handle()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: Child owns the primary thread handle for the suspended shell.
        if unsafe { ResumeThread(child.main_thread_handle().as_raw_handle()) } == u32::MAX {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    pub(super) fn stop(&self) -> io::Result<()> {
        // SAFETY: This is the private job created for the current command.
        if unsafe { TerminateJobObject(self.0.as_raw_handle(), 1) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

pub(super) fn start(root: &Path, command: &str) -> io::Result<(Child, Group, PipeReader)> {
    // Canonical project paths use the verbatim prefix on Windows. cmd.exe
    // silently switches to the Windows directory for unsupported UNC paths.
    let root = dunce::simplified(root);
    if root.as_os_str().as_encoded_bytes().starts_with(br"\\") {
        return Err(io::Error::other(
            "cmd.exe requires a local drive or mapped project folder.",
        ));
    }
    let system = std::env::var_os("SystemRoot")
        .ok_or_else(|| io::Error::other("Windows system directory is unavailable."))?;
    let program = PathBuf::from(system).join("System32").join(SHELL_NAME);
    let (mut cmd, reader) = shell(root, &program)?;
    let job = Group::new()?;
    // /D disables AutoRun, /S strips the outer pair of quotes. Only the
    // command entered by the user goes through cmd's command-line parser.
    let mut child = cmd
        .creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED)
        .args(["/D", "/S", "/C"])
        .raw_arg(format!("\"{command}\""))
        .spawn()?;
    if let Err(error) = job.attach_and_resume(&child) {
        let _ = child.kill();
        let _ = child.wait();
        return Err(error);
    }
    Ok((child, job, reader))
}

pub(super) fn read_available(reader: &mut PipeReader, buf: &mut [u8]) -> io::Result<usize> {
    let mut available = 0;
    // SAFETY: This thread owns the sole reader. Peek only requests a byte
    // count, so it needs no output buffer and cannot consume the data.
    let ok = unsafe {
        PeekNamedPipe(
            reader.as_raw_handle(),
            null_mut(),
            0,
            null_mut(),
            &mut available,
            null_mut(),
        )
    };
    if ok == 0 {
        let error = io::Error::last_os_error();
        if error.raw_os_error() == Some(ERROR_BROKEN_PIPE as i32) {
            return Ok(0);
        }
        return Err(error);
    }
    if available == 0 {
        return Err(io::ErrorKind::WouldBlock.into());
    }
    let n = buf.len().min(available as usize);
    reader.read(&mut buf[..n])
}
