//! The command line of the engine.

mod args;
mod print;

use editor_engine::{Cancel, Engine, Error, Part, Request, VERSION, serve};
use serde_json::{Value, json};
use std::{
    io::{self, Write},
    ops::ControlFlow,
    process::ExitCode,
};

#[derive(Clone, Copy, PartialEq)]
enum Format {
    Text,
    Json,
    Lines,
}

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let (format, parsed) = args::parse(args);
    let result = parsed.and_then(|command| -> Result<(), Failure> {
        let engine = Engine::new(command.config)?;
        match command.request {
            None => {
                // Not locked here: the writing thread does the output.
                serve(&engine, io::stdin().lock(), io::stdout())?;
                Ok(())
            }
            Some(request) => run(&engine, &request, format, &mut io::stdout().lock()),
        }
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(Failure::Usage) => {
            let _ = io::stdout().write_all(args::USAGE.as_bytes());
            ExitCode::SUCCESS
        }
        Err(Failure::Engine(error)) => {
            let code = error.code.exit();
            if format == Format::Text {
                eprintln!("error: {error}");
            } else {
                let _ = write_line(&mut io::stdout(), json!({"ok": false, "error": error}));
            }
            ExitCode::from(code)
        }
    }
}

enum Failure {
    /// Help was asked for.
    Usage,
    Engine(Error),
}

impl<E: Into<Error>> From<E> for Failure {
    fn from(e: E) -> Self {
        Failure::Engine(e.into())
    }
}

fn write_line(out: &mut impl Write, mut message: Value) -> io::Result<()> {
    message["v"] = json!(VERSION);
    serde_json::to_writer(&mut *out, &message)?;
    out.write_all(b"\n")?;
    out.flush()
}

fn run(engine: &Engine, request: &Request, format: Format, out: &mut impl Write) -> Result<(), Failure> {
    let cancel = Cancel::default();
    let written = match format {
        Format::Lines => {
            let mut failed = Ok(());
            let reply = engine.run(request, &cancel, &mut |part: Part| {
                failed = write_line(out, json!({"part": part}));
                // Nobody is reading any more.
                if failed.is_err() { ControlFlow::Break(()) } else { ControlFlow::Continue(()) }
            });
            failed.and({
                let reply = reply?;
                write_line(out, json!({"ok": true, "result": reply}))
            })
        }
        Format::Json => write_line(out, json!({"ok": true, "result": engine.call(request, &cancel)?})),
        Format::Text => print::reply(out, &engine.call(request, &cancel)?),
    };
    // A closed pipe, as with `| head`, is not a failure.
    match written {
        Err(e) if e.kind() != io::ErrorKind::BrokenPipe => Err(e.into()),
        _ => Ok(()),
    }
}
