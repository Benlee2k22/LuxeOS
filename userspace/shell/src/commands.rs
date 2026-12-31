use alloc::vec;
use alloc::vec::Vec;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Files,
    Programs,
    System,
    Tests,
}

pub struct Command {
    pub name: &'static str,
    pub usage: &'static str,
    pub description: &'static str,
    /// Names from other systems that people may be used to.
    pub other_names: &'static [&'static str],
    pub group: Group,
    /// Part of the shell itself instead of a program on the disk.
    pub built_in: bool,
}

const fn program(
    group: Group,
    usage: &'static str,
    description: &'static str,
    other_names: &'static [&'static str],
) -> Command {
    // The usage starts with the name.
    let mut end = 0;
    while end < usage.len() && usage.as_bytes()[end] != b' ' {
        end += 1;
    }
    let name = usage.split_at(end).0;
    Command { name, usage, description, other_names, group, built_in: false }
}

const fn built_in(
    group: Group,
    usage: &'static str,
    description: &'static str,
    other_names: &'static [&'static str],
) -> Command {
    Command { built_in: true, ..program(group, usage, description, other_names) }
}

use Group::{Files, Programs, System, Tests};

pub const COMMANDS: &[Command] = &[
    program(Files, "list [folder]", "Shows what is in a folder", &["ls", "dir"]),
    built_in(Files, "go [folder]", "Changes the current folder", &["cd"]),
    program(Files, "show <file>", "Shows a text file", &["cat", "type", "more", "less"]),
    program(Files, "write <file> <text>", "Saves a text, replacing the old one", &[]),
    program(Files, "copy <from> <to>", "Copies a file or folder", &["cp"]),
    program(
        Files,
        "move <from> <to>",
        "Moves or renames a file or folder",
        &["mv", "rename", "ren"],
    ),
    program(
        Files,
        "delete <file> [--all]",
        "Deletes, with --all also full folders",
        &["rm", "del"],
    ),
    program(Files, "folder <name>", "Creates a folder", &["mkdir", "md"]),
    program(Files, "find <text> [folder]", "Finds files by a part of their name", &[]),
    program(Files, "search <text> [file]", "Shows the lines that contain a text", &["grep"]),
    program(Files, "count [file]", "Counts lines, words and bytes", &["wc"]),
    program(Programs, "programs", "Shows what is running", &["ps", "top", "tasks"]),
    program(
        Programs,
        "luxe [command]",
        "Installs, updates and removes programs",
        &["apt", "winget"],
    ),
    program(Programs, "stop <name or number>", "Stops a program", &["kill"]),
    program(System, "play <file>", "Plays a WAV or MP3 file, or a tone: play tone 440", &["aplay"]),
    program(System, "volume [0-100|on|off]", "Shows or changes the volume", &["mute"]),
    program(System, "system", "Describes this computer", &["free", "df", "uptime", "uname"]),
    program(System, "devices", "Lists the devices", &["lspci"]),
    program(System, "log", "Shows the kernel log", &["dmesg"]),
    program(
        System,
        "network",
        "Shows the connection to the network",
        &["ipconfig", "ifconfig", "ip"],
    ),
    program(System, "ping <name>", "Measures how fast another computer answers", &[]),
    program(System, "lookup <name>", "Finds the address of a name", &["nslookup", "dig", "host"]),
    program(Files, "download <address> [file]", "Saves a file from the web", &["wget", "curl"]),
    program(System, "date [2027-01-31 18:30]", "Shows or sets date and time", &["time", "clock"]),
    program(System, "echo <text>", "Repeats a text", &["print"]),
    built_in(System, "help [command]", "Explains the commands", &["man", "?"]),
    built_in(System, "history [clear]", "Shows or forgets earlier commands", &[]),
    built_in(System, "clear", "Clears the screen", &["cls"]),
    program(System, "battery", "Shows batteries and temperatures", &["power", "sensors"]),
    program(System, "sleep", "Lets the computer sleep until you press a key", &["suspend"]),
    program(System, "restart", "Restarts the computer", &["reboot"]),
    program(System, "shutdown", "Turns the computer off", &["poweroff", "halt", "exit"]),
    program(Programs, "desktop", "Opens the desktop with its windows", &["startx"]),
    program(Tests, "primes", "Counts primes on every core", &[]),
    program(Tests, "crash <0 to 12>", "Breaks a rule and gets stopped", &[]),
    program(Tests, "check", "Tests the kernel from inside a program", &[]),
];

/// Finds a command by any of its names.
pub fn find(name: &str) -> Option<&'static Command> {
    let same = |other: &str| other.eq_ignore_ascii_case(name);
    COMMANDS.iter().find(|c| same(c.name) || c.other_names.iter().any(|other| same(other)))
}

/// Finds the command that somebody probably meant.
pub fn nearest(name: &str) -> Option<&'static Command> {
    let name = name.to_lowercase();
    // Short names have too many neighbours.
    let limit = match name.chars().count() {
        0..=2 => return None,
        3..=5 => 1,
        _ => 2,
    };
    let near = |c: &'static Command| {
        let names = [c.name].into_iter().chain(c.other_names.iter().copied());
        names.map(|other| distance(&name, other)).min().map(|distance| (distance, c))
    };
    let (distance, command) = COMMANDS.iter().filter_map(near).min_by_key(|(d, _)| *d)?;
    (distance <= limit).then_some(command)
}

/// How many letters have to be added, removed, changed or swapped with their
/// neighbour to turn one word into the other.
fn distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut rows: Vec<Vec<usize>> = vec![(0..=b.len()).collect()];
    for i in 1..=a.len() {
        let mut row = vec![i];
        for j in 1..=b.len() {
            let same = a[i - 1] == b[j - 1];
            let mut best = (rows[i - 1][j] + 1)
                .min(row[j - 1] + 1)
                .min(rows[i - 1][j - 1] + usize::from(!same));
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(rows[i - 2][j - 2] + 1);
            }
            row.push(best);
        }
        rows.push(row);
    }
    rows[a.len()][b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_mistakes() {
        for (typed, meant) in [("lsit", "list"), ("Delet", "delete"), ("shutdwon", "shutdown")] {
            assert_eq!(nearest(typed).unwrap().name, meant);
        }
        for typed in ["", "xy", "banana", "nonsense"] {
            assert!(nearest(typed).is_none(), "{typed}");
        }
    }

    #[test]
    fn every_name_is_unique() {
        let mut names: Vec<_> = COMMANDS
            .iter()
            .flat_map(|c| [c.name].into_iter().chain(c.other_names.iter().copied()))
            .collect();
        let all = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), all);
        assert_eq!(find("LS").unwrap().name, "list");
        assert_eq!(find("write").unwrap().usage, "write <file> <text>");
        assert!(find("").is_none());
    }
}
