//! Windows plumbing: the supervisor's child process, fixed-address allocations, the fault handler and
//! the hang watchdog.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

use windows_sys::Win32::Foundation::{CloseHandle, DuplicateHandle, HANDLE, TRUE};
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::Storage::FileSystem::ReadFile;
use windows_sys::Win32::System::Diagnostics::Debug::{
    AddVectoredExceptionHandler, CONTEXT, EXCEPTION_POINTERS, GetThreadContext, SetThreadContext,
};
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, PAGE_READWRITE, VirtualAlloc, VirtualAllocEx,
};
use windows_sys::Win32::System::Pipes::CreatePipe;
use windows_sys::Win32::System::Threading::{
    CREATE_SUSPENDED, CreateProcessW, GetCurrentProcess, GetCurrentThread, GetExitCodeProcess, INFINITE,
    PROCESS_INFORMATION, ResumeThread, STARTF_USESTDHANDLES, STARTUPINFOW, SuspendThread, TerminateProcess,
    WaitForSingleObject,
};

pub const MEM_WRITE_WATCH: u32 = 0x0020_0000;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Run this exe again as a child with the game's address range reserved (with write watch) before it
/// starts, and `args` as its command line. Child output is passed to `on_line` line by line. Returns
/// the child's exit code.
pub fn run_child(base: usize, size: usize, args: &str, mut on_line: impl FnMut(&str)) -> u32 {
    unsafe {
        let exe = std::env::current_exe().unwrap();
        let exe = exe.to_str().unwrap().to_string();
        let app = wide(&exe);
        let mut cmd = wide(&format!("\"{exe}\" {args}"));
        std::env::set_var("SR2J_CHILD", "1");
        let sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: std::ptr::null_mut(),
            bInheritHandle: TRUE,
        };
        let (mut rd, mut wr): (HANDLE, HANDLE) = (std::ptr::null_mut(), std::ptr::null_mut());
        assert!(CreatePipe(&mut rd, &mut wr, &sa, 1 << 16) != 0, "CreatePipe failed");
        // The read end must not be inherited.
        windows_sys::Win32::Foundation::SetHandleInformation(rd, 1, 0);
        let mut si: STARTUPINFOW = std::mem::zeroed();
        si.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
        si.dwFlags = STARTF_USESTDHANDLES;
        si.hStdOutput = wr;
        si.hStdError = wr;
        si.hStdInput = std::ptr::null_mut();
        let mut pi: PROCESS_INFORMATION = std::mem::zeroed();
        let ok = CreateProcessW(
            app.as_ptr(),
            cmd.as_mut_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            TRUE,
            CREATE_SUSPENDED,
            std::ptr::null(),
            std::ptr::null(),
            &si,
            &mut pi,
        );
        assert!(ok != 0, "CreateProcessW failed");
        CloseHandle(wr);
        let p = VirtualAllocEx(
            pi.hProcess,
            base as *const c_void,
            size,
            MEM_COMMIT | MEM_RESERVE | MEM_WRITE_WATCH,
            PAGE_EXECUTE_READWRITE,
        );
        if p as usize != base {
            TerminateProcess(pi.hProcess, 99);
            panic!("cannot reserve the game's address range in the child");
        }
        ResumeThread(pi.hThread);
        let mut buf = vec![0u8; 1 << 16];
        let mut pending: Vec<u8> = Vec::new();
        loop {
            let mut n = 0u32;
            let ok = ReadFile(rd, buf.as_mut_ptr(), buf.len() as u32, &mut n, std::ptr::null_mut());
            if ok == 0 || n == 0 {
                break;
            }
            pending.extend_from_slice(&buf[..n as usize]);
            while let Some(i) = pending.iter().position(|&c| c == b'\n') {
                let line: Vec<u8> = pending.drain(..=i).collect();
                on_line(String::from_utf8_lossy(&line).trim_end_matches(['\r', '\n']));
            }
        }
        if !pending.is_empty() {
            on_line(&String::from_utf8_lossy(&pending));
        }
        WaitForSingleObject(pi.hProcess, INFINITE);
        let mut code = 0u32;
        GetExitCodeProcess(pi.hProcess, &mut code);
        CloseHandle(rd);
        CloseHandle(pi.hThread);
        CloseHandle(pi.hProcess);
        code
    }
}

