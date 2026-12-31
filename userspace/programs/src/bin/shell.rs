//! The Luxe OS command line.
#![no_std]
#![no_main]

extern crate alloc;

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::fmt::Write;

use luxe_programs::packages;
use luxe_sdk::files::{self, File, Handle};
use luxe_sdk::messages::wait_any;
use luxe_sdk::programs::{Ending, Program, stop};
use luxe_sdk::streams::{ERRORS, INPUT, OUTPUT, Stream, Writer, pipe};
use luxe_sdk::system::{
    ConsoleMode, Copies, Other, Report, console_size, report, set_console_mode,
};
use luxe_sdk::{Error, abi, arguments, complain, exit, print, system};
use luxe_shell::{Action, COMMANDS, Editor, Group, Job, KeyDecoder, Stage};

luxe_sdk::program!(main);

const HISTORY: &str = "/settings/history.txt";
const PROGRAMS: &str = "/system/programs";

struct Shell {
    /// Characters in a row if this runs in a window instead of on the console.
    window: Option<usize>,
    editor: Editor,
    keys: KeyDecoder,
}

fn say(text: &str) {
    let _ = OUTPUT.write(text.as_bytes());
}

fn main() {
    let window = arguments().next().and_then(|columns| columns.parse().ok());
    if window.is_none() {
        start_desktop();
    }
    welcome();
    if window.is_none() && files::info("/system/start-desktop").is_err() {
        keep_version();
    }
    let mut shell = Shell { window, editor: Editor::default(), keys: KeyDecoder::default() };
    let history = files::read(HISTORY).unwrap_or_default();
    String::from_utf8_lossy(&history).lines().for_each(|line| _ = shell.editor.remember(line));
    // The file only grows while the shell runs. Shorten it now and then.
    if history.len() > 64 * 1024 {
        let _ = save_history(shell.editor.history());
    }
    loop {
        if window.is_none() {
            set_console_mode(ConsoleMode::Keys);
        }
        let line = shell.read_line();
        if window.is_none() {
            set_console_mode(ConsoleMode::Lines);
        } else if matches!(line.trim(), "exit" | "close") {
            // Only the window closes. Elsewhere this turns the computer off.
            return;
        }
        if shell.editor.remember(&line) {
            // Without a working disk there is just no history.
            let _ = File::append(HISTORY)
                .and_then(|file| file.handle().stream().write(format!("{line}\n").as_bytes()));
        }
        match luxe_shell::parse(&line) {
            Ok(jobs) => jobs.into_iter().for_each(|job| shell.run(job)),
            Err(problem) => complain!("{problem}"),
        }
    }
}

/// Says that this version of Luxe OS works, because one can type now. If there
/// should be a desktop, only that can say so.
fn keep_version() {
    let version = packages::system_version();
    match system::copies(Copies::Keep) {
        Ok((_, true)) => print!("This is the first start of Luxe OS {version}"),
        Ok((Other::Failed, _)) => {
            print!("The new version did not start. Luxe OS {version} runs as before");
        }
        _ => {}
    }
}

/// Opens the desktop when the computer starts, unless the disk says otherwise.
/// Later starts of the shell stay in the terminal.
fn start_desktop() {
    const MARK: &str = "/temporary/desktop was started";
    if files::info("/system/start-desktop").is_err() || files::info(MARK).is_ok() {
        return;
    }
    // Without the mark, a broken desktop could come back again and again.
    if File::change(MARK).and_then(File::close).is_ok() {
        let _ = Program::start(&find_program("desktop"), "", [INPUT, OUTPUT, ERRORS], false)
            .and_then(|desktop| desktop.wait());
    }
}

fn save_history(lines: &[String]) -> Result<(), Error> {
    let file = File::change(HISTORY)?;
    file.set_size(0)?;
    let text: String = lines.iter().flat_map(|line| [line.as_str(), "\n"]).collect();
    file.write(0, text.as_bytes())?;
    file.close()
}

fn welcome() {
    let system = report(Report::System).unwrap_or_default();
    let value = |name: &str| {
        system.lines().filter_map(|l| l.split_once('\t')).find(|(n, _)| *n == name).map(|(_, v)| v)
    };
    print!("\x1b[95m{}\x1b[0m", value("System").unwrap_or("Luxe OS"));
    if let Some(checks) = value("Start-up") {
        print!("\x1b[2mStart-up: {checks}\x1b[0m");
    }
    print!("Type help to see what you can do.\n");
}

