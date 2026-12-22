//! Persistent interactive ConPTY terminal session (Windows) with
//! non-Windows pipe fallback for the embedded right-panel workbench.

use crate::core::workspace::strip_ansi;

#[derive(Debug, Clone)]
pub enum PtyEvent {
    Output(String),
    Exited(Option<i32>),
}

/// Normalize raw ConPTY carriage returns/backspaces and VT escapes into readable lines.
pub fn normalize_pty_chunk(raw: &str) -> String {
    let cleaned = strip_ansi(raw);
    let mut out = String::with_capacity(cleaned.len());
    for ch in cleaned.chars() {
        match ch {
            '\r' => {}
            '\x08' => {
                let _ = out.pop();
            }
            '\t' | '\n' => out.push(ch),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

#[cfg(windows)]
mod win_impl {
    use super::{normalize_pty_chunk, PtyEvent};
    use std::ffi::c_void;
    use std::fs::File;
    use std::io::{Read, Write};
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::FromRawHandle;
    use std::path::Path;
    use std::sync::mpsc::Sender;
    use std::sync::{Arc, Mutex};
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Foundation::{CloseHandle, DuplicateHandle, DUPLICATE_SAME_ACCESS, HANDLE};
    use windows::Win32::System::Console::{
        ClosePseudoConsole, CreatePseudoConsole, ResizePseudoConsole, COORD, HPCON,
    };
    use windows::Win32::System::Pipes::CreatePipe;
    use windows::Win32::System::Threading::{
        CreateProcessW, DeleteProcThreadAttributeList, InitializeProcThreadAttributeList,
        TerminateProcess, UpdateProcThreadAttribute, WaitForSingleObject,
        EXTENDED_STARTUPINFO_PRESENT, INFINITE, LPPROC_THREAD_ATTRIBUTE_LIST,
        PROCESS_INFORMATION, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, STARTF_USESTDHANDLES,
        STARTUPINFOEXW,
    };

    struct PtyState {
        hpcon: HPCON,
        process_handle: HANDLE,
    }

    unsafe impl Send for PtyState {}

    pub struct PtySession {
        writer: Arc<Mutex<Option<File>>>,
        state: Arc<Mutex<Option<PtyState>>>,
    }

    impl PtySession {
        pub fn start(cwd: &Path, tx: Sender<PtyEvent>) -> Result<Self, String> {
            let mut pty_in_read = HANDLE::default();
            let mut pty_in_write = HANDLE::default();
            let mut pty_out_read = HANDLE::default();
            let mut pty_out_write = HANDLE::default();

            unsafe {
                CreatePipe(&mut pty_in_read, &mut pty_in_write, None, 0)
                    .map_err(|e| format!("CreatePipe stdin failed: {e}"))?;
                if let Err(e) = CreatePipe(&mut pty_out_read, &mut pty_out_write, None, 0) {
                    let _ = CloseHandle(pty_in_read);
                    let _ = CloseHandle(pty_in_write);
                    return Err(format!("CreatePipe stdout failed: {e}"));
                }
            }

            let size = COORD { X: 110, Y: 34 };
            let hpcon = match unsafe { CreatePseudoConsole(size, pty_in_read, pty_out_write, 0) } {
                Ok(h) => h,
                Err(e) => {
                    unsafe {
                        let _ = CloseHandle(pty_in_read);
                        let _ = CloseHandle(pty_in_write);
                        let _ = CloseHandle(pty_out_read);
                        let _ = CloseHandle(pty_out_write);
                    }
                    return Err(format!("CreatePseudoConsole failed: {e}"));
                }
            };

            // Child owns these pipe ends inside ConPTY now.
            unsafe {
                let _ = CloseHandle(pty_in_read);
                let _ = CloseHandle(pty_out_write);
            }

            let mut attr_size = 0usize;
            unsafe {
                let _ = InitializeProcThreadAttributeList(
                    LPPROC_THREAD_ATTRIBUTE_LIST::default(),
                    1,
                    0,
                    &mut attr_size,
                );
            }
            let mut attr_buf = vec![0u8; attr_size.max(64)];
            let attr_list = LPPROC_THREAD_ATTRIBUTE_LIST(attr_buf.as_mut_ptr() as *mut c_void);

            if let Err(e) =
                unsafe { InitializeProcThreadAttributeList(attr_list, 1, 0, &mut attr_size) }
            {
                unsafe {
                    ClosePseudoConsole(hpcon);
                    let _ = CloseHandle(pty_in_write);
                    let _ = CloseHandle(pty_out_read);
                }
                return Err(format!("InitializeProcThreadAttributeList failed: {e}"));
            }

            if let Err(e) = unsafe {
                UpdateProcThreadAttribute(
                    attr_list,
                    0,
                    PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
                    Some(hpcon.0 as *const c_void),
                    std::mem::size_of::<HPCON>(),
                    None,
                    None,
                )
            } {
                unsafe {
                    DeleteProcThreadAttributeList(attr_list);
                    ClosePseudoConsole(hpcon);
                    let _ = CloseHandle(pty_in_write);
                    let _ = CloseHandle(pty_out_read);
                }
                return Err(format!("UpdateProcThreadAttribute failed: {e}"));
            }

            let mut si = STARTUPINFOEXW::default();
            si.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
            si.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
            si.lpAttributeList = attr_list;

            let mut cmd_wide: Vec<u16> = "powershell.exe -NoLogo -NoExit\0".encode_utf16().collect();
            let dir_str = if cwd.is_dir() {
                cwd.as_os_str()
            } else {
                std::ffi::OsStr::new(".")
            };
            let dir_wide: Vec<u16> = dir_str.encode_wide().chain(std::iter::once(0)).collect();
            let mut pi = PROCESS_INFORMATION::default();

            let spawn_res = unsafe {
                CreateProcessW(
                    PCWSTR::null(),
                    PWSTR(cmd_wide.as_mut_ptr()),
                    None,
                    None,
                    false,
                    EXTENDED_STARTUPINFO_PRESENT,
                    None,
                    PCWSTR(dir_wide.as_ptr()),
                    &si.StartupInfo,
                    &mut pi,
                )
            };

            unsafe {
                DeleteProcThreadAttributeList(attr_list);
            }

            if let Err(e) = spawn_res {
                unsafe {
                    ClosePseudoConsole(hpcon);
                    let _ = CloseHandle(pty_in_write);
                    let _ = CloseHandle(pty_out_read);
                }
                return Err(format!("CreateProcessW powershell failed: {e}"));
            }

            unsafe {
                let _ = CloseHandle(pi.hThread);
            }

            let writer_file = unsafe { File::from_raw_handle(pty_in_write.0 as _) };
            let mut reader_file = unsafe { File::from_raw_handle(pty_out_read.0 as _) };

            let writer = Arc::new(Mutex::new(Some(writer_file)));
            let state = Arc::new(Mutex::new(Some(PtyState {
                hpcon,
                process_handle: pi.hProcess,
            })));

            let tx_out = tx.clone();
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                loop {
                    match reader_file.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            let raw = String::from_utf8_lossy(&buf[..n]);
                            let clean = normalize_pty_chunk(&raw);
                            if !clean.is_empty() {
                                let _ = tx_out.send(PtyEvent::Output(clean));
                            }
                        }
                    }
                }
            });

            let state_wait = state.clone();
            let mut wait_handle_raw: isize = 0;
            unsafe {
                let mut dup = HANDLE::default();
                let cur_proc = windows::Win32::System::Threading::GetCurrentProcess();
                if DuplicateHandle(
                    cur_proc,
                    pi.hProcess,
                    cur_proc,
                    &mut dup,
                    0,
                    false,
                    DUPLICATE_SAME_ACCESS,
                )
                .is_ok()
                {
                    wait_handle_raw = dup.0 as isize;
                }
            }
            std::thread::spawn(move || {
                if wait_handle_raw != 0 {
                    unsafe {
                        let h = HANDLE(wait_handle_raw as *mut c_void);
                        WaitForSingleObject(h, INFINITE);
                        let _ = CloseHandle(h);
                    }
                }
                let _ = tx.send(PtyEvent::Exited(None));
                if let Ok(mut g) = state_wait.lock() {
                    if let Some(st) = g.take() {
                        unsafe {
                            ClosePseudoConsole(st.hpcon);
                            let _ = CloseHandle(st.process_handle);
                        }
                    }
                }
            });

            Ok(Self { writer, state })
        }

        pub fn write_bytes(&self, bytes: &[u8]) -> Result<(), String> {
            let mut g = self.writer.lock().map_err(|_| "pty lock error".to_string())?;
            let Some(file) = g.as_mut() else {
                return Err("PTY session already closed".into());
            };
            file.write_all(bytes).map_err(|e| e.to_string())?;
            file.flush().map_err(|e| e.to_string())
        }

        #[allow(dead_code)]
        pub fn resize(&self, cols: i16, rows: i16) {
            if let Ok(g) = self.state.lock() {
                if let Some(st) = g.as_ref() {
                    let _ = unsafe {
                        ResizePseudoConsole(
                            st.hpcon,
                            COORD {
                                X: cols.max(20),
                                Y: rows.max(6),
                            },
                        )
                    };
                }
            }
        }

        pub fn kill(&self) {
            if let Ok(mut wg) = self.writer.lock() {
                *wg = None;
            }
            if let Ok(mut g) = self.state.lock() {
                if let Some(st) = g.take() {
                    unsafe {
                        let _ = TerminateProcess(st.process_handle, 1);
                        ClosePseudoConsole(st.hpcon);
                        let _ = CloseHandle(st.process_handle);
                    }
                }
            }
        }
    }

    impl Drop for PtySession {
        fn drop(&mut self) {
            self.kill();
        }
    }
}

