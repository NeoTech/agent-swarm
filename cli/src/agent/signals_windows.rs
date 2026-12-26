//! The stop of `coor agent run` on Windows (NeoTech/agent-swarm#676), with the names of signals.rs: a console control handler and a stop-request file set a flag, and a Job Object with "kill on job close" holds each process of a session; from the public Win32 documentation of Job Objects, console control handlers, process creation flags and the tool help library.

use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::ptr::null;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::OnceLock;
use std::time::Duration;

use windows_sys::Win32::Foundation::{BOOL, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Console::{SetConsoleCtrlHandler, CTRL_BREAK_EVENT, CTRL_C_EVENT};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Thread32First, Thread32Next, TH32CS_SNAPTHREAD, THREADENTRY32,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use windows_sys::Win32::System::Threading::{
    OpenThread, ResumeThread, CREATE_NO_WINDOW, CREATE_SUSPENDED, THREAD_SUSPEND_RESUME,
};

use crate::error::CoorError;

/// What asked for the end; 0 for nothing. The log uses the names of the
/// Unix signals, so `coor agent soak` reads one format.
static STOP: AtomicU32 = AtomicU32::new(0);
const INTERRUPT: u32 = 1;
const HANGUP: u32 = 2;
const TERMINATE: u32 = 3;

/// The file that asks this loop for its end ([`watch`]).
static STOP_REQUEST: OnceLock<PathBuf> = OnceLock::new();

/// The time that the handler of a closed console waits. Windows ends the
/// process when the handler returns, or after its own limit (about 5 s).
const CLOSE_WAIT: Duration = Duration::from_secs(30);

/// The exit code of a process that a job ended.
const ENDED: u32 = 1;

/// Windows calls it on its own thread. Ctrl-C and Ctrl-Break only set the
/// flag. For a closed console, a logoff or a shutdown it also waits, so that
/// the loop has time to end its session and to release its leases.
unsafe extern "system" fn on_event(event: u32) -> BOOL {
    if event == CTRL_C_EVENT || event == CTRL_BREAK_EVENT {
        STOP.store(INTERRUPT, Ordering::SeqCst);
    } else {
        STOP.store(HANGUP, Ordering::SeqCst);
        std::thread::sleep(CLOSE_WAIT);
    }
    1
}

/// Catch Ctrl-C, Ctrl-Break and a closed console. The loop reads
/// [`requested`].
pub fn install() {
    // SAFETY: `on_event` has the signature of a console control handler and
    // lives as long as the process.
    unsafe {
        SetConsoleCtrlHandler(Some(on_event), 1);
    }
}

/// Also end when `file` exists. Windows has no SIGTERM: `coor agent service`
/// writes this file (`loop_lock::STOP_REQUEST_FILE`).
pub fn watch(file: PathBuf) {
    let _ = STOP_REQUEST.set(file);
}

/// True after Ctrl-C, Ctrl-Break, a closed console or a stop request.
pub fn requested() -> bool {
    if STOP.load(Ordering::SeqCst) != 0 {
        return true;
    }
    let asked = STOP_REQUEST.get().is_some_and(|file| file.exists());
    if asked {
        STOP.store(TERMINATE, Ordering::SeqCst);
    }
    asked
}

/// The name of the stop: the Unix signal with the same meaning.
pub fn name() -> &'static str {
    match STOP.load(Ordering::SeqCst) {
        INTERRUPT => "SIGINT",
        HANGUP => "SIGHUP",
        _ => "SIGTERM",
    }
}