/// Reserve `size` bytes at `addr` as inaccessible address space, so nothing else (the judge's own heap) is ever
/// placed there: a test run that overruns a world region faults instead of writing into the judge. Best effort.
pub fn reserve_guard(addr: usize, size: usize) {
    unsafe {
        let p = VirtualAlloc(addr as *const c_void, size, MEM_RESERVE, windows_sys::Win32::System::Memory::PAGE_NOACCESS);
        if std::env::var("SR2J_REPDBG").is_ok() {
            let mut m: windows_sys::Win32::System::Memory::MEMORY_BASIC_INFORMATION = std::mem::zeroed();
            windows_sys::Win32::System::Memory::VirtualQuery(addr as *const c_void, &mut m, std::mem::size_of_val(&m));
            println!("guard {addr:#x}+{size:#x}: {:?} state {:#x} protect {:#x} base {:#x}", p, m.State, m.Protect, m.AllocationBase as usize);
        }
    }
}

/// Commit `size` bytes at exactly `addr`.
pub fn alloc_fixed(addr: usize, size: usize, exec: bool) -> *mut u8 {
    let p = unsafe {
        VirtualAlloc(
            addr as *const c_void,
            size,
            MEM_COMMIT | MEM_RESERVE,
            if exec { PAGE_EXECUTE_READWRITE } else { PAGE_READWRITE },
        )
    };
    assert!(p as usize == addr, "cannot allocate {size:#x} bytes at {addr:#x}");
    p as *mut u8
}

// ---- faults and hangs ---------------------------------------------------------------------------

/// True while a case runs on the test stack.
pub static IN_CASE: AtomicBool = AtomicBool::new(false);
pub static FAULT_CODE: AtomicU32 = AtomicU32::new(0);
pub static FAULT_ADDR: AtomicU32 = AtomicU32::new(0);
/// For an access violation: the data address that was read or written.
pub static FAULT_DATA: AtomicU32 = AtomicU32::new(0);

// ---- coverage: the original runs under the trap flag and every block leader it reaches is recorded ----
/// True while the current run is traced.
pub static TRACE: AtomicBool = AtomicBool::new(false);
/// True while the original's bytes run (not the port): the stubs then wipe the stack below ESP.
pub static ORIGINAL: AtomicBool = AtomicBool::new(false);
pub static mut TRACE_LO: u32 = 0;
pub static mut TRACE_HI: u32 = 0;
pub static mut LEADERS: Vec<u32> = Vec::new();
/// One flag per leader: reached in the current run.
pub static mut HIT: [bool; 4096] = [false; 4096];
pub static mut STEPS: u32 = 0;
pub const MAX_STEPS: u32 = 20_000;
/// Repair runs log every traced step: [eip, eax, ecx, edx, ebx, esp, ebp, esi, edi] before the instruction.
pub static FULL_LOG: AtomicBool = AtomicBool::new(false);
pub static mut STEP_LOG: [[u32; 9]; 8192] = [[0; 9]; 8192];
pub static mut STEP_N: usize = 0;
/// The registers of the last fault (eax..edi).
pub static mut FAULT_REGS: [u32; 8] = [0; 8];
/// The judge's own module (its code never runs traced).
static HOST_LO: AtomicU32 = AtomicU32::new(0);
static HOST_HI: AtomicU32 = AtomicU32::new(0);
/// Tick (ms) when the current run started.
pub static RUN_START: AtomicU32 = AtomicU32::new(0);
static EXIT_EIP: AtomicUsize = AtomicUsize::new(0);
static MAIN_THREAD: AtomicUsize = AtomicUsize::new(0);
pub const HANG: u32 = 0xFFFF_0001;
pub const STUB_FLOOD: u32 = 0xFFFF_0002;
pub const PANIC: u32 = 0xFFFF_0003;
pub static PANIC_MSG: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
pub static PANICKED: AtomicBool = AtomicBool::new(false);
pub const RUN_LIMIT_MS: u32 = 700;

