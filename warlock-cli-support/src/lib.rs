//! Shared command help and output controls. Engines and in-process callers keep
//! their own argument parsers and never inherit a process-wide verbosity setting.
use std::ffi::OsStr;
use std::fmt::{Display, Write};
use std::sync::{Arc, Mutex};
use std::time::Instant;

#[derive(Debug, Clone)]
pub struct Topic {
    path: &'static str,
    usage: &'static str,
    description: &'static str,
    options: &'static str,
    example: &'static str,
}

impl Topic {
    pub const fn new(
        path: &'static str,
        usage: &'static str,
        description: &'static str,
        options: &'static str,
        example: &'static str,
    ) -> Self {
        Self {
            path,
            usage,
            description,
            options,
            example,
        }
    }

    fn render(&self, tool: &str, topics: &[Self]) -> String {
        let command = format!("{tool} {}", self.path);
        let mut text = format!(
            "Usage: {} {}\n\n{}\n",
            command.trim_end(),
            self.usage,
            self.description
        );
        let mut heading = "\nCommands:\n";
        for topic in topics {
            let (parent, name) = topic.path.rsplit_once(' ').unwrap_or(("", topic.path));
            if parent == self.path && !name.is_empty() {
                text.push_str(heading);
                heading = "";
                let _ = writeln!(
                    text,
                    "  {name:<18} {}",
                    topic.description.lines().next().unwrap_or_default()
                );
            }
        }
        if heading.is_empty() {
            let _ = writeln!(
                text,
                "\nRun {} <command> --help for details.",
                command.trim_end()
            );
        }
        text.push_str("\nOptions:\n");
        for line in self.options.lines() {
            let _ = writeln!(text, "  {line}");
        }
        text.push_str("  -h, --help       Show help without running the command\n  -v, --verbose    Show stages and timing on stderr\n  -vv              Include troubleshooting details\n  -q, --quiet      Hide progress and routine notices, keeping results and errors\n");
        text.push_str("\nExample:\n");
        for line in self.example.lines() {
            let _ = writeln!(text, "  {line}");
        }
        text
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Level {
    #[default]
    Normal,
    Quiet,
    Verbose,
    Detailed,
}

#[derive(Debug, Default, Clone)]
pub struct Output {
    tool: &'static str,
    level: Level,
    start: Option<Instant>,
    // A machine-readable failure must be the only object on stderr. Hold
    // traces until success only when the command uses structured diagnostics.
    pending: Option<Arc<Mutex<String>>>,
}

impl Output {
    pub fn is_normal(&self) -> bool {
        self.level == Level::Normal
    }
    pub fn is_quiet(&self) -> bool {
        self.level == Level::Quiet
    }
    fn is_verbose(&self) -> bool {
        matches!(self.level, Level::Verbose | Level::Detailed)
    }

    pub fn verbose(&self, message: impl Display) {
        if let Some(pending) = &self.pending {
            let mut text = pending.lock().unwrap_or_else(|err| err.into_inner());
            let _ = writeln!(text, "{}: {message}", self.tool);
        } else if self.is_verbose() {
            eprintln!("{}: {message}", self.tool);
        }
    }

    pub fn detail(&self, message: impl Display) {
        if self.level == Level::Detailed {
            self.verbose(message);
        }
    }

    pub fn finish(&self, success: bool) {
        if let Some(start) = self.start {
            self.verbose(format_args!("elapsed {} ms", start.elapsed().as_millis()));
        }
        if success && let Some(pending) = &self.pending {
            eprint!("{}", pending.lock().unwrap_or_else(|err| err.into_inner()));
        }
    }

    pub fn flag(&self) -> Option<&'static str> {
        match self.level {
            Level::Normal => None,
            Level::Quiet => Some("--quiet"),
            Level::Verbose => Some("--verbose"),
            Level::Detailed => Some("-vv"),
        }
    }
}

#[derive(Debug)]
pub struct Invocation<T> {
    pub args: Vec<T>,
    pub output: Output,
}

#[derive(Default)]
struct Flags {
    help: bool,
    verbose: u8,
    quiet: bool,
}

impl Flags {
    fn take(&mut self, arg: &str) -> bool {
        match arg {
            "-h" | "--help" => self.help = true,
            "-q" | "--quiet" => self.quiet = true,
            "-v" | "--verbose" => self.verbose = self.verbose.saturating_add(1),
            "-vv" => self.verbose = 2,
            _ => return false,
        }
        true
    }

