//! The packages that hold the programs of the bundled tools, and how
//! Tumult installs them.
//!
//! `packages.csv`, built into the binary, is the one table: a program and
//! the package that holds it, for each package manager. Nothing else names
//! a package. A plugin of an admin folder, an experiment, a call or a file
//! can not add a row, so no package, source or option comes from one.
//!
//! [`System::install`] starts the package manager of the system, found at
//! a fixed path and never on the `PATH` of the caller. See
//! `docs/security/install-programs.md`.

use std::sync::OnceLock;

mod install;
mod system;

pub use install::{Broken, InstallError, Installed, Limits, Stop};
pub use system::System;
#[cfg(feature = "test-programs")]
pub use system::TEST_SYSTEM_ROOT;

const TABLE: &str = include_str!("../../packages.csv");

/// A package manager that Tumult knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Manager {
    Apt,
    Apk,
    Dnf,
    Pacman,
    Brew,
}

impl Manager {
    /// Every manager, in the order of the columns of the table.
    pub const ALL: [Self; 5] = [Self::Apt, Self::Apk, Self::Dnf, Self::Pacman, Self::Brew];

    /// Its name in the table, the messages and the journal.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Apt => "apt",
            Self::Apk => "apk",
            Self::Dnf => "dnf",
            Self::Pacman => "pacman",
            Self::Brew => "brew",
        }
    }

    /// The manager of a system whose `/etc/os-release` holds `text`.
    #[must_use]
    pub fn of_os_release(text: &str) -> Option<Self> {
        let value = |key: &str| {
            text.lines()
                .find_map(|line| line.trim().strip_prefix(key)?.strip_prefix('='))
                .unwrap_or_default()
                .trim_matches(['"', '\''])
        };
        value("ID")
            .split_whitespace()
            .chain(value("ID_LIKE").split_whitespace())
            .find_map(|family| match family {
                "debian" | "ubuntu" => Some(Self::Apt),
                "alpine" => Some(Self::Apk),
                "fedora" | "rhel" | "centos" => Some(Self::Dnf),
                "arch" => Some(Self::Pacman),
                "macos" => Some(Self::Brew),
                _ => None,
            })
    }

    /// The commands that install `packages`, each with the name of its
    /// program first. No option adds a source, skips a check of a signature
    /// or removes a package, and the names come after `--`. A package that
    /// is only recommended is left out: the one of the Docker client
    /// recommends the Docker daemon.
    ///
    /// # Panics
    ///
    /// Panics when a name is not the plain name of a package. The table
    /// holds none, which a test pins.
    #[must_use]
    pub fn commands(self, packages: &[&'static str]) -> Vec<Vec<&'static str>> {
        assert!(
            packages.iter().all(|name| is_a_package_name(name)),
            "a package name that is not plain"
        );
        let mut commands: Vec<Vec<&'static str>> = match self {
            Self::Apt => vec![
                vec!["apt-get", "update"],
                vec![
                    "apt-get",
                    "install",
                    "--yes",
                    "--no-remove",
                    "--no-install-recommends",
                    "--",
                ],
            ],
            Self::Apk => vec![vec!["apk", "add", "--no-cache", "--"]],
            // No `--`: dnf 5 refuses it. The assert above keeps an option out.
            Self::Dnf => vec![vec![
                "dnf",
                "install",
                "--assumeyes",
                "--setopt=install_weak_deps=False",
            ]],
            Self::Pacman => vec![vec!["pacman", "-S", "--needed", "--noconfirm", "--"]],
            Self::Brew => vec![vec!["brew", "install", "--formula", "--"]],
        };
        if let Some(install) = commands.last_mut() {
            install.extend(packages);
        }
        commands
    }

    /// The commands of [`Self::commands`] as a person types them.
    #[must_use]
    pub fn commands_in_words(self, packages: &[&'static str]) -> String {
        let commands: Vec<String> = self
            .commands(packages)
            .iter()
            .map(|command| command.join(" "))
            .collect();
        commands.join(" && ")
    }

    /// The command that prints the version of the installed `package`.
    fn version_command(self, package: &'static str) -> Vec<&'static str> {
        match self {
            Self::Apt => vec![
                "dpkg-query",
                "--show",
                "--showformat=${db:Status-Status} ${Version}\\n",
                "--",
                package,
            ],
            Self::Apk => vec!["apk", "info", "--installed", "--verbose", "--", package],
            // The package may only provide the name, as valkey does redis.
            Self::Dnf => vec![
                "rpm",
                "--query",
                "--queryformat=%{VERSION}-%{RELEASE}\\n",
                "--whatprovides",
                "--",
                package,
            ],
            Self::Pacman => vec!["pacman", "-Q", "--", package],
            Self::Brew => vec!["brew", "list", "--versions", "--", package],
        }
    }

    /// The version in `output`, what [`Self::version_command`] printed for
    /// `package`: the first line, without the name of the package.
    fn version_in(self, package: &str, output: &str) -> Option<String> {
        let line = output
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())?;
        // What dpkg still knows of a package that is gone.
        if line.starts_with("not-installed") || line.starts_with("config-files") {
            return None;
        }
        let version = match self {
            // The state comes first: `installed`, or `half-configured`.
            Self::Apt => line.split_once(' ')?.1,
            _ => line
                .strip_prefix(package)
                .map_or(line, |rest| rest.trim_start_matches(['-', ' '])),
        };
        let version: String = version
            .chars()
            .take_while(char::is_ascii_graphic)
            .take(100)
            .collect();
        (!version.is_empty()).then_some(version)
    }
}

/// Whether `name` is the plain name of a package: it starts with a small
/// letter or a digit, holds no other sign than `.`, `_`, `@`, `+` and `-`,
/// and does not end with `+` or `-`, which `apt-get` reads as an order to
/// install or to remove.
fn is_a_package_name(name: &str) -> bool {
    let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
    name.starts_with(plain)
        && name
            .chars()
            .all(|c| plain(c) || matches!(c, '.' | '_' | '@' | '+' | '-'))
        && !name.ends_with(['+', '-'])
}

/// One row of the table: a program and the packages that hold it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// The program, by its name alone.
    pub program: &'static str,
    /// The package of each manager, in the order of [`Manager::ALL`].
    packages: [Option<&'static str>; 5],
    /// Where the program is when a manager has no package with it.
    pub elsewhere: &'static str,
}

impl Row {
    /// The package that holds the program for `manager`.
    #[must_use]
    pub fn package(&self, manager: Manager) -> Option<&'static str> {
        self.packages[manager as usize]
    }

    /// The row of one line of the table.
    fn of_line(line: &'static str) -> Self {
        let mut fields = line.splitn(7, ',');
        let mut next = || fields.next().unwrap_or_default();
        let program = next();
        let packages =
            std::array::from_fn(|_| Some(next()).filter(|name: &&'static str| !name.is_empty()));
        Self {
            program,
            packages,
            elsewhere: next(),
        }
    }
}

/// The rows of the table, in the order of the programs.
#[must_use]
pub fn rows() -> &'static [Row] {
    static ROWS: OnceLock<Vec<Row>> = OnceLock::new();
    ROWS.get_or_init(|| TABLE.lines().skip(1).map(Row::of_line).collect())
}

/// The row of `program`.
#[must_use]
pub fn row(program: &str) -> Option<&'static Row> {
    rows().iter().find(|row| row.program == program)
}

/// The package of `manager` that gives the entry `entry` of a list of
/// programs, such as `psql` or `docker|podman`: that of the first
/// alternative that has one.
#[must_use]
pub fn package_of_entry(entry: &str, manager: Manager) -> Option<&'static str> {
    entry
        .split('|')
        .find_map(|program| row(program)?.package(manager))
}

/// Where to get the program of `entry` that no package of the manager
/// holds: the first alternative that says so.
#[must_use]
pub fn elsewhere(entry: &str) -> Option<&'static str> {
    entry
        .split('|')
        .filter_map(row)
        .map(|row| row.elsewhere)
        .find(|text| !text.is_empty())
}

#[cfg(test)]
mod tests;