fn check(ok: BOOL) -> io::Result<()> {
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// Take the ownership of a handle that a Win32 call returned.
fn owned(handle: HANDLE) -> io::Result<OwnedHandle> {
    if handle == 0 || handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the callers give a new, valid handle that only they own, and
    // CloseHandle closes each of these kinds.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle as _) })
}

/// The process tree of one session: a Job Object. A child of a member is a
/// member too. Only the loop holds the handle, so Windows ends the tree also
/// when the loop ends with no cleanup (a crash, a kill).
pub struct Group {
    job: OwnedHandle,
}

impl Group {
    /// Make an empty job.
    pub fn start() -> Result<Group, CoorError> {
        Group::make()
            .map_err(|err| CoorError::Io(format!("cannot make the job of the session: {err}")))
    }

    fn make() -> io::Result<Group> {
        // SAFETY: null pointers are permitted: the default security (the
        // handle is not inherited) and no name.
        let job = owned(unsafe { CreateJobObjectW(null(), null()) })?;
        // SAFETY: the structure has only numbers, and zero is valid for each.
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: the job is open, and the pointer and the size describe
        // `limits`, which lives during the call.
        check(unsafe {
            SetInformationJobObject(
                job.as_raw_handle() as HANDLE,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        })?;
        Ok(Group { job })
    }

    /// Start `command` in the job with no console window. It gets its own
    /// hidden console, so a Ctrl-C reaches only the loop.
    pub fn spawn(&self, command: &mut Command) -> io::Result<Child> {
        self.spawn_with(command, CREATE_NO_WINDOW)
    }

    /// [`Group::spawn`] with these creation flags. The child starts
    /// suspended: it is in the job before it can start a child of its own.
    pub fn spawn_with(&self, command: &mut Command, flags: u32) -> io::Result<Child> {
        let mut child = command.creation_flags(flags | CREATE_SUSPENDED).spawn()?;
        // SAFETY: the job and the process handle of `child` are open.
        let ready = check(unsafe {
            AssignProcessToJobObject(
                self.job.as_raw_handle() as HANDLE,
                child.as_raw_handle() as HANDLE,
            )
        })
        .and_then(|()| resume(child.id()));
        if let Err(err) = ready {
            let _ = child.kill();
            let _ = child.wait();
            return Err(err);
        }
        Ok(child)
    }

    /// End a session whose leader still runs, with each process of it.
    /// Windows has no signal that each program understands, so the end is at
    /// once: `_grace` is for the Unix form of this function.
    pub fn end(self, child: &mut Child, _grace: Duration) {
        self.terminate();
        let _ = child.kill();
        let _ = child.wait();
    }

    /// End the processes that the session left in the background.
    pub fn end_rest(self) {
        self.terminate();
    }

    fn terminate(&self) {
        // SAFETY: the job is open. The drop of the handle ends the job too.
        unsafe {
            TerminateJobObject(self.job.as_raw_handle() as HANDLE, ENDED);
        }
    }
}

/// Let the threads of a process that started suspended run. The standard
/// library does not give the handle of the first thread.
fn resume(process: u32) -> io::Result<()> {
    // SAFETY: a snapshot of all threads; the process id is not used.
    let snapshot = owned(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) })?;
    let handle = snapshot.as_raw_handle() as HANDLE;
    // SAFETY: the structure has only numbers, and zero is valid for each.
    let mut entry: THREADENTRY32 = unsafe { std::mem::zeroed() };
    entry.dwSize = std::mem::size_of::<THREADENTRY32>() as u32;
    let mut resumed = false;
    // SAFETY: the snapshot is open and `entry` has its size set.
    let mut more = unsafe { Thread32First(handle, &mut entry) };
    while more != 0 {
        if entry.th32OwnerProcessID == process {
            // SAFETY: the thread id comes from the snapshot, and the caller
            // holds the process, so its id is not used again.
            let thread =
                owned(unsafe { OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID) })?;
            // SAFETY: the thread handle is open and has the right to resume.
            if unsafe { ResumeThread(thread.as_raw_handle() as HANDLE) } == u32::MAX {
                return Err(io::Error::last_os_error());
            }
            resumed = true;
        }
        // SAFETY: as for the first entry.
        more = unsafe { Thread32Next(handle, &mut entry) };
    }
    if resumed {
        Ok(())
    } else {
        Err(io::Error::other("the new process has no thread"))
    }
}

/// Close the console window of this process, for a loop that the Task
/// Scheduler started. A console of a different process stays open.
pub fn leave_console() {
    // SAFETY: the call has no argument; it fails when there is no console.
    unsafe {
        windows_sys::Win32::System::Console::FreeConsole();
    }
}