fn is_fault(code: u32) -> bool {
    matches!(
        code,
        0xC000_0005 // access violation
            | 0xC000_0006 // in page error
            | 0xC000_001D // illegal instruction
            | 0xC000_0094 // integer divide by zero
            | 0xC000_0095 // integer overflow
            | 0xC000_0096 // privileged instruction
            | 0xC000_008C // array bounds
            | 0xC000_0025 // noncontinuable
            | 0xC000_00FD // stack overflow
            | 0x8000_0001 // guard page (the test stack ran out)
            | 0x8000_0003 // breakpoint
            | 0x8000_0004 // single step
            | 0x8000_0002 // misaligned
            | 0xC000_008D..=0xC000_0093 // x87 / SSE exceptions
            | 0xC000_0026 // invalid disposition
    )
}

pub static VEH_DBG: AtomicBool = AtomicBool::new(false);
/// Nonzero while the fault handler runs (the watchdog must not redirect the thread then).
pub static IN_VEH: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// The handler runs on the thread's real TLS array: a run has the game's fake one in place (exec::run).
unsafe extern "system" fn veh(ep: *mut EXCEPTION_POINTERS) -> i32 {
    unsafe {
        let teb: u32;
        std::arch::asm!("mov {}, fs:[0x18]", out(reg) teb);
        let slot = (teb + 0x2C) as *mut u32;
        let was = *slot;
        let real = crate::exec::REAL_TLS;
        if real != 0 {
            *slot = real;
        }
        IN_VEH.fetch_add(1, Ordering::SeqCst);
        let r = veh_inner(ep);
        IN_VEH.fetch_sub(1, Ordering::SeqCst);
        if r == 0 && VEH_DBG.load(Ordering::Relaxed) {
            let rec = (*ep).ExceptionRecord;
            let c = &*(*ep).ContextRecord;
            println!("      veh PASSES ON {:#x} at {:#x} esp {:#x} in_case {}", (*rec).ExceptionCode as u32, c.Eip, c.Esp, IN_CASE.load(Ordering::Relaxed));
        }
        *slot = was;
        r
    }
}

