use std::io::IsTerminal;
use std::process::ExitCode;
use std::{env, io};

use stardome::texts::Lang;
use stardome::{Console, Limits};

fn main() -> ExitCode {
    stardome::silence_module_panics();
    let color = io::stdout().is_terminal() && accepts_color();
    let mut console = Console {
        out: &mut io::stdout().lock(),
        err: &mut io::stderr(),
        color,
        lang: Lang::system(),
    };
    let folder = env::current_dir().unwrap_or_default();
    let modules = Vec::new();
    ExitCode::from(stardome::run(
        env::args_os().skip(1),
        &folder,
        &modules,
        &Limits::default(),
        &mut console,
    ))
}

fn accepts_color() -> bool {
    let set = |name| env::var_os(name).is_some_and(|value| !value.is_empty());
    let dumb = env::var_os("TERM").is_some_and(|value| value == "dumb");
    !set("NO_COLOR") && !dumb && (cfg!(not(windows)) || set("WT_SESSION") || set("TERM"))
}
