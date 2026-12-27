#![cfg_attr(all(target_os = "windows", not(test)), windows_subsystem = "windows")]

mod catalog_runtime;
mod cli;
mod commands;
mod fx_qa;
mod gui;
mod selftest;

#[cfg(test)]
mod tests;

use std::process::ExitCode;

#[cfg(target_os = "windows")]
fn attach_parent_console() -> bool {
    const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
    unsafe extern "system" {
        fn AttachConsole(dw_process_id: u32) -> i32;
    }
    // Returns false when launched from Explorer/Run without a parent console.
    unsafe { AttachConsole(ATTACH_PARENT_PROCESS) != 0 }
}

fn main() -> ExitCode {
    #[cfg(target_os = "windows")]
    let _console_attached = attach_parent_console();

    let Ok(args) = std::env::args_os()
        .skip(1)
        .map(|s| s.into_string())
        .collect::<Result<Vec<_>, _>>()
    else {
        eprintln!("rastra: expected UTF-8 command arguments");
        return ExitCode::from(2);
    };
    let host = bp_host::LiveHost;
    let env = commands::AppEnv::from_system();
    let mut stdout = std::io::stdout();
    let mut stderr = std::io::stderr();
    let code = commands::dispatch_cli(&args, &host, &env, &mut stdout, &mut stderr);
    ExitCode::from(code)
}