unsafe fn veh_inner(ep: *mut EXCEPTION_POINTERS) -> i32 {
    unsafe {
        let rec = (*ep).ExceptionRecord;
        let code = (*rec).ExceptionCode as u32;
        if VEH_DBG.load(Ordering::Relaxed) && code != 0x8000_0004 {
            let c = &*(*ep).ContextRecord;
            let d = if (*rec).NumberParameters >= 2 { (*rec).ExceptionInformation[1] } else { 0 };
            println!("      veh: {code:#x} at {:#x} data {d:#x} esp {:#x} in_case {}", c.Eip, c.Esp, IN_CASE.load(Ordering::Relaxed));
        }
        // Tracing for coverage: record block leaders, keep the trap flag on, stop after MAX_STEPS.
        if code == 0x8000_0004 && TRACE.load(Ordering::Relaxed) && IN_CASE.load(Ordering::Relaxed) {
            let c = &mut *(*ep).ContextRecord;
            let eip = c.Eip;
            let host0 = eip >= HOST_LO.load(Ordering::Relaxed) && eip < HOST_HI.load(Ordering::Relaxed);
            if FULL_LOG.load(Ordering::Relaxed) && !host0 && STEP_N < 8192 {
                STEP_LOG[STEP_N] = [eip, c.Eax, c.Ecx, c.Edx, c.Ebx, c.Esp, c.Ebp, c.Esi, c.Edi];
                STEP_N += 1;
            }
            if eip >= TRACE_LO && eip < TRACE_HI {
                let l = &*(&raw const LEADERS);
                if let Ok(k) = l.binary_search(&eip) {
                    if k < HIT.len() {
                        HIT[k] = true;
                    }
                }
            }
            STEPS += 1;
            // Keep tracing in game code and the stubs; stop in the judge's own code (the recorder, the
            // run exit), where `stub_common` turns it back on for the way back to the original.
            let host = eip >= HOST_LO.load(Ordering::Relaxed) && eip < HOST_HI.load(Ordering::Relaxed);
            if STEPS < MAX_STEPS && !host {
                c.EFlags |= 0x100;
            } else {
                c.EFlags &= !0x100;
            }
            return -1;
        }
        // A first touch of an arena page: fill it and retry the instruction (not for execution attempts).
        if code == 0xC000_0005
            && (*rec).NumberParameters >= 2
            && (*rec).ExceptionInformation[0] != 8
            && crate::world::arena_fault((*rec).ExceptionInformation[1])
        {
            // The dispatch drops the trap flag: keep tracing (outside the judge's own code).
            if TRACE.load(Ordering::Relaxed) && IN_CASE.load(Ordering::Relaxed) && STEPS < MAX_STEPS {
                let c = &mut *(*ep).ContextRecord;
                if !(c.Eip >= HOST_LO.load(Ordering::Relaxed) && c.Eip < HOST_HI.load(Ordering::Relaxed)) {
                    c.EFlags |= 0x100;
                }
            }
            return -1;
        }
        if !IN_CASE.load(Ordering::SeqCst) {
            if is_fault(code) && code != 0x8000_0003 {
                let c = &*(*ep).ContextRecord;
                println!(
                    "judge crash: exception {code:#x} at {:#x}, esp {:#x}, ebp {:#x}",
                    (*rec).ExceptionAddress as usize,
                    c.Esp,
                    c.Ebp
                );
            }
            return 0;
        }
        if !is_fault(code) {
            return 0;
        }
        FAULT_CODE.store(code, Ordering::SeqCst);
        FAULT_ADDR.store((*rec).ExceptionAddress as u32, Ordering::SeqCst);
        {
            let c = &*(*ep).ContextRecord;
            FAULT_REGS = [c.Eax, c.Ecx, c.Edx, c.Ebx, c.Esp, c.Ebp, c.Esi, c.Edi];
        }
        if code == 0xC000_0005 && (*rec).NumberParameters >= 2 {
            FAULT_DATA.store((*rec).ExceptionInformation[1] as u32, Ordering::SeqCst);
        }
        (*(*ep).ContextRecord).Eip = EXIT_EIP.load(Ordering::SeqCst) as u32;
        (*(*ep).ContextRecord).EFlags &= !0x100;
        -1 // EXCEPTION_CONTINUE_EXECUTION
    }
}

fn tick() -> u32 {
    unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount() }
}

pub fn mark_run_start() {
    RUN_START.store(tick(), Ordering::SeqCst);
}

