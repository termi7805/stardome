use std::io::IsTerminal;
use std::process::ExitCode;
use std::{env, io};

use stardome::texts::Lang;
use stardome::{Console, Limits, Way};

fn main() -> ExitCode {
    if let Some(code) = stardome::relay(env::args_os().skip(1)) {
        return ExitCode::from(code);
    }
    stardome::silence_module_panics();
    let color = io::stdout().is_terminal() && accepts_color();
    let lang = Lang::system();
    let limits = Limits::default();
    let way = Way { program: env::current_exe().ok(), ..limits.way };
    let mut console =
        Console { out: &mut io::stdout().lock(), err: &mut io::stderr(), color, lang };
    let folder = env::current_dir().unwrap_or_default();
    ExitCode::from(stardome::run(
        env::args_os().skip(1),
        &folder,
        &stardome::modules(lang),
        &Limits {
            defaults: stardome::defaults_place(),
            history: stardome::history_place(),
            own: stardome::own_place(),
            way,
            is_agent: env::var_os(stardome::AGENT).is_some_and(|mark| !mark.is_empty()),
            ..limits
        },
        &mut console,
    ))
}

fn accepts_color() -> bool {
    let set = |name| env::var_os(name).is_some_and(|value| !value.is_empty());
    let dumb = env::var_os("TERM").is_some_and(|value| value == "dumb");
    !set("NO_COLOR") && !dumb && (cfg!(not(windows)) || set("WT_SESSION") || set("TERM"))
}
