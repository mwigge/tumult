//! Reads a POSIX shell script and finds the programs, the images and the
//! shell code in it that a `TUMULT_*` value names. It runs nothing.
//!
//! It follows a value through the variables of the script, and not through
//! the order of its lines: one way to a program is enough for a finding.

use std::collections::{BTreeMap, BTreeSet};

/// One word of a command, with its quotes removed.
#[derive(Debug, Clone, Default)]
struct Word {
    /// The text, with `$NAME` for each value in it.
    text: String,
    /// The variables whose values are in the word.
    names: BTreeSet<String>,
}

/// The variable that stands for the arguments of the script and of each of
/// its functions.
const ARGUMENTS: &str = "@";

/// Words before a command that are not a part of it.
const KEYWORDS: [&str; 9] = [
    "if", "then", "else", "elif", "do", "while", "until", "!", "time",
];

/// Programs that run the rest of their words, with the number of words
/// between their options and the program.
const WRAPPERS: [(&str, usize); 9] = [
    ("command", 0),
    ("env", 0),
    ("exec", 0),
    ("faketime", 1),
    ("nohup", 0),
    ("setsid", 0),
    ("sudo", 0),
    ("timeout", 1),
    ("xargs", 0),
];

/// Shells, whose word after `-c` is a script.
const SHELLS: [&str; 5] = ["sh", "bash", "dash", "ash", "ksh"];

/// Variables that decide which program or library a command loads.
const LOADERS: [&str; 3] = ["PATH", "LD_PRELOAD", "LD_LIBRARY_PATH"];

/// Options of `docker run` and `docker exec` that take no value.
const FLAGS: [&str; 7] = [
    "--rm",
    "--privileged",
    "-d",
    "-i",
    "-t",
    "-it",
    "--interactive",
];

/// The `TUMULT_*` variables that name what `script` starts. A value that the
/// script gave to `validate_enum` is one of a few fixed words, so it counts
/// as none.
pub fn started_by(script: &str) -> BTreeSet<String> {
    let mut reader = Reader::new(script);
    reader.commands_until(None);
    let values = values(&reader.commands, &reader.functions);
    let fixed = checked_against_a_list(&reader.commands);
    reader
        .commands
        .iter()
        .flat_map(|command| started_words(command))
        .flat_map(|word| sources(&word.names, &values))
        .filter(|name| name.starts_with("TUMULT_") && !fixed.contains(name))
        .collect()
}

struct Reader {
    text: Vec<char>,
    at: usize,
    commands: Vec<Vec<Word>>,
    functions: BTreeSet<String>,
    /// The end words of the here-documents that start on the next line.
    here: Vec<String>,
}

impl Reader {
    fn new(script: &str) -> Self {
        Self {
            text: script.chars().collect(),
            at: 0,
            commands: Vec::new(),
            functions: BTreeSet::new(),
            here: Vec::new(),
        }
    }

    fn peek(&self) -> Option<char> {
        self.text.get(self.at).copied()
    }

    fn next_is(&self, text: &str) -> bool {
        text.chars()
            .enumerate()
            .all(|(i, c)| self.text.get(self.at + i) == Some(&c))
    }

    /// Read commands up to `end`, or to the end of the text.
    fn commands_until(&mut self, end: Option<char>) {
        let mut command: Vec<Word> = Vec::new();
        let mut open = 0;
        while let Some(c) = self.peek() {
            if Some(c) == end && open == 0 {
                self.at += 1;
                break;
            }
            match c {
                ' ' | '\t' => self.at += 1,
                '\\' if self.next_is("\\\n") => self.at += 2,
                '#' => self.skip_to_line_end(),
                '(' if command.len() == 1 && self.next_is("()") => {
                    self.at += 2;
                    self.functions.insert(command[0].text.clone());
                    command.clear();
                }
                '\n' | ';' | '&' | '|' | '(' | ')' => {
                    self.at += 1;
                    open += i32::from(c == '(') - i32::from(c == ')' && open > 0);
                    self.commands.push(std::mem::take(&mut command));
                    if c == '\n' {
                        self.skip_here_documents();
                    }
                }
                '<' | '>' => self.redirection(&mut command),
                _ => {
                    let word = self.word();
                    command.push(word);
                }
            }
        }
        self.commands.push(command);
    }

    fn skip_to_line_end(&mut self) {
        while self.peek().is_some_and(|c| c != '\n') {
            self.at += 1;
        }
    }