    fn output(&self, tool: &'static str) -> Output {
        let level = if self.quiet {
            Level::Quiet
        } else if self.verbose == 0
            || std::env::var("WARLOCK_DIAGNOSTIC_FORMAT")
                .is_ok_and(|s| s.eq_ignore_ascii_case("json"))
        {
            Level::Normal
        } else if self.verbose == 1 {
            Level::Verbose
        } else {
            Level::Detailed
        };
        Output {
            tool,
            level,
            start: matches!(level, Level::Verbose | Level::Detailed).then(Instant::now),
            pending: None,
        }
    }
}

pub fn is_output_or_help_flag(word: &str) -> bool {
    Flags::default().take(word)
}

fn takes_value(flag: &str, value_flags: &[&str]) -> bool {
    value_flags
        .iter()
        .any(|value| flag == *value || value.strip_prefix('-') == Some(flag))
}

/// Strip only global flags. Never interpret command option values, including
/// repeated literal arguments such as `arcana consumer add --arg --help`.
///
/// `literal_value_flags` always consume the next token, even when it looks
/// like a global flag. Ordinary values may also be filenames like `-q`.
/// Only help interrupts an incomplete option, e.g. `arcana scan --state --help`.
fn split<T: AsRef<OsStr>>(
    args: Vec<T>,
    value_flags: &[&str],
    literal_value_flags: &[&str],
) -> (Flags, Vec<T>) {
    let mut flags = Flags::default();
    let mut rest = Vec::with_capacity(args.len());
    let mut iter = args.into_iter().peekable();
    while let Some(arg) = iter.next() {
        let word = arg.as_ref().to_str().unwrap_or_default();
        if word == "--" {
            rest.push(arg);
            rest.extend(iter);
            break;
        }
        if flags.take(word) {
            continue;
        }
        let literal = word.starts_with('-') && takes_value(word, literal_value_flags);
        let valued = !literal
            && word.starts_with('-')
            && takes_value(word, value_flags)
            && iter
                .peek()
                .is_some_and(|next| !matches!(next.as_ref().to_str(), Some("-h" | "--help")));
        rest.push(arg);
        if literal || valued {
            rest.extend(iter.next());
        }
    }
    (flags, rest)
}

fn topic_for<'a, T: AsRef<OsStr>>(
    args: &[T],
    topics: &'a [Topic],
    strict: bool,
    value_flags: &[&str],
) -> Option<&'a Topic> {
    let mut topic = topics.iter().find(|t| t.path.is_empty())?;
    let mut words = args.iter().map_while(|arg| arg.as_ref().to_str());
    while let Some(word) = words.next() {
        if word.starts_with('-') {
            let flag = word.split('=').next()?;
            if !takes_value(flag, value_flags) {
                break;
            }
            if flag == word {
                words.next();
            }
            continue;
        }
        let path = format!("{} {word}", topic.path);
        match topics.iter().find(|t| t.path == path.trim_start()) {
            Some(child) => topic = child,
            None if strict || topic.path.is_empty() => return None,
            None => break,
        }
    }
    Some(topic)
}

/// Why `prepare` stopped before dispatching a command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrepareExit {
    /// Requested help text was printed to stdout; exit with code 0.
    Help,
    /// Unknown help topic. The caller formats the usage error, honoring
    /// JSON diagnostics when `json_diagnostics` is set, and exits with code 2.
    UnknownTopic {
        message: String,
        json_diagnostics: bool,
    },
}

