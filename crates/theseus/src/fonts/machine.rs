//! Where Theseus runs and what it is read in, as far as the environment tells.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

/// This computer and this process's place on it. Tests make up their own.
#[derive(Clone)]
pub struct Machine {
    pub env: BTreeMap<OsString, OsString>,
    pub mac: bool,
    /// Where `/proc`, `/run` and the like are.
    pub root: PathBuf,
}

/// Whether the terminal that shows Theseus takes its fonts from this computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Here,
    /// Also from here, but there is no `fc-list` to ask what it has.
    Mac,
    Ssh,
    Wsl,
    Container,
    /// The text console, which has a small font of its own.
    Console,
    /// Started with sudo: the home folder may be root's.
    Sudo,
}

/// A terminal that says who it is.
pub struct Terminal {
    pub name: &'static str,
    /// It draws the lines and blocks, or the braille dots, without a font.
    pub lines: bool,
    pub dots: bool,
    /// Where its font is set to D2Coding by hand.
    pub choose: &'static str,
    /// How it keeps its font and draws only Korean in D2Coding, where that has been tried.
    pub korean: Option<&'static str>,
}

const fn draws(name: &'static str, dots: bool, choose: &'static str) -> Terminal {
    Terminal {
        name,
        lines: true,
        dots,
        choose,
        korean: None,
    }
}

// Who draws what was read from their sources: U+2500 to 259F, and for the first five and Konsole
// U+2800 to 28FF.
static GHOSTTY: Terminal = draws(
    "Ghostty",
    true,
    "font-family = D2Coding    in ~/.config/ghostty/config",
);
static KITTY: Terminal = draws(
    "kitty",
    true,
    "font_family D2Coding    in ~/.config/kitty/kitty.conf",
);
static FOOT: Terminal = draws(
    "foot",
    true,
    "font=D2Coding:size=11    in ~/.config/foot/foot.ini, under [main]",
);
static WEZTERM: Terminal = Terminal {
    korean: Some(
        "config.font = wezterm.font_with_fallback({ \"your font\", { family = \"D2Coding\", scale = 1.2 } })    in ~/.config/wezterm/wezterm.lua; 1.1 if rows touch",
    ),
    ..draws(
        "WezTerm",
        true,
        "config.font = wezterm.font(\"D2Coding\")    in ~/.config/wezterm/wezterm.lua",
    )
};
static KONSOLE: Terminal = draws(
    "Konsole",
    true,
    "Settings > Edit Current Profile > Appearance > Font: D2Coding",
);
static ALACRITTY: Terminal = draws(
    "Alacritty",
    false,
    "normal = { family = \"D2Coding\" }    in ~/.config/alacritty/alacritty.toml, under [font]",
);
static GNOME: Terminal = draws(
    "GNOME Terminal",
    false,
    "Preferences > your profile > Text > Custom font: D2Coding",
);
static ITERM: Terminal = draws(
    "iTerm2",
    false,
    "Settings > Profiles > Text > Font: D2Coding",
);
static APPLE: Terminal = draws(
    "Terminal",
    false,
    "Settings > Profiles > Text > Font > Change: D2Coding",
);
static WINDOWS: Terminal = draws(
    "Windows Terminal",
    false,
    "Settings > Defaults > Appearance > Font face: D2Coding",
);

impl Machine {
    pub fn this() -> Machine {
        Machine {
            env: std::env::vars_os().collect(),
            mac: cfg!(target_os = "macos"),
            root: "/".into(),
        }
    }

    /// A variable that is set to something.
    pub(super) fn var(&self, name: &str) -> Option<&OsString> {
        self.env
            .get(&OsString::from(name))
            .filter(|v| !v.is_empty())
    }

    pub(super) fn path(&self, name: &str) -> Option<PathBuf> {
        self.var(name)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    }

