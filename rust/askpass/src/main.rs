use std::io::Write;
fn main() {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let answer = if args.len() == 1 {
        shovel_core::authentication::client_from_environment(&args[0])
    } else {
        Err(std::io::ErrorKind::InvalidInput.into())
    };
    // Git's retry question (`GIT_ASK_YESNO`) reads only the exit code; its standard output
    // is Git's, so nothing is written there.
    let retry = args.len() == 1 && shovel_core::authentication::file_in_use(&args[0]).is_some();
    let code = match answer {
        Ok(_) if retry => 0,
        Ok(answer) => {
            let mut output = std::io::stdout().lock();
            if output
                .write_all(&answer)
                .and_then(|_| output.write_all(b"\n"))
                .and_then(|_| output.flush())
                .is_ok()
            {
                0
            } else {
                1
            }
        }
        Err(_) => 1,
    };
    std::process::exit(code);
}