/// The prompt and how many characters of it are visible.
fn prompt() -> (String, usize) {
    let folder = files::current_folder().unwrap_or_else(|_| "?".into());
    let length = folder.chars().count() + 3;
    (format!("\x1b[95m{folder}\x1b[35m ›\x1b[0m "), length)
}

impl Shell {
    fn read_line(&mut self) -> String {
        let (prompt, length) = prompt();
        let columns = self.window.unwrap_or_else(|| console_size().0);
        self.editor.start_over();
        say(&self.editor.draw(&prompt, length, columns));
        let mut bytes = [0; 256];
        // Keys that follow the end of a line belong to the next one, so take
        // them one at a time. The kernel keeps the rest.
        loop {
            let read = match INPUT.read(&mut bytes[..1]) {
                Ok(0) if self.window.is_some() => exit(0),
                Ok(0) => continue,
                Ok(read) => read,
                Err(_) => exit(1),
            };
            let Some(key) = bytes[..read].iter().find_map(|&byte| self.keys.push(byte)) else {
                continue;
            };
            // Whatever moves behind the text needs it as it was before the key.
            let end = self.editor.end_of_text(length, columns);
            match self.editor.push(key) {
                Action::Nothing => continue,
                Action::Redraw => {}
                Action::Submit(line) => {
                    say(&end);
                    return line;
                }
                Action::Cancel => {
                    say(&end);
                    self.editor.start_over();
                }
                Action::ClearScreen => {
                    say("\x1b[H\x1b[2J");
                    self.editor.start_over();
                }
                Action::Complete => self.complete(&end),
            }
            say(&self.editor.draw(&prompt, length, columns));
        }
    }

    /// Completes the word in front of the cursor, or shows what is possible.
    fn complete(&mut self, end: &str) {
        let (start, word, is_command) = luxe_shell::word_before(&self.editor.before_cursor());
        let (folder, part) = match word.rfind('/') {
            Some(at) => word.split_at(at + 1),
            None => ("", word.as_str()),
        };
        let fits = |name: &str| name.to_lowercase().starts_with(&part.to_lowercase());
        let mut found: Vec<String> = if is_command && folder.is_empty() {
            let installed = packages::commands();
            let names = COMMANDS.iter().map(|c| c.name).chain(installed.iter().map(String::as_str));
            names.filter(|name| fits(name)).map(|name| format!("{name} ")).collect()
        } else {
            let items = files::list(folder).unwrap_or_default();
            let name = |(name, info): (String, abi::Info)| {
                if info.is_folder() { format!("{name}/") } else { format!("{name} ") }
            };
            items.into_iter().filter(|(name, _)| fits(name)).map(name).collect()
        };
        found.sort_by_key(|name| name.to_lowercase());
        let Some(first) = found.first() else { return };
        // As far as all of them agree.
        let mut common = first.chars().count();
        for name in &found {
            let same = |(a, b): &(char, char)| a.to_lowercase().eq(b.to_lowercase());
            common = common.min(first.chars().zip(name.chars()).take_while(same).count());
        }
        if found.len() > 1 && common <= part.chars().count() {
            say(end);
            self.editor.start_over();
            let names: Vec<&str> = found.iter().map(|name| name.trim_end()).collect();
            print!("\x1b[2m{}\x1b[0m", names.join("   "));
            return;
        }
        let new: String = first.chars().take(common).collect();
        // Quotes around names with spaces. An open one stays open for more.
        let (name, space) = match new.strip_suffix(' ') {
            Some(name) if found.len() == 1 => (name, " "),
            _ => (new.as_str(), ""),
        };
        let full = format!("{folder}{name}");
        let quoted = if !full.contains(' ') {
            full
        } else if space.is_empty() {
            format!("\"{full}")
        } else {
            format!("\"{full}\"")
        };
        self.editor.replace_from(start, &format!("{quoted}{space}"));
    }

