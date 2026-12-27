//! The virtual terminal: `ssh thombruce.com` lands in what looks like a shell,
//! the current page above a `$ ` prompt. A few commands move around the
//! content tree as if it were a filesystem (`ls`, `cd`, `pwd`), with `help`,
//! `clear` and `exit`. Up and Down scroll the page; Tab completes a name.
//! A novelty, so it stays small: no history, no flags, no pipes.

use std::sync::Arc;

use sherwood::Content;
use sherwood::content::Target;
use sherwood::ratatui::Frame;
use sherwood::ratatui::layout::{Constraint, Flex, Layout};
use sherwood::ratatui::style::{Modifier, Style};
use sherwood::ratatui::text::{Line, Text};
use sherwood::ratatui::widgets::{Paragraph, Wrap};
use sherwood::tui::{Key, LineInput, PageView, SshLayout, Step};

const PROMPT: &str = "$ ";

// Longest command line.
const MAX_LINE: usize = 200;

// The page, output and prompt share a centered column this wide, as the
// default layout's reading column does.
const WIDTH: u16 = 80;

// Most lines of command output shown; past this, the last ones.
const MAX_OUTPUT: u16 = 8;

const HINT: &str = "Type help for commands, or ls to look around.";

const COMMANDS: [&str; 6] = ["cd", "clear", "exit", "help", "ls", "pwd"];

const HELP: [&str; 7] = [
    "ls [path]   list what's here",
    "cd [path]   go to a page (.. up, ~ or / home)",
    "pwd         where you are",
    "clear       clear this output",
    "exit        leave",
    "",
    "Up and Down scroll the page; Tab completes a name.",
];

pub struct Terminal {
    content: Arc<Content>,
    // Where the visitor is: a page's path ("/" is home).
    cwd: String,
    page: PageView,
    line: LineInput,
    // What the last command printed, below the page.
    output: Vec<Line<'static>>,
}

impl Terminal {
    pub fn new(content: Arc<Content>) -> Self {
        Self {
            content,
            cwd: "/".to_owned(),
            page: PageView::new(),
            line: LineInput::new(MAX_LINE),
            output: vec![dim(HINT)],
        }
    }

    // Run a command line.
    fn run(&mut self, input: &str) -> Step {
        let mut words = input.split_whitespace();
        let Some(command) = words.next() else {
            self.output.clear();
            return Step::Stay;
        };
        let arg = words.next();
        let printed = match command {
            "ls" => self.ls(arg),
            "cd" => self.cd(arg),
            "pwd" => vec![self.cwd.clone()],
            "help" => HELP.iter().map(|&line| line.to_owned()).collect(),
            "clear" => {
                self.output.clear();
                return Step::Stay;
            }
            "exit" => return Step::Quit,
            _ => vec![format!("{command}: command not found")],
        };
        self.output = std::iter::once(Line::from(format!("{PROMPT}{input}")))
            .chain(printed.into_iter().map(Line::from))
            .collect();
        Step::Stay
    }

    fn ls(&self, arg: Option<&str>) -> Vec<String> {
        let path = arg.map_or_else(|| self.dir(), |arg| self.locate(arg));
        match self.kind(&path) {
            Kind::Dir => {
                let names: Vec<String> = self
                    .children(&path)
                    .into_iter()
                    .map(|(name, dir)| if dir { format!("{name}/") } else { name })
                    .collect();
                if names.is_empty() {
                    Vec::new()
                } else {
                    vec![names.join("  ")]
                }
            }
            // `ls` on a file prints its name.
            Kind::Page => vec![name(&path).to_owned()],
            Kind::Missing => vec![format!(
                "ls: cannot access '{}': No such file or directory",
                arg.unwrap_or_default()
            )],
        }
    }

    fn cd(&mut self, arg: Option<&str>) -> Vec<String> {
        let path = arg.map_or_else(|| "/".to_owned(), |arg| self.locate(arg));
        if self.kind(&path) == Kind::Missing {
            return vec![format!(
                "cd: no such file or directory: {}",
                arg.unwrap_or_default()
            )];
        }
        self.cwd = path;
        self.page.to_top();
        Vec::new()
    }

    // Where the visitor is, as a directory: a page's own, or `cwd` itself.
    fn dir(&self) -> String {
        if self.kind(&self.cwd) == Kind::Page {
            parent(&self.cwd).to_owned()
        } else {
            self.cwd.clone()
        }
    }