#[cfg(not(windows))]
mod unix_impl {
    use super::{normalize_pty_chunk, PtyEvent};
    use std::io::{Read, Write};
    use std::path::Path;
    use std::process::{Child, ChildStdin, Command, Stdio};
    use std::sync::mpsc::Sender;
    use std::sync::{Arc, Mutex};

    pub struct PtySession {
        stdin: Arc<Mutex<Option<ChildStdin>>>,
        child: Arc<Mutex<Option<Child>>>,
    }

    impl PtySession {
        pub fn start(cwd: &Path, tx: Sender<PtyEvent>) -> Result<Self, String> {
            let mut child = Command::new("sh")
                .arg("-i")
                .current_dir(cwd)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .map_err(|e| format!("Failed to start shell: {e}"))?;
            let stdin = Arc::new(Mutex::new(child.stdin.take()));
            if let Some(mut out) = child.stdout.take() {
                let tx_out = tx.clone();
                std::thread::spawn(move || {
                    let mut buf = [0u8; 4096];
                    while let Ok(n) = out.read(&mut buf) {
                        if n == 0 {
                            break;
                        }
                        let clean = normalize_pty_chunk(&String::from_utf8_lossy(&buf[..n]));
                        if !clean.is_empty() {
                            let _ = tx_out.send(PtyEvent::Output(clean));
                        }
                    }
                });
            }
            if let Some(mut err) = child.stderr.take() {
                let tx_err = tx.clone();
                std::thread::spawn(move || {
                    let mut buf = [0u8; 4096];
                    while let Ok(n) = err.read(&mut buf) {
                        if n == 0 {
                            break;
                        }
                        let clean = normalize_pty_chunk(&String::from_utf8_lossy(&buf[..n]));
                        if !clean.is_empty() {
                            let _ = tx_err.send(PtyEvent::Output(clean));
                        }
                    }
                    let _ = tx_err.send(PtyEvent::Exited(None));
                });
            }
            Ok(Self {
                stdin,
                child: Arc::new(Mutex::new(Some(child))),
            })
        }