    fn run(&mut self, mut job: Job) {
        if let [stage] = &mut job.stages[..] {
            let built_in = luxe_shell::find(&stage.name).filter(|command| command.built_in);
            if let Some(command) = built_in {
                let words: Vec<_> = stage.arguments.iter().map(|word| word.text.as_str()).collect();
                return self.run_built_in(command.name, &words);
            }
        }
        if let Err(problem) = start(job, self.window.is_some()) {
            complain!("{problem}");
        }
    }

    fn run_built_in(&mut self, name: &str, words: &[&str]) {
        match (name, words) {
            ("go", _) => {
                let path = if words.is_empty() { "/".into() } else { words.join(" ") };
                match files::set_current_folder(&path) {
                    Ok(()) => {}
                    Err(Error::WrongKind) => complain!("{path} is not a folder"),
                    Err(e) => complain!("Cannot go to {path}: {e}"),
                }
            }
            ("clear", _) => say("\x1b[H\x1b[2J\x1b[3J"),
            ("history", ["clear"]) => {
                self.editor.forget_history();
                match save_history(&[]) {
                    Ok(()) => print!("The history is empty now"),
                    Err(e) => complain!("Cannot clear the history: {e}"),
                }
            }
            ("history", _) => self.editor.history().iter().for_each(|line| print!("{line}")),
            ("help", [name, ..]) => match luxe_shell::find(name) {
                Some(command) => {
                    print!("{}\n{}", command.usage, command.description);
                    if !command.other_names.is_empty() {
                        print!("Also called: {}", command.other_names.join(", "));
                    }
                }
                None => complain!("There is no command called {name}"),
            },
            _ => help(),
        }
    }
}

fn help() {
    let mut out = Writer::new(OUTPUT);
    let groups =
        [(Group::Files, "Files"), (Group::Programs, "Programs"), (Group::System, "System")];
    for (group, title) in groups {
        let _ = writeln!(out, "\x1b[95m{title}\x1b[0m");
        for command in COMMANDS.iter().filter(|command| command.group == group) {
            let _ = writeln!(out, "  {:<24}\x1b[2m{}\x1b[0m", command.usage, command.description);
        }
    }
    let tests: Vec<_> =
        COMMANDS.iter().filter(|c| c.group == Group::Tests).map(|c| c.name).collect();
    let _ = writeln!(out, "\x1b[95mTests\x1b[0m  {}", tests.join(", "));
    let _ = writeln!(
        out,
        "\nCtrl+C stops a command, Tab completes names, the arrow keys bring back earlier\n\
         commands and Page Up scrolls. Commands can be combined: list | search note > found.txt"
    );
}

/// Finds the file of a program.
fn find_program(name: &str) -> String {
    if name.contains('/') {
        return name.into();
    }
    let name = luxe_shell::find(name).map_or(name, |command| command.name);
    let path = format!("{PROGRAMS}/{name}");
    if files::info(&path).is_ok() {
        return path;
    }
    // Perhaps one from the Luxe Store.
    packages::find_program(name).unwrap_or(path)
}

/// Replaces patterns such as `*.txt` by the names that fit.
fn expand(stage: &Stage) -> Result<String, String> {
    let mut words: Vec<String> = Vec::new();
    for word in &stage.arguments {
        if !word.pattern {
            words.push(word.text.clone());
            continue;
        }
        let (folder, pattern) = match word.text.rfind('/') {
            Some(at) => word.text.split_at(at + 1),
            None => ("", word.text.as_str()),
        };
        let items = files::list(folder).map_err(|e| format!("Cannot list {folder}: {e}"))?;
        let mut names: Vec<_> = items
            .into_iter()
            .map(|(name, _)| name)
            .filter(|n| luxe_shell::matches(pattern, n))
            .collect();
        if names.is_empty() {
            return Err(format!("Nothing fits {}", word.text));
        }
        names.sort_by_key(|name| name.to_lowercase());
        words.extend(names.into_iter().map(|name| format!("{folder}{name}")));
    }
    let text = luxe_shell::join(words.iter().map(String::as_str));
    if text.len() > abi::LONGEST_ARGUMENTS {
        return Err("That is too much text for one command.".into());
    }
    Ok(text)
}