    // An argument as an absolute path. On a page, a name that isn't under it
    // (and nothing is: pages hold nothing) is tried beside it, so `cd
    // contact` works from About, while `..` still goes up to its directory.
    fn locate(&self, arg: &str) -> String {
        let path = resolve(&self.cwd, arg);
        if self.kind(&path) == Kind::Missing && self.kind(&self.cwd) == Kind::Page {
            resolve(&self.dir(), arg)
        } else {
            path
        }
    }

    fn kind(&self, path: &str) -> Kind {
        if path == "/" || self.content.listings.iter().any(|l| l.path == path) {
            Kind::Dir
        } else if self.content.docs.iter().any(|d| d.path == path) {
            Kind::Page
        } else {
            Kind::Missing
        }
    }

    // What's in a directory, by name, sorted, and whether each is one too.
    // The root holds the top-level pages (not home itself) and listings.
    fn children(&self, path: &str) -> Vec<(String, bool)> {
        let mut found: Vec<(String, bool)> = if path == "/" {
            let docs = self
                .content
                .docs
                .iter()
                .filter(|d| d.parent.is_none() && d.path != "/");
            let listings = self.content.listings.iter().filter(|l| l.parent.is_none());
            docs.map(|d| (name(&d.path).to_owned(), false))
                .chain(listings.map(|l| (name(&l.path).to_owned(), true)))
                .collect()
        } else {
            self.content
                .listings
                .iter()
                .find(|l| l.path == path)
                .map(|l| {
                    l.entries
                        .iter()
                        .map(|e| {
                            let dir = matches!(e.target, Target::Listing(_));
                            (name(&e.path).to_owned(), dir)
                        })
                        .collect()
                })
                .unwrap_or_default()
        };
        found.sort();
        found
    }

    // Tab: complete the word being typed, a command first and then a path.
    // One match fills it in; several are listed, and their common start
    // filled in.
    fn complete(&mut self) {
        // Only at the end of the line, where the word being typed is.
        if self.line.before_cursor() != self.line.text() {
            return;
        }
        let text = self.line.text().trim_start().to_owned();
        let (head, typed) = text
            .rsplit_once(' ')
            .map_or(("", text.as_str()), |(h, w)| (h, w));
        let command = !text.contains(' ');
        // `~` alone means home, so complete what's in it.
        let word = if typed == "~" { "~/" } else { typed };
        let candidates: Vec<String> = if command {
            COMMANDS
                .iter()
                .filter(|c| c.starts_with(word))
                .map(|c| (*c).to_owned())
                .collect()
        } else {
            let (dir, stem) = word.rsplit_once('/').map_or(("", word), |(d, s)| (d, s));
            let dir_path = if dir.is_empty() && word.starts_with('/') {
                "/".to_owned()
            } else if dir.is_empty() {
                self.dir()
            } else {
                self.locate(dir)
            };
            let prefix = if word.contains('/') {
                format!("{dir}/")
            } else {
                String::new()
            };
            self.children(&dir_path)
                .into_iter()
                .filter(|(name, _)| name.starts_with(stem))
                .map(|(name, is_dir)| format!("{prefix}{name}{}", if is_dir { "/" } else { "" }))
                .collect()
        };
        let lead = if command {
            String::new()
        } else {
            format!("{head} ")
        };
        match candidates.as_slice() {
            [] => {}
            // A command is followed by its argument.
            [only] if command => self.set_line(&format!("{only} ")),
            [only] => self.set_line(&format!("{lead}{only}")),
            several => {
                let common = common_prefix(several);
                if common.len() > typed.len() {
                    self.set_line(&format!("{lead}{common}"));
                }
                self.output = vec![
                    Line::from(format!("{PROMPT}{text}")),
                    Line::from(several.join("  ")),
                ];
            }
        }
    }

    fn set_line(&mut self, text: &str) {
        self.line.take();
        for c in text.chars() {
            self.line.edit(Key::Char(c));
        }
    }
}