        pub fn write_bytes(&self, bytes: &[u8]) -> Result<(), String> {
            let mut g = self.stdin.lock().map_err(|_| "stdin lock".to_string())?;
            let Some(stdin) = g.as_mut() else {
                return Err("Shell closed".into());
            };
            stdin.write_all(bytes).map_err(|e| e.to_string())?;
            stdin.flush().map_err(|e| e.to_string())
        }

        #[allow(dead_code)]
        pub fn resize(&self, _cols: i16, _rows: i16) {}

        pub fn kill(&self) {
            if let Ok(mut g) = self.stdin.lock() {
                *g = None;
            }
            if let Ok(mut c) = self.child.lock() {
                if let Some(mut child) = c.take() {
                    let _ = child.kill();
                    let _ = child.wait();
                }
            }
        }
    }

    impl Drop for PtySession {
        fn drop(&mut self) {
            self.kill();
        }
    }
}

#[cfg(windows)]
pub use win_impl::PtySession;
#[cfg(not(windows))]
pub use unix_impl::PtySession;

/// Send a full line of input to the interactive PTY session.
pub fn send_line(pty: &PtySession, line: &str) -> Result<(), String> {
    let mut bytes = Vec::with_capacity(line.len() + 2);
    bytes.extend_from_slice(line.as_bytes());
    bytes.extend_from_slice(b"\r\n");
    pty.write_bytes(&bytes)
}

/// Send Ctrl+C interrupt (`0x03`) into the active ConPTY stream.
pub fn send_interrupt(pty: &PtySession) -> Result<(), String> {
    pty.write_bytes(&[0x03])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_vt_csi_osc_and_control_bytes() {
        let raw = "\x1b[32mhello\x1b[0m \x1b]0;Title\x07world\r\nabc\x08d\n";
        assert_eq!(normalize_pty_chunk(raw), "hello world\nabd\n");
    }

    #[test]
    fn conpty_runs_echo_and_cleans_up() {
        let (tx, rx) = std::sync::mpsc::channel();
        let ws = std::env::temp_dir();
        let pty = PtySession::start(&ws, tx).expect("conpty start");
        send_line(&pty, "Write-Output WIGGLE_PTY_OK").expect("send line");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(6);
        let mut combined = String::new();
        while std::time::Instant::now() < deadline {
            while let Ok(ev) = rx.try_recv() {
                if let PtyEvent::Output(chunk) = ev {
                    combined.push_str(&chunk);
                }
            }
            if combined.contains("WIGGLE_PTY_OK") {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(60));
        }
        assert!(
            combined.contains("WIGGLE_PTY_OK"),
            "ConPTY output did not contain marker: {combined:?}"
        );
        pty.kill();
    }
}
