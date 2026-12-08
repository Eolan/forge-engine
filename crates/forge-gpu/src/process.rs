//! Ending the process once a run has left its GPU device for the process's end (#341, #431).

use std::io::Write;

/// Ends the process at once with exit code `code`, its output flushed: on Windows without the
/// libraries' unloading, elsewhere as [`std::process::exit`].
///
/// A run that leaves its device to the process's end (#341) still had its threads stopped and
/// every library's unloading run when `main` returned: the driver's and Streamline's own threads,
/// still at work on the device, were stopped where they stood, and their libraries' unloading then
/// met their state half torn. About one scripted run in thirty died there, after it had logged its
/// clean exit (a segmentation fault, #431), and the capture scripts read it as a failure.
pub fn end_process(code: u32) -> ! {
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
        // SAFETY: `GetCurrentProcess` returns a pseudo-handle that needs no closing, and
        // terminating this process is what is asked; nothing of it runs after the call.
        unsafe {
            TerminateProcess(GetCurrentProcess(), code);
        }
    }
    std::process::exit(code as i32)
}
