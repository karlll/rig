use std::process::ExitCode;

fn main() -> ExitCode {
    #[cfg(target_os = "wasi")]
    waos::link_startup();

    eprintln!("rig: not implemented yet");
    ExitCode::from(2)
}