/// Install the fault handler and the hang watchdog. `exit_eip` is where a faulting run resumes.
pub fn install_fault_machinery(exit_eip: usize) {
    EXIT_EIP.store(exit_eip, Ordering::SeqCst);
    unsafe {
        let base = windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(std::ptr::null()) as usize;
        let pe = base + *((base + 0x3C) as *const u32) as usize;
        let size = *((pe + 0x50) as *const u32) as usize;
        HOST_LO.store(base as u32, Ordering::SeqCst);
        HOST_HI.store((base + size) as u32, Ordering::SeqCst);
        AddVectoredExceptionHandler(1, Some(veh));
        let mut h: HANDLE = std::ptr::null_mut();
        let cur = GetCurrentProcess();
        DuplicateHandle(cur, GetCurrentThread(), cur, &mut h, 0, 0, 2 /* DUPLICATE_SAME_ACCESS */);
        MAIN_THREAD.store(h as usize, Ordering::SeqCst);
    }
    // A panic in a port (or anything it calls) ends the run as a fault. The unwinder cannot cross the
    // hand-written thunks, so the hook leaves directly; the process must not panic again afterwards, so
    // the supervisor restarts it after a port that panicked (PANICKED).
    std::panic::set_hook(Box::new(move |info| {
        if IN_CASE.load(Ordering::SeqCst) && !PANICKED.load(Ordering::SeqCst) {
            PANICKED.store(true, Ordering::SeqCst);
            FAULT_CODE.store(PANIC, Ordering::SeqCst);
            FAULT_ADDR.store(0, Ordering::SeqCst);
            if std::env::var("SR2J_REPDBG").is_ok() {
                eprintln!("panic in case: {info}");
            }
            if let Ok(mut m) = PANIC_MSG.lock() {
                *m = info.to_string().replace('\n', " ");
            }
            unsafe { std::arch::asm!("jmp {}", in(reg) exit_eip, options(noreturn)) }
        }
        eprintln!("{info}");
    }));
    std::thread::spawn(|| {
        loop {
            std::thread::sleep(std::time::Duration::from_millis(50));
            if IN_CASE.load(Ordering::SeqCst) && tick().wrapping_sub(RUN_START.load(Ordering::SeqCst)) > RUN_LIMIT_MS && std::env::var("SR2J_NOWATCH").is_err() {
                unsafe {
                    let h = MAIN_THREAD.load(Ordering::SeqCst) as HANDLE;
                    SuspendThread(h);
                    if IN_CASE.load(Ordering::SeqCst) {
                        let mut c: CONTEXT = std::mem::zeroed();
                        c.ContextFlags = 0x0001_0007; // CONTEXT_i386 | CONTROL | INTEGER | SEGMENTS
                        // Only redirect a thread running the case's own code (the game image, the stubs and
                        // vtable page, or the judge / port module), never one inside the fault handler or the
                        // system's exception dispatch: changing its context there makes Windows fast-fail.
                        let ok = GetThreadContext(h, &mut c) != 0 && IN_VEH.load(Ordering::SeqCst) == 0 && {
                            let e = c.Eip as usize;
                            crate::image::in_image(e)
                                || (crate::stubs::STUB_BASE..crate::stubs::STUB_BASE + 0x10_0000).contains(&e)
                                || (e >= HOST_LO.load(Ordering::Relaxed) as usize && e < HOST_HI.load(Ordering::Relaxed) as usize)
                        };
                        if !ok {
                            ResumeThread(h);
                            continue; // try again on the next tick
                        }
                        {
                            c.Eip = EXIT_EIP.load(Ordering::SeqCst) as u32;
                            c.EFlags &= !0x100;
                            FAULT_CODE.store(HANG, Ordering::SeqCst);
                            FAULT_ADDR.store(0, Ordering::SeqCst);
                            SetThreadContext(h, &c);
                        }
                    }
                    ResumeThread(h);
                }
                // Do not fire again for the same run.
                RUN_START.store(tick(), Ordering::SeqCst);
            }
        }
    });
}

/// Make the exe's code pages non-executable (read/write) except `keep`, or with `restore` everything executable
/// again. Used while judging one port.
pub fn protect_text(keep: &[usize], restore: bool) {
    use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READWRITE, PAGE_READWRITE, VirtualProtect};
    // The whole image, not only .text: the data sections are mapped executable too, and a garbage pointer
    // chain that jumps into them would run data as code with a random stack pointer.
    let lo = crate::image::BASE;
    let hi = crate::image::BASE + crate::image::SIZE;
    let mut old = 0u32;
    let mut p = lo;
    while p < hi {
        // Runs of pages with the same protection go in one call.
        let exec = restore || keep.binary_search(&p).is_ok();
        let mut q = p + crate::image::PAGE;
        while q < hi && (restore || keep.binary_search(&q).is_ok()) == exec {
            q += crate::image::PAGE;
        }
        let prot = if exec { PAGE_EXECUTE_READWRITE } else { PAGE_READWRITE };
        unsafe { VirtualProtect(p as *const _, q - p, prot, &mut old) };
        p = q;
    }
}