impl SshLayout for Terminal {
    fn draw(&mut self, frame: &mut Frame) {
        let [column] = Layout::horizontal([Constraint::Max(WIDTH)])
            .flex(Flex::Center)
            .areas(frame.area());
        let output = Paragraph::new(Text::from(self.output.clone())).wrap(Wrap { trim: false });
        let lines = u16::try_from(output.line_count(column.width)).unwrap_or(u16::MAX);
        let shown = lines.min(MAX_OUTPUT);
        let [page, rule, out, prompt] = Layout::vertical([
            Constraint::Min(1),
            Constraint::Length(1),
            Constraint::Length(shown),
            Constraint::Length(1),
        ])
        .areas(column);

        let text = self.content.terminal_text(&self.cwd).unwrap_or_default();
        self.page.render(frame, page, text);
        frame.render_widget(dim(&"─".repeat(usize::from(rule.width))), rule);
        // The last lines, if there are more than fit.
        frame.render_widget(output.scroll((lines.saturating_sub(shown), 0)), out);

        // The end of the line, if it's wider than the column.
        let typed = format!("{PROMPT}{}", self.line.text());
        let before = Line::from(format!("{PROMPT}{}", self.line.before_cursor())).width();
        let before = u16::try_from(before).unwrap_or(u16::MAX);
        let overflow = before.saturating_sub(prompt.width.saturating_sub(1));
        frame.render_widget(Paragraph::new(typed).scroll((0, overflow)), prompt);
        // A terminal too short to show the prompt gets no cursor either.
        if prompt.height > 0 {
            frame.set_cursor_position((
                prompt.x.saturating_add(before.saturating_sub(overflow)),
                prompt.y,
            ));
        }
    }

    fn key(&mut self, key: Key) -> Step {
        if self.page.key(key) {
            return Step::Stay;
        }
        match key {
            Key::Enter => {
                let input = self.line.take();
                return self.run(input.trim());
            }
            Key::Tab => self.complete(),
            Key::Esc => {
                self.line.take();
            }
            other => {
                self.line.edit(other);
            }
        }
        Step::Stay
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Dir,
    Page,
    Missing,
}

// `arg` as an absolute path from `base`, unless it starts at `/` or `~`
// (home); `.` and `..` as in a shell, stopping at the root.
fn resolve(base: &str, arg: &str) -> String {
    let (base, rest) = match arg.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => ("", rest),
        _ if arg.starts_with('/') => ("", arg),
        _ => (base, arg),
    };
    let mut parts: Vec<&str> = base.split('/').filter(|s| !s.is_empty()).collect();
    for segment in rest.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            name => parts.push(name),
        }
    }
    format!("/{}", parts.join("/"))
}

// The directory a path sits in.
fn parent(path: &str) -> &str {
    match path.rsplit_once('/') {
        Some(("", _)) | None => "/",
        Some((head, _)) => head,
    }
}

// The last segment of a path: its name in `ls`.
fn name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn dim(text: &str) -> Line<'static> {
    Line::styled(
        text.to_owned(),
        Style::default().add_modifier(Modifier::DIM),
    )
}

// The longest start shared by every candidate.
fn common_prefix(candidates: &[String]) -> String {
    let Some(first) = candidates.first() else {
        return String::new();
    };
    let mut common = first.clone();
    for other in candidates {
        while !other.starts_with(&common) {
            common.pop();
        }
    }
    common
}

// Tests are allowed to panic (asserts); the panic-restriction lints target the
// long-running server, not the test harness.
#[cfg(test)]
#[allow(clippy::panic_in_result_fn)]
mod tests {
    use super::{Key, SshLayout, Step, Terminal};
    use sherwood::ratatui::Terminal as Screen;
    use sherwood::ratatui::backend::TestBackend;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn terminal() -> Result<Terminal, sherwood::Error> {
        Ok(Terminal::new(crate::site().load()?))
    }

    fn type_line(t: &mut Terminal, line: &str) -> Step {
        for c in line.chars() {
            t.key(Key::Char(c));
        }
        t.key(Key::Enter)
    }

