use std::path::PathBuf;
use std::process::ExitCode;

fn default_socket_path() -> PathBuf {
    if let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR") {
        if !dir.is_empty() {
            return PathBuf::from(dir).join("hemorrhagic.sock");
        }
    }
    PathBuf::from("/tmp/hemorrhagic.sock")
}

fn parse_args<I>(args: I) -> Result<Option<PathBuf>, String>
where
    I: IntoIterator<Item = String>,
{
    let mut socket: Option<PathBuf> = None;
    let mut it = args.into_iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--socket" => {
                let Some(val) = it.next() else {
                    return Err("missing value for --socket".to_owned());
                };
                if val.is_empty() {
                    return Err("--socket path must not be empty".to_owned());
                }
                socket = Some(PathBuf::from(val));
            }
            "--help" | "-h" => return Ok(None),
            other => {
                if let Some(val) = other.strip_prefix("--socket=") {
                    if val.is_empty() {
                        return Err("--socket path must not be empty".to_owned());
                    }
                    socket = Some(PathBuf::from(val));
                } else {
                    return Err(format!("unknown argument: {other}"));
                }
            }
        }
    }
    Ok(Some(socket.unwrap_or_else(default_socket_path)))
}

fn main() -> ExitCode {
    let socket_path = match parse_args(std::env::args().skip(1)) {
        Ok(Some(path)) => path,
        Ok(None) => {
            println!("usage: hemorrhagic-ui [--socket <path>]");
            return ExitCode::SUCCESS;
        }
        Err(msg) => {
            eprintln!("hemorrhagic-ui: {msg}");
            return ExitCode::from(2);
        }
    };

    if let Err(err) = hemorrhagic_ui::wayland::run(&socket_path) {
        eprintln!("hemorrhagic-ui: {err}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_socket_flag_forms_and_help() {
        assert_eq!(
            parse_args(["--socket".to_owned(), "/tmp/a.sock".to_owned()]),
            Ok(Some(PathBuf::from("/tmp/a.sock")))
        );
        assert_eq!(
            parse_args(["--socket=/tmp/b.sock".to_owned()]),
            Ok(Some(PathBuf::from("/tmp/b.sock")))
        );
        assert_eq!(parse_args(["--help".to_owned()]), Ok(None));
        assert!(parse_args(["--socket".to_owned()]).is_err());
        assert!(parse_args(["--socket=".to_owned()]).is_err());
        assert!(parse_args(["--bogus".to_owned()]).is_err());
        assert!(parse_args([]).unwrap().is_some());
    }
}