    /// Skip a redirection, with the number before it and the file after it.
    fn redirection(&mut self, command: &mut Vec<Word>) {
        let touches = self.at > 0 && self.text[self.at - 1].is_ascii_digit();
        let number = command
            .last()
            .is_some_and(|word| word.text.chars().all(|c| c.is_ascii_digit()));
        if touches && number {
            command.pop();
        }
        let here = self.next_is("<<");
        while self.peek().is_some_and(|c| "<>&-".contains(c)) {
            self.at += 1;
        }
        while self.peek() == Some(' ') {
            self.at += 1;
        }
        let file = self.word();
        if here {
            self.here.push(file.text);
        }
    }

    fn skip_here_documents(&mut self) {
        for end in std::mem::take(&mut self.here) {
            while self.peek().is_some() {
                let start = self.at;
                self.skip_to_line_end();
                let line: String = self.text[start..self.at].iter().collect();
                self.at += 1;
                if line.trim_start_matches('\t') == end {
                    break;
                }
            }
        }
    }

    fn word(&mut self) -> Word {
        let mut word = Word::default();
        while let Some(c) = self.peek() {
            if " \t\n;&|()<>".contains(c) {
                break;
            }
            self.part(&mut word, false);
        }
        word
    }

    /// Read one character, one quoted text or one `$...` into `word`.
    fn part(&mut self, word: &mut Word, quoted: bool) {
        let Some(c) = self.peek() else { return };
        self.at += 1;
        match c {
            '\'' if !quoted => {
                while let Some(c) = self.peek() {
                    self.at += 1;
                    if c == '\'' {
                        break;
                    }
                    word.text.push(c);
                }
            }
            '"' => {
                while self.peek().is_some_and(|c| c != '"') {
                    self.part(word, true);
                }
                self.at += 1;
            }
            '\\' => {
                word.text.extend(self.peek().filter(|c| *c != '\n'));
                self.at += 1;
            }
            '`' => self.output_of_commands('`', word),
            '$' => self.value(word),
            _ => word.text.push(c),
        }
    }

    /// Read what follows a `$`.
    fn value(&mut self, word: &mut Word) {
        if self.next_is("((") {
            while self.peek().is_some() && !self.next_is("))") {
                self.at += 1;
            }
            self.at += 2;
            return;
        }
        match self.peek() {
            Some('(') => {
                self.at += 1;
                self.output_of_commands(')', word);
            }
            Some('{') => {
                self.at += 1;
                self.variable(word);
                // The default of the variable, which can hold more values.
                while self.peek().is_some_and(|c| c != '}') {
                    let mut rest = Word::default();
                    self.part(&mut rest, true);
                    word.names.extend(rest.names);
                }
                self.at += 1;
            }
            _ => self.variable(word),
        }
    }

    /// Read the name of a variable.
    fn variable(&mut self, word: &mut Word) {
        let start = self.at;
        while self
            .peek()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            self.at += 1;
        }
        let mut name: String = self.text[start..self.at].iter().collect();
        if name.is_empty() {
            name.extend(self.peek());
            self.at += 1;
        }
        // $0 names the script. $1, $2, $@ and $* are its arguments.
        if name == "*" || (name != "0" && name.parse::<u8>().is_ok()) {
            name = ARGUMENTS.to_string();
        }
        word.text.push('$');
        word.text.push_str(&name);
        word.names.insert(name);
    }

    /// Read the commands of a `$(...)`. What they print can hold each value
    /// that they are given.
    fn output_of_commands(&mut self, end: char, word: &mut Word) {
        let first = self.commands.len();
        self.commands_until(Some(end));
        for inner in self.commands[first..].iter().flatten() {
            word.names.extend(inner.names.iter().cloned());
        }
        word.text.push_str("$()");
    }
}

/// `NAME` of a word `NAME=value`.
fn assigned(word: &Word) -> Option<&str> {
    let (name, _) = word.text.split_once('=')?;
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '_';
    (!name.is_empty() && name.chars().all(plain)).then_some(name)
}

/// The words of a command without the keywords before it.
fn without_keywords(command: &[Word]) -> &[Word] {
    let skip = command
        .iter()
        .take_while(|word| KEYWORDS.contains(&word.text.as_str()) || word.text == "{")
        .count();
    &command[skip..]
}