/// Starts the programs of a job and waits for them, unless they run in the
/// background. Returns a sentence if something is wrong.
fn start(job: Job, in_window: bool) -> Result<(), String> {
    let mut running: Vec<(String, Program)> = Vec::new();
    // What the last program writes, for the next one to read.
    let mut before: Option<Handle> = None;
    let last = job.stages.len() - 1;
    if job.background || in_window {
        // Keys belong to the shell, so programs in the background read nothing.
        before = pipe().ok().map(|(reader, _)| reader);
    }
    let mut problem = None;
    for (index, stage) in job.stages.iter().enumerate() {
        let open = |path: &str, e: Error| format!("Cannot open {path}: {e}");
        let mut prepare = || -> Result<Program, String> {
            let arguments = expand(stage)?;
            let input = match &stage.input {
                Some(path) => Some(File::open(path).map_err(|e| open(path, e))?),
                None => None,
            };
            let output = match &stage.output {
                Some(output) if output.append => {
                    Some(File::append(&output.path).map_err(|e| open(&output.path, e))?)
                }
                Some(output) => {
                    let file = File::change(&output.path).map_err(|e| open(&output.path, e))?;
                    file.set_size(0).map_err(|e| open(&output.path, e))?;
                    Some(file)
                }
                None => None,
            };
            let next = if index < last {
                Some(pipe().map_err(|e| format!("Cannot connect the programs: {e}"))?)
            } else {
                None
            };
            let from = before.take();
            let input_stream: Stream = match (&input, &from) {
                (Some(file), _) => file.handle().stream(),
                (None, Some(handle)) => handle.stream(),
                (None, None) => INPUT,
            };
            let output_stream = match (&output, &next) {
                (Some(file), _) => file.handle().stream(),
                (None, Some((_, writer))) => writer.stream(),
                (None, None) => OUTPUT,
            };
            let streams = [input_stream, output_stream, ERRORS];
            let program =
                Program::start(&find_program(&stage.name), &arguments, streams, job.background);
            // Our own handles close here. Only the programs keep theirs.
            before = next.map(|(reader, _)| reader);
            program.map_err(|e| explain(&stage.name, e))
        };
        match prepare() {
            Ok(program) => running.push((stage.name.clone(), program)),
            Err(text) => {
                problem = Some(text);
                break;
            }
        }
    }
    // Without a reader, the programs before a problem end by themselves.
    drop(before);
    if job.background && problem.is_none() {
        let names: Vec<_> = running.iter().map(|(name, _)| name.to_string()).collect();
        print!("{} runs in the background", names.join(" | "));
        return Ok(());
    }
    if in_window {
        wait_in_window(&running);
    }
    for (name, program) in &running {
        if let Ok(Ending::Crashed(reason)) = program.wait() {
            complain!("{name} crashed: {reason}");
        }
    }
    problem.map_or(Ok(()), Err)
}

/// Waits for programs and stops them when Ctrl+C arrives. On the console, the
/// kernel does that.
fn wait_in_window(running: &[(String, Program)]) {
    const CONTROL_C: u8 = 3;
    while let Some((_, program)) = running.iter().find(|(_, program)| !program.is_over()) {
        if wait_any(&[program, &INPUT], None).is_err() {
            return;
        }
        if !INPUT.is_ready() {
            continue;
        }
        let mut byte = [0];
        let is_over = INPUT.read(&mut byte) == Ok(0);
        if is_over || byte[0] == CONTROL_C {
            // The newest programs with these names are ours.
            let report = report(Report::Programs).unwrap_or_default();
            for (name, _) in running {
                let find = |line: &str| {
                    let words: Vec<&str> = line.split('\t').collect();
                    let is_same =
                        words.get(5).is_some_and(|other| find_program(name).ends_with(other));
                    words[0].parse::<u64>().ok().filter(|_| is_same)
                };
                if let Some(number) = report.lines().filter_map(find).max() {
                    let _ = stop(number);
                }
            }
        }
        if is_over {
            return;
        }
    }
}

fn explain(name: &str, error: Error) -> String {
    match error {
        Error::NotFound | Error::BadName => match luxe_shell::nearest(name) {
            Some(command) => {
                format!("There is no command called {name}. Did you mean {}?", command.name)
            }
            None => format!("There is no command called {name}. Type help for a list."),
        },
        error => format!("Cannot start {name}: {error}"),
    }
}
