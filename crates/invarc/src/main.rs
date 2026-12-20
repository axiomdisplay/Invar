//! The `invarc` binary: a thin wrapper over the driver library.
//!
//! # Purpose
//!
//! The binary reads the process arguments, parses them with the
//! library command line parser, and runs the library pipeline. It holds
//! no logic of its own, so the end to end harness drives the identical
//! code path through [`invarc::execute`].
//!
//! # Memory management
//!
//! Reading the process arguments through `std::env` is the documented
//! startup exception to the arena policy: the argument vector exists
//! before a compilation session can. Every other allocation of the
//! invocation belongs to the session inside the library.
//!
//! # Exit codes
//!
//! The binary passes the status returned by the library straight to
//! the process exit facility. The codes are documented in the library
//! documentation: 0 for success, 1 for compilation errors, 2 for usage
//! errors, 70 for internal pipeline failure, and 134 when the executed
//! program trapped.

use invarc::args;

/// Reads the process arguments after the program name.
///
/// Every argument must be valid UTF-8; the process arguments are text
/// in the supported environments. An invalid argument is rejected as a
/// usage error, because the driver cannot name the file it was given.
fn collect_arguments() -> Result<Vec<String>, String> {
    let mut collected: Vec<String> = Vec::new();
    for argument in std::env::args_os().skip(1) {
        let text = argument
            .to_str()
            .ok_or_else(|| "an argument is not valid UTF-8 text".to_owned())?
            .to_owned();
        collected.push(text);
    }
    Ok(collected)
}

/// Runs the compiler and terminates the process.
fn main() {
    let exit_code = match collect_arguments() {
        Ok(raw) => match args::parse(&raw) {
            Ok((command, options)) => {
                let mut stdout = std::io::stdout().lock();
                let mut stderr = std::io::stderr().lock();
                invarc::execute(&command, &options, &mut stdout, &mut stderr)
            }
            Err(error) => report_usage(&error.message),
        },
        Err(message) => report_usage(&message),
    };
    std::process::exit(exit_code);
}

/// Prints one usage failure and returns the usage exit status.
fn report_usage(message: &str) -> i32 {
    use std::io::Write as _;
    let mut stderr = std::io::stderr().lock();
    let _ = writeln!(stderr, "{message}");
    let _ = write!(stderr, "{}", args::usage());
    invarc::EXIT_USAGE
}