/// The variables of which each variable of the script gets its value.
fn values(
    commands: &[Vec<Word>],
    functions: &BTreeSet<String>,
) -> BTreeMap<String, BTreeSet<String>> {
    let mut values: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for command in commands {
        let words = without_keywords(command);
        for word in words {
            if let Some(name) = assigned(word) {
                let from = values.entry(name.to_string()).or_default();
                from.extend(word.names.iter().cloned());
            }
        }
        let Some((first, rest)) = words.split_first() else {
            continue;
        };
        let to = match first.text.as_str() {
            "set" => ARGUMENTS,
            "for" if rest.len() > 1 => rest[0].text.as_str(),
            name if functions.contains(name) => ARGUMENTS,
            _ => continue,
        };
        let from = values.entry(to.to_string()).or_default();
        from.extend(rest.iter().flat_map(|word| word.names.iter().cloned()));
    }
    values
}

/// The names that were checked against a list of fixed words.
fn checked_against_a_list(commands: &[Vec<Word>]) -> BTreeSet<String> {
    commands
        .iter()
        .map(|command| without_keywords(command))
        .filter(|words| words.len() > 1 && words[0].text == "validate_enum")
        .map(|words| words[1].text.clone())
        .collect()
}

/// `names` and every variable their values come from.
fn sources(
    names: &BTreeSet<String>,
    values: &BTreeMap<String, BTreeSet<String>>,
) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut left: Vec<&String> = names.iter().collect();
    while let Some(name) = left.pop() {
        if found.insert(name.clone()) {
            left.extend(values.get(name).into_iter().flatten());
        }
    }
    found
}

/// The words of `command` that name a program or an image that it starts,
/// or that hold shell code.
fn started_words(command: &[Word]) -> Vec<&Word> {
    let mut words = without_keywords(command);
    let mut started = Vec::new();
    while let Some((first, rest)) = words.split_first() {
        match assigned(first) {
            Some(name) if LOADERS.contains(&name) => started.push(first),
            Some(_) => {}
            None => break,
        }
        words = rest;
    }
    let Some((program, rest)) = words.split_first() else {
        return started;
    };
    started.push(program);
    let name = program.text.rsplit('/').next().unwrap_or_default();
    if matches!(name, "eval" | "." | "source") {
        started.extend(rest);
    }
    if name == "export" {
        let loads = |word: &&Word| assigned(word).is_some_and(|name| LOADERS.contains(&name));
        started.extend(rest.iter().filter(loads));
    }
    if let Some((_, skip)) = WRAPPERS.iter().find(|(wrapper, _)| *wrapper == name) {
        let options = rest.iter().take_while(|w| w.text.starts_with('-')).count();
        started.extend(started_words(
            rest.get(options + skip..).unwrap_or_default(),
        ));
    }
    if SHELLS.contains(&name) {
        started.extend(code_of_a_shell(rest));
    }
    if rest.first().is_some_and(|word| word.text == "run") {
        started.extend(operands(&rest[1..]).first());
    }
    if rest.first().is_some_and(|word| word.text == "exec") {
        // The container comes first, then the program in it.
        started.extend(started_words(
            operands(&rest[1..]).get(1..).unwrap_or_default(),
        ));
    }
    let image_options = rest
        .windows(2)
        .filter(|pair| pair[0].text.starts_with("--") && pair[0].text.ends_with("image"));
    started.extend(image_options.map(|pair| &pair[1]));
    started.extend(rest.iter().filter(|word| {
        word.text.starts_with("--") && word.text.split('=').next().unwrap().ends_with("image")
    }));
    started
}

/// What a shell runs: the text after `-c`, else the script.
fn code_of_a_shell(words: &[Word]) -> Option<&Word> {
    let code = words
        .iter()
        .position(|word| word.text.starts_with('-') && word.text.ends_with('c'));
    match code {
        Some(at) => words.get(at + 1),
        None => words.iter().find(|word| !word.text.starts_with('-')),
    }
}

/// The words of `docker run` or `docker exec` after their options.
fn operands(words: &[Word]) -> &[Word] {
    let mut at = 0;
    while let Some(word) = words.get(at).filter(|word| word.text.starts_with('-')) {
        let alone = FLAGS.contains(&word.text.as_str()) || word.text.contains('=');
        at += if alone { 1 } else { 2 };
    }
    words.get(at..).unwrap_or_default()
}