    fn output(t: &Terminal) -> Vec<String> {
        t.output.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn ls_lists_the_root_and_directories() -> TestResult {
        let mut t = terminal()?;
        type_line(&mut t, "ls");
        assert_eq!(
            output(&t),
            ["$ ls", "about  blog/  code/  colophon  contact"]
        );
        type_line(&mut t, "ls code");
        assert_eq!(
            output(&t).get(1).map(String::as_str),
            Some("drizzle  flexi/  inkpot  tonic")
        );
        type_line(&mut t, "ls about");
        assert_eq!(output(&t).get(1).map(String::as_str), Some("about"));
        type_line(&mut t, "ls nope");
        assert!(
            output(&t)
                .get(1)
                .is_some_and(|l| l.contains("No such file"))
        );
        Ok(())
    }

    #[test]
    fn cd_moves_around_like_a_shell() -> TestResult {
        let mut t = terminal()?;
        type_line(&mut t, "cd code/flexi");
        assert_eq!(t.cwd, "/code/flexi");
        type_line(&mut t, "cd ../inkpot");
        assert_eq!(t.cwd, "/code/inkpot");
        type_line(&mut t, "pwd");
        assert_eq!(output(&t), ["$ pwd", "/code/inkpot"]);
        type_line(&mut t, "cd ~/blog");
        assert_eq!(t.cwd, "/blog");
        type_line(&mut t, "cd /about");
        assert_eq!(t.cwd, "/about");
        type_line(&mut t, "cd nope");
        assert_eq!(t.cwd, "/about", "a missing path leaves you where you were");
        assert!(
            output(&t)
                .get(1)
                .is_some_and(|l| l.contains("no such file"))
        );
        type_line(&mut t, "cd");
        assert_eq!(t.cwd, "/", "cd alone goes home");
        Ok(())
    }

    #[test]
    fn on_a_page_names_resolve_beside_it() -> TestResult {
        let mut t = terminal()?;
        type_line(&mut t, "cd about");
        type_line(&mut t, "cd contact");
        assert_eq!(t.cwd, "/contact", "a sibling, without ../");
        type_line(&mut t, "ls");
        assert_eq!(
            output(&t).get(1).map(String::as_str),
            Some("about  blog/  code/  colophon  contact"),
            "ls on a page lists its directory"
        );
        type_line(&mut t, "cd /code/inkpot");
        type_line(&mut t, "cd ..");
        assert_eq!(t.cwd, "/code", ".. from a page is its directory");
        type_line(&mut t, "cd inkpot");
        type_line(&mut t, "cd tonic");
        assert_eq!(t.cwd, "/code/tonic");
        type_line(&mut t, "cd ../tonic");
        assert_eq!(t.cwd, "/code/tonic", "../ still works");
        Ok(())
    }

    #[test]
    fn exit_quits_and_unknown_commands_say_so() -> TestResult {
        let mut t = terminal()?;
        assert_eq!(type_line(&mut t, "rm -rf /"), Step::Stay);
        assert_eq!(
            output(&t).get(1).map(String::as_str),
            Some("rm: command not found")
        );
        assert_eq!(type_line(&mut t, "exit"), Step::Quit);
        Ok(())
    }

    #[test]
    fn tab_completes_commands_and_paths() -> TestResult {
        let mut t = terminal()?;
        let tab = |t: &mut Terminal, typed: &str| {
            t.line.take();
            for c in typed.chars() {
                t.key(Key::Char(c));
            }
            t.key(Key::Tab);
            t.line.text().to_owned()
        };
        assert_eq!(tab(&mut t, "pw"), "pwd ");
        assert_eq!(tab(&mut t, "cd bl"), "cd blog/");
        assert_eq!(tab(&mut t, "cd code/fl"), "cd code/flexi/");
        assert_eq!(
            tab(&mut t, "cd co"),
            "cd co",
            "ambiguous: listed, not filled"
        );
        assert_eq!(
            output(&t).get(1).map(String::as_str),
            Some("code/  colophon  contact")
        );
        assert_eq!(tab(&mut t, "c"), "c", "cd and clear");
        assert_eq!(output(&t).get(1).map(String::as_str), Some("cd  clear"));
        assert_eq!(tab(&mut t, "  pw"), "pwd ", "leading spaces");
        assert_eq!(tab(&mut t, "cd ~"), "cd ~/");
        assert_eq!(tab(&mut t, "cd /code/to"), "cd /code/tonic");
        // From a page, names complete beside it.
        t.line.take();
        type_line(&mut t, "cd /code/inkpot");
        assert_eq!(t.cwd, "/code/inkpot");
        assert_eq!(tab(&mut t, "cd to"), "cd tonic");
        Ok(())
    }

    #[test]
    fn draws_the_page_above_a_prompt_with_the_cursor() -> TestResult {
        let mut t = terminal()?;
        for c in "ls".chars() {
            t.key(Key::Char(c));
        }
        let mut screen = Screen::new(TestBackend::new(100, 20))?;
        screen.draw(|f| t.draw(f))?;
        let drawn = screen.backend().to_string();
        assert!(drawn.contains("$ ls"), "{drawn}");
        assert!(drawn.contains("Type help"), "{drawn}");
        // The column is centered: 10 columns in, then "$ ls".
        assert_eq!(screen.get_cursor_position()?, (14, 19).into());
        Ok(())
    }

    #[test]
    fn a_tiny_terminal_draws_without_a_stray_cursor() -> TestResult {
        let mut t = terminal()?;
        for (w, h) in [(1, 1), (80, 1), (2, 2), (10, 3)] {
            let mut screen = Screen::new(TestBackend::new(w, h))?;
            screen.draw(|f| t.draw(f))?;
            let cursor = screen.get_cursor_position()?;
            assert!(cursor.x < w && cursor.y < h, "{w}x{h}: {cursor:?}");
        }
        Ok(())
    }
}
