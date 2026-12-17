//! The `rung` binary. Everything lives in the library so tests can call it.

fn main() {
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    let env = rung_cli::term::Env::detect();
    let code = rung_cli::run(
        &args,
        &env,
        &mut std::io::stdout().lock(),
        &mut std::io::stderr().lock(),
    );
    std::process::exit(code);
}
