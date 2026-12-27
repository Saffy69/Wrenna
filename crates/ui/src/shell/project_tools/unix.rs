use super::{SHELL_NAME, shell};
use rustix::{
    fs::{OFlags, fcntl_setfl},
    process::{Pid, Signal, kill_process_group},
};
use std::{
    io::{self, PipeReader, Read},
    os::unix::process::CommandExt,
    path::Path,
    process::Child,
};

pub(super) struct Group(Pid);

impl Group {
    pub(super) fn stop(&self) -> io::Result<()> {
        kill_process_group(self.0, Signal::KILL)?;
        Ok(())
    }
}

pub(super) fn start(root: &Path, command: &str) -> io::Result<(Child, Group, PipeReader)> {
    let (mut cmd, reader) = shell(root, Path::new(SHELL_NAME))?;
    fcntl_setfl(&reader, OFlags::NONBLOCK)?;
    let child = cmd.args(["-c", command]).process_group(0).spawn()?;
    let group = Group(Pid::from_child(&child));
    Ok((child, group, reader))
}

pub(super) fn read_available(reader: &mut PipeReader, buf: &mut [u8]) -> io::Result<usize> {
    reader.read(buf)
}