/// An early exit has already printed the requested help, or reports an
/// unknown help topic for the caller to format.
pub fn prepare<T: AsRef<OsStr>>(
    tool: &'static str,
    args: Vec<T>,
    topics: &[Topic],
    value_flags: &[&str],
    literal_value_flags: &[&str],
    json_diagnostics: impl FnOnce(&[T]) -> bool,
) -> Result<Invocation<T>, PrepareExit> {
    let (flags, args) = split(args, value_flags, literal_value_flags);
    let help = args.first().is_some_and(|a| a.as_ref() == "help");
    let topic = topic_for(&args[usize::from(help)..], topics, help, value_flags);
    if help || flags.help {
        if let Some(topic) = topic {
            print!("{}", topic.render(tool, topics));
            return Err(PrepareExit::Help);
        }
        return Err(PrepareExit::UnknownTopic {
            message: format!(
                "{tool}: unknown help topic. Run {tool} --help for available commands."
            ),
            json_diagnostics: json_diagnostics(&args),
        });
    }
    let mut output = flags.output(tool);
    if output.is_verbose() && json_diagnostics(&args) {
        output.pending = Some(Default::default());
    }
    let name = topic.map_or("", |t| t.path);
    output.verbose(format_args!(
        "starting {}",
        if name.is_empty() { tool } else { name }
    ));
    Ok(Invocation { args, output })
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOPICS: &[Topic] = &[
        Topic::new("", "<command>", "Tool.", "", "tool group"),
        Topic::new("group", "<action>", "Group.", "", "tool group list"),
        Topic::new(
            "group list",
            "[--arg <value>]",
            "List items.",
            "--arg <value>  Literal argument",
            "tool group list",
        ),
    ];

    #[test]
    fn help_resolves_nested_topics_without_running_commands() {
        for args in [
            vec!["help", "group", "list"],
            vec!["group", "list", "-h"],
            vec!["group", "list", "--help"],
        ] {
            assert_eq!(
                prepare("tool", args, TOPICS, &[], &[], |_| false).unwrap_err(),
                PrepareExit::Help
            );
        }
        assert_eq!(
            prepare("tool", vec!["help", "missing"], TOPICS, &[], &[], |_| false).unwrap_err(),
            PrepareExit::UnknownTopic {
                message: "tool: unknown help topic. Run tool --help for available commands.".into(),
                json_diagnostics: false,
            }
        );
        let root = TOPICS[0].render("tool", TOPICS);
        assert!(root.contains("Group."));
        assert!(!root.contains("List items."));
        let nested = TOPICS[2].render("tool", TOPICS);
        assert!(nested.contains("Usage: tool group list [--arg <value>]"));
        assert!(nested.contains("Literal argument"));
    }

    #[test]
    fn literal_values_and_terminators_survive_global_options() {
        let args = vec![
            "-v", "group", "list", "--arg", "--help", "-arg", "-vv", "--", "-q", "-h",
        ];
        let (flags, rest) = split(args.clone(), &[], &["--arg"]);
        assert_eq!(rest, args[1..]);
        assert_eq!(flags.verbose, 1);
        assert!(!flags.help && !flags.quiet);
    }

    #[test]
    fn repeated_verbose_and_quiet_have_consistent_precedence() {
        for args in [vec!["-vv"], vec!["-v", "-v"], vec!["--verbose", "-v"]] {
            let (flags, rest) = split(args, &[], &[]);
            assert_eq!(flags.verbose, 2);
            assert!(rest.is_empty());
        }
        for args in [vec!["--quiet", "-v"], vec!["-vv", "-q"]] {
            let (flags, _) = split(args, &[], &[]);
            assert!(flags.output("tool").is_quiet());
        }
    }

    #[test]
    fn incomplete_option_allows_help_and_trailing_quiet_is_global() {
        let (flags, rest) = split(vec!["sync", "--state", "--help"], &["--state"], &[]);
        assert_eq!(rest, ["sync", "--state"]);
        assert!(flags.help);

        let (flags, rest) = split(
            vec!["sync", "--state", "graph", "--quiet"],
            &["--state"],
            &[],
        );
        assert_eq!(rest, ["sync", "--state", "graph"]);
        assert!(flags.quiet && !flags.help);
    }

    #[test]
    fn output_flags_cannot_shift_an_option_value() {
        for value in ["-q", "--quiet", "-v", "-vv", "--verbose"] {
            let args = vec!["init", "--write", value, "--json"];
            let (flags, rest) = split(args.clone(), &["--write"], &[]);
            assert_eq!(rest, args);
            assert!(!flags.quiet && flags.verbose == 0);
        }
    }

    #[test]
    fn literal_value_flags_consume_output_looking_values() {
        let (flags, rest) = split(
            vec!["group", "list", "--arg", "--help", "--arg", "-q"],
            &[],
            &["--arg"],
        );
        assert_eq!(rest, ["group", "list", "--arg", "--help", "--arg", "-q"]);
        assert!(!flags.help && !flags.quiet);
    }

    #[test]
    fn unknown_topic_reports_json_diagnostics_intent() {
        for (args, expected) in [
            (vec!["missing", "--help"], false),
            (vec!["missing", "--help", "--json"], true),
        ] {
            assert_eq!(
                prepare("tool", args, TOPICS, &[], &[], |rest| {
                    rest.iter().any(|a| *a == "--json")
                })
                .unwrap_err(),
                PrepareExit::UnknownTopic {
                    message: "tool: unknown help topic. Run tool --help for available commands."
                        .into(),
                    json_diagnostics: expected,
                }
            );
        }
    }
}