    /// A program of this computer, run in this environment; what it printed. `None`: it is not
    /// here, or it failed.
    pub(super) fn ask(&self, program: &str, args: &[&str]) -> Option<String> {
        let mut command = Command::new(program);
        command.args(args).env_clear().envs(&self.env);
        let out = command.output().ok().filter(|o| o.status.success())?;
        Some(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    pub fn place(&self) -> Place {
        if self.var("SUDO_USER").is_some() {
            Place::Sudo
        } else if self.over_ssh() {
            Place::Ssh
        } else if self.var("WSL_DISTRO_NAME").is_some() || self.kernel_is_microsofts() {
            Place::Wsl
        } else if self.contained() {
            Place::Container
        } else if self.mac {
            Place::Mac
        } else if self.var("TERM").is_some_and(|t| t == "linux") {
            Place::Console
        } else {
            Place::Here
        }
    }

    /// tmux outlives the connection it was started over, and knows who is looking at it now.
    fn over_ssh(&self) -> bool {
        if self.var("TMUX").is_some()
            && let Some(said) = self.ask("tmux", &["show-environment", "SSH_CONNECTION"])
        {
            return said.starts_with("SSH_CONNECTION=");
        }
        ["SSH_CONNECTION", "SSH_CLIENT", "SSH_TTY"]
            .iter()
            .any(|v| self.var(v).is_some())
    }

    fn kernel_is_microsofts(&self) -> bool {
        std::fs::read_to_string(self.root.join("proc/sys/kernel/osrelease"))
            .is_ok_and(|release| release.to_lowercase().contains("microsoft"))
    }

    fn contained(&self) -> bool {
        let told = ["container", "REMOTE_CONTAINERS", "CODESPACES"];
        let left = [".dockerenv", "run/.containerenv"];
        told.iter().any(|v| self.var(v).is_some())
            || left.iter().any(|f| self.root.join(f).exists())
    }

    /// `None`: it does not say, or it is one Theseus knows nothing about.
    pub fn terminal(&self) -> Option<&'static Terminal> {
        let inside = self.var("TMUX").and_then(|_| {
            let name = self.ask("tmux", &["display-message", "-p", "#{client_termname}"])?;
            by_term(name.trim())
        });
        let is = |name: &str, value: &str| self.var(name).is_some_and(|v| v == value);
        let term = self.var("TERM").and_then(|t| by_term(t.to_str()?));
        inside.or(term).or_else(|| self.started_by()).or_else(|| {
            [
                (is("TERM_PROGRAM", "ghostty"), &GHOSTTY),
                (is("TERM_PROGRAM", "WezTerm"), &WEZTERM),
                (is("TERM_PROGRAM", "iTerm.app"), &ITERM),
                (is("TERM_PROGRAM", "Apple_Terminal"), &APPLE),
                (self.var("WT_SESSION").is_some(), &WINDOWS),
                (self.var("KONSOLE_VERSION").is_some(), &KONSOLE),
                (self.var("GNOME_TERMINAL_SCREEN").is_some(), &GNOME),
                (self.var("ALACRITTY_WINDOW_ID").is_some(), &ALACRITTY),
                (self.var("KITTY_WINDOW_ID").is_some(), &KITTY),
                (self.var("GHOSTTY_RESOURCES_DIR").is_some(), &GHOSTTY),
            ]
            .into_iter()
            .find_map(|(it, terminal)| it.then_some(terminal))
        })
    }

    /// The terminal this runs in, by the programs that started it, nearest first. foot leaves no
    /// other sign once its settings give `TERM` another name, as many do.
    fn started_by(&self) -> Option<&'static Terminal> {
        let stat = |pid: &str| {
            let text = std::fs::read_to_string(self.root.join("proc").join(pid).join("stat"));
            let text = text.ok()?;
            // the name stands in brackets and may hold any sign
            let (name, rest) = text.split_once('(')?.1.rsplit_once(')')?;
            let parent = rest.split_whitespace().nth(1)?;
            Some((name.to_owned(), parent.to_owned()))
        };
        let mut pid = match self.var("TMUX") {
            // tmux was started by whatever came first; who looks at it now is another program
            Some(_) => {
                let client = self.ask("tmux", &["display-message", "-p", "#{client_pid}"])?;
                client.trim().to_owned()
            }
            None => "self".to_owned(),
        };
        // far more than there ever are, in case they change while they are read
        for _ in 0..64 {
            let (name, parent) = stat(&pid)?;
            let found = match name.as_str() {
                "foot" => Some(&FOOT),
                "kitty" => Some(&KITTY),
                "ghostty" => Some(&GHOSTTY),
                "alacritty" => Some(&ALACRITTY),
                "wezterm-gui" => Some(&WEZTERM),
                "konsole" => Some(&KONSOLE),
                _ => None,
            };
            if found.is_some() {
                return found;
            }
            pid = parent;
        }
        None
    }

    /// The person's own font folder.
    pub fn folder(&self) -> Option<PathBuf> {
        if self.mac {
            return Some(self.path("HOME")?.join("Library/Fonts"));
        }
        let data = self.path("XDG_DATA_HOME");
        let data = data.or_else(|| Some(self.path("HOME")?.join(".local/share")))?;
        Some(data.join("fonts/theseus"))
    }

    /// Where the person's settings are.
    pub(super) fn config(&self) -> Option<PathBuf> {
        let set = self.path("XDG_CONFIG_HOME");
        set.or_else(|| Some(self.path("HOME")?.join(".config")))
    }

    /// The person reads Korean, as far as the language they set tells.
    pub fn speaks_korean(&self) -> bool {
        let set = ["LC_ALL", "LC_CTYPE", "LANG"]
            .iter()
            .find_map(|v| self.var(v));
        let ko = |v: &OsString| v.to_str().is_some_and(|v| v.starts_with("ko"));
        set.is_some_and(ko) || self.var("LANGUAGE").is_some_and(ko)
    }

    /// Where it is noted what was done about fonts, when, by whom and from where.
    pub(super) fn record(&self) -> Option<PathBuf> {
        let home = crate::ship::home_of(|name| self.var(name).map(PathBuf::from))?;
        Some(home.join("fonts.jsonl"))
    }

    #[cfg(test)]
    pub(crate) fn record_there(&self) -> bool {
        self.record().is_some_and(|r| r.exists())
    }

    /// `path` as a person writes it.
    pub(super) fn shown(&self, path: &Path) -> String {
        let home = self.path("HOME");
        match home.and_then(|home| path.strip_prefix(home).ok().map(Path::to_owned)) {
            Some(rest) => format!("~/{}", rest.display()),
            None => path.display().to_string(),
        }
    }
}

fn by_term(term: &str) -> Option<&'static Terminal> {
    match term {
        "xterm-ghostty" => Some(&GHOSTTY),
        "xterm-kitty" => Some(&KITTY),
        "alacritty" | "alacritty-direct" => Some(&ALACRITTY),
        "wezterm" => Some(&WEZTERM),
        t if t == "foot" || t.starts_with("foot-") => Some(&FOOT),
        _ => None,
    }
}
