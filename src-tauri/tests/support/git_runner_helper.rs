use std::env;
use std::fs;
use std::io::{self, Read, Write};
use std::process::{Command, ExitCode};
use std::thread;
use std::time::Duration;

const CONFIG_ERROR: u8 = 2;
const IO_ERROR: u8 = 3;

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let Some(mode) = args.first().map(String::as_str) else {
        return ExitCode::from(CONFIG_ERROR);
    };
    match mode {
        "noop" => ExitCode::SUCCESS,
        "hello" => {
            if write_all(&mut io::stdout(), b"hello stdout\n").is_err()
                || write_all(&mut io::stderr(), b"hello stderr\n").is_err()
            {
                return ExitCode::from(IO_ERROR);
            }
            ExitCode::SUCCESS
        }
        "fail" => {
            if write_all(&mut io::stderr(), b"failure detail\n").is_err() {
                return ExitCode::from(IO_ERROR);
            }
            ExitCode::from(7)
        }
        "stdout" => write_repeated(io::stdout(), parse_usize(&args, 1), b'o'),
        "stderr" => write_repeated(io::stderr(), parse_usize(&args, 1), b'e'),
        "both" => {
            let bytes = parse_usize(&args, 1);
            if let Err(code) = write_repeated_checked(io::stdout(), bytes, b'o') {
                return code;
            }
            write_repeated(io::stderr(), bytes, b'e')
        }
        "signal-sleep" => {
            let Some(started) = args.get(1) else {
                return ExitCode::from(CONFIG_ERROR);
            };
            let millis = parse_usize(&args, 2);
            let Some(completed) = args.get(3) else {
                return ExitCode::from(CONFIG_ERROR);
            };
            if fs::write(started, b"started").is_err() {
                return ExitCode::from(IO_ERROR);
            }
            thread::sleep(Duration::from_millis(millis as u64));
            if fs::write(completed, b"completed").is_err() {
                return ExitCode::from(IO_ERROR);
            }
            ExitCode::SUCCESS
        }
        "stdin-echo" => {
            let mut input = Vec::new();
            if io::stdin().read_to_end(&mut input).is_err()
                || io::stdout().write_all(&input).is_err()
            {
                return ExitCode::from(IO_ERROR);
            }
            ExitCode::SUCCESS
        }
        "spawn-child-sleep" => {
            let Some(started) = args.get(1) else {
                return ExitCode::from(CONFIG_ERROR);
            };
            let millis = parse_usize(&args, 2);
            let Some(completed) = args.get(3) else {
                return ExitCode::from(CONFIG_ERROR);
            };
            let Ok(exe) = env::current_exe() else {
                return ExitCode::from(IO_ERROR);
            };
            let child = Command::new(exe)
                .arg("signal-sleep")
                .arg(started)
                .arg(millis.to_string())
                .arg(completed)
                .spawn();
            if child.is_err() {
                return ExitCode::from(IO_ERROR);
            }
            let deadline = std::time::Instant::now() + Duration::from_secs(2);
            while !std::path::Path::new(started).exists() {
                if std::time::Instant::now() >= deadline {
                    return ExitCode::from(IO_ERROR);
                }
                thread::sleep(Duration::from_millis(10));
            }
            ExitCode::SUCCESS
        }
        _ => ExitCode::from(CONFIG_ERROR),
    }
}

fn parse_usize(args: &[String], index: usize) -> usize {
    args.get(index)
        .and_then(|value| value.parse().ok())
        .unwrap_or(0)
}

fn write_repeated(mut writer: impl Write, bytes: usize, byte: u8) -> ExitCode {
    match write_repeated_checked(&mut writer, bytes, byte) {
        Ok(()) => ExitCode::SUCCESS,
        Err(code) => code,
    }
}

fn write_repeated_checked(mut writer: impl Write, bytes: usize, byte: u8) -> Result<(), ExitCode> {
    let chunk = vec![byte; 4096];
    let mut remaining = bytes;
    while remaining > 0 {
        let take = remaining.min(chunk.len());
        write_all(&mut writer, &chunk[..take]).map_err(|_| ExitCode::from(IO_ERROR))?;
        remaining -= take;
    }
    writer.flush().map_err(|_| ExitCode::from(IO_ERROR))
}

fn write_all(writer: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
    writer.write_all(bytes)?;
    writer.flush()
}
