#![cfg_attr(all(target_os = "windows", not(test)), windows_subsystem = "windows")]

mod cli;
mod commands;

#[cfg(test)]
mod tests;

use std::process::ExitCode;

#[cfg(target_os = "windows")]
fn attach_parent_console_if_cli(has_args: bool) {
    if !has_args {
        return;
    }
    const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
    unsafe extern "system" {
        fn AttachConsole(dw_process_id: u32) -> i32;
    }
    // Best-effort: returns 0 when launched from Explorer/Run without a parent console.
    let _ = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();

    #[cfg(target_os = "windows")]
    attach_parent_console_if_cli(!args.is_empty());

    let host = bp_host::LiveHost;
    let env = commands::AppEnv::from_system();
    let mut stdout = std::io::stdout();
    let mut stderr = std::io::stderr();
    let code = commands::dispatch_cli(&args, &host, &env, &mut stdout, &mut stderr);
    ExitCode::from(code)
}
