//! Which files a k6 script names. k6 runs from a private copy of the folder
//! of its script, and a script may name files of that folder only: a path
//! of the host, or one that climbs out of the folder, is refused before
//! the run.
//!
//! This reads the calls as they are written: `import`, `export … from`,
//! `require()` and `open()` with a text. A path that a value makes can not
//! be read here, so it is refused too. The check finds mistakes and is no
//! wall: a script that hides a call behind another name is not found out.
//! Only an admin of the host can write one, and the admin who lists the
//! folder trusts its scripts.

/// Refuse the file `path` of a folder of load scripts, whose text is
/// `bytes`, when its name is one of a script and it names a file outside
/// the folder.
///
/// # Errors
///
/// Returns why, in words with no path.
pub(crate) fn check(path: &str, bytes: &[u8]) -> Result<(), String> {
    let name = path.rsplit('/').next().unwrap_or(path);
    let extension = name.rsplit_once('.').map(|(_, extension)| extension);
    if !matches!(extension, Some("js" | "mjs" | "cjs" | "ts")) {
        return Ok(());
    }
    check_script(path, bytes)
}

/// [`check`] of a file that is a script, whatever its name.
///
/// # Errors
///
/// As [`check`].
pub(crate) fn check_script(path: &str, bytes: &[u8]) -> Result<(), String> {
    let folders = path.matches('/').count();
    let text = String::from_utf8_lossy(bytes);
    tokens(&text)
        .iter()
        .try_for_each(|part| check_tokens(part, folders))
}

fn check_tokens(tokens: &[Token], folders: usize) -> Result<(), String> {
    for (at, token) in tokens.iter().enumerate() {
        let Token::Word(word) = token else { continue };
        let rest = &tokens[at + 1..];
        if let ("from" | "import", [Token::Text(named), ..]) = (word.as_str(), rest) {
            inside(named.as_deref(), folders)?;
            continue;
        }
        if !matches!(word.as_str(), "import" | "require" | "open") || is_own(&tokens[..at]) {
            continue;
        }
        if let Some(arguments) = arguments_of_a_call(rest) {
            check_call(arguments, folders)?;
        }
    }
    Ok(())
}

/// Whether a name after `before` is not the one of k6: a method, as in
/// `file.open(…)`, or code of the script, as in `function open(…)`. The
/// global `globalThis.open(…)` is the one of k6.
fn is_own(before: &[Token]) -> bool {
    match before {
        [.., global, Token::Mark('.')] if global.is("globalThis") => false,
        [.., global, Token::Mark('?'), Token::Mark('.')] if global.is("globalThis") => false,
        [.., last] => last.is(".") || last.is("function"),
        [] => false,
    }
}

/// What follows the `(` of a call, also of `open?.(…)`; `None` when `after`
/// a name is no call.
fn arguments_of_a_call(after: &[Token]) -> Option<&[Token]> {
    match after {
        [Token::Mark('('), rest @ ..]
        | [Token::Mark('?'), Token::Mark('.'), Token::Mark('('), rest @ ..] => Some(rest),
        _ => None,
    }
}

/// Refuse a call with the arguments `arguments` whose first one names a
/// file outside the folder, or is made from a value.
fn check_call(arguments: &[Token], folders: usize) -> Result<(), String> {
    let (named, rest) = match arguments {
        [Token::Mark(')'), ..] => return Ok(()),
        [Token::Text(named), rest @ ..] => (named, rest),
        _ if defines_a_method(arguments) => return Ok(()),
        _ => match path_of_the_module(arguments) {
            Some(path) => path,
            None => return inside(None, folders),
        },
    };
    match rest {
        [Token::Mark(')' | ','), ..] => inside(named.as_deref(), folders),
        _ => inside(None, folders),
    }
}

/// The path in `import.meta.resolve('./users.csv')`, which k6 reads from the
/// module, and what follows it.
fn path_of_the_module(arguments: &[Token]) -> Option<(&Option<String>, &[Token])> {
    let mut rest = arguments;
    for part in ["import", ".", "meta", ".", "resolve", "("] {
        let [first, after @ ..] = rest else {
            return None;
        };
        if !first.is(part) {
            return None;
        }
        rest = after;
    }
    let [Token::Text(named), Token::Mark(')'), after @ ..] = rest else {
        return None;
    };
    Some((named, after))
}

/// Whether `arguments` are the parameters of a method of a class or an
/// object, `open(url) { … }`: a body follows their closing bracket.
fn defines_a_method(arguments: &[Token]) -> bool {
    let mut open = 1_usize;
    for (at, token) in arguments.iter().enumerate() {
        match token {
            Token::Mark('(') => open += 1,
            Token::Mark(')') => open -= 1,
            _ => {}
        }
        if open == 0 {
            return arguments.get(at + 1) == Some(&Token::Mark('{'));
        }
    }
    false
}

/// Refuse the path `named` of a file `folders` folders deep in the tree,
/// when it is outside the tree, or `None`, a path a value makes.
fn inside(named: Option<&str>, folders: usize) -> Result<(), String> {
    let Some(named) = named else {
        return Err(
            "a script in it makes the path of a file from a value, so the files it reads are \
             not known; write each path as a text"
                .into(),
        );
    };
    let outside = || {
        "a script in it names a file outside the folder; keep each file it imports or opens in \
         the folder"
            .to_string()
    };
    let lower = named.trim_start().to_ascii_lowercase();
    if lower.starts_with('/') || lower.starts_with('\\') || lower.starts_with("file:") {
        return Err(outside());
    }
    // A module of k6 or of the web names no file.
    if lower.starts_with("https://") || lower.starts_with("http://") {
        return Ok(());
    }
    let mut depth = folders;
    for part in named.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => depth = depth.checked_sub(1).ok_or_else(outside)?,
            _ => depth += 1,
        }
    }
    Ok(())
}

/// A part of a script, as far as this module needs it.
#[derive(Debug, PartialEq, Eq)]
enum Token {
    Word(String),
    /// A text; `None` for a template with a value in it, and for a text
    /// with an escape, which may hide a path.
    Text(Option<String>),
    Mark(char),
}

impl Token {
    /// Whether this is the word or the mark `part`.
    fn is(&self, part: &str) -> bool {
        match self {
            Self::Word(word) => word == part,
            Self::Mark(mark) => part.chars().eq([*mark]),
            Self::Text(_) => false,
        }
    }
}

type Rest<'a> = std::iter::Peekable<std::str::Chars<'a>>;

/// The parts of the script `text`, without its comments and its regular
/// expressions: first the script, then the code in each of its templates.
fn tokens(text: &str) -> Vec<Vec<Token>> {
    let mut in_templates = Vec::new();
    let script = tokens_until(&mut text.chars().peekable(), None, &mut in_templates);
    in_templates.insert(0, script);
    in_templates
}

/// The parts up to the mark `end` that no bracket of the code opened, or up
/// to the end of the text. The code of a template goes to `in_templates`.
fn tokens_until(
    rest: &mut Rest<'_>,
    end: Option<char>,
    in_templates: &mut Vec<Vec<Token>>,
) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut open = 0_usize;
    while let Some(c) = rest.next() {
        match c {
            c if c.is_whitespace() => {}
            '/' if rest.peek() == Some(&'/') => while rest.next_if(|c| *c != '\n').is_some() {},
            '/' if rest.peek() == Some(&'*') => {
                rest.next();
                let mut last = ' ';
                for c in rest.by_ref() {
                    if last == '*' && c == '/' {
                        break;
                    }
                    last = c;
                }
            }
            '/' if starts_an_expression(tokens.last()) => skip_expression(rest),
            '"' | '\'' | '`' => {
                let text = text_until(rest, c, in_templates);
                tokens.push(Token::Text(text));
            }
            c if is_of_a_word(c) => {
                let mut word = c.to_string();
                while let Some(c) = rest.next_if(|c| is_of_a_word(*c)) {
                    word.push(c);
                }
                tokens.push(Token::Word(word));
            }
            c if open == 0 && end == Some(c) => break,
            c => {
                match c {
                    '{' => open += 1,
                    '}' => open = open.saturating_sub(1),
                    _ => {}
                }
                tokens.push(Token::Mark(c));
            }
        }
    }
    tokens
}

fn is_of_a_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

/// Whether a `/` after `before` starts a regular expression: after a value
/// it divides.
fn starts_an_expression(before: Option<&Token>) -> bool {
    match before {
        None => true,
        Some(Token::Mark(mark)) => !matches!(mark, ')' | ']' | '}'),
        Some(Token::Word(word)) => matches!(word.as_str(), "return" | "typeof" | "case" | "in"),
        Some(Token::Text(_)) => false,
    }
}

/// Skip a regular expression after its first `/`: it ends at the next `/`
/// that is not escaped and not in a class, or with the line.
fn skip_expression(rest: &mut Rest<'_>) {
    let mut class = false;
    while let Some(c) = rest.next_if(|c| *c != '\n') {
        match c {
            '\\' => {
                rest.next();
            }
            '[' => class = true,
            ']' => class = false,
            '/' if !class => return,
            _ => {}
        }
    }
}

/// The text up to the closing `quote`. The code in a template is read as
/// code of its own.
fn text_until(
    rest: &mut Rest<'_>,
    quote: char,
    in_templates: &mut Vec<Vec<Token>>,
) -> Option<String> {
    let mut text = Some(String::new());
    while let Some(c) = rest.next() {
        if c == quote {
            return text;
        }
        if c == '\\' {
            rest.next();
            text = None;
            continue;
        }
        if quote == '`' && c == '$' && rest.next_if_eq(&'{').is_some() {
            text = None;
            let code = tokens_until(rest, Some('}'), in_templates);
            in_templates.push(code);
            continue;
        }
        if let Some(text) = &mut text {
            text.push(c);
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at_the_top(script: &str) -> Result<(), String> {
        check("load.js", script.as_bytes())
    }

    #[test]
    fn a_script_names_modules_of_k6_and_files_of_its_folder() {
        for fine in [
            "import http from 'k6/http';",
            "import { check } from \"k6\";\nimport './lib/x.js';",
            "import x from 'https://jslib.k6.io/k6-utils/1.4.0/index.js';",
            "import 'http://a/../../../x.js'; import 'https://a/../../../x.js';",
            "class Login { async open(url) { await this.page.goto(url); } }",
            "const page = { open(url, wait = f(1)) { return url; } };",
            "const data = open(import.meta.resolve('./users.csv'));",
            "const data = open?.('./users.csv'); globalThis.open('./users.csv');",
            "const x = `${open('./a.csv')} ${`${open('./b.csv')}`}`;",
            "const data = open('./data/../data/users.csv', 'b');",
            "const x = require(`./x.js`); const m = await import('./m.js');",
            "export { a } from './a.js';",
            // Not the call of k6.
            "file.open(name); file?.open(name); function open(name) {} http.request.require(x); open();",
            // A comment, a text and an expression name nothing.
            "// import '/etc/a'\n/* open('/etc/b') **/ const s = \"open('/etc/c')\";",
            "const r = /['\"/]open(/; const h = a / b; import './x.js';",
            "const r = s.replace(/[/']/g, ''); import './x.js';",
        ] {
            assert_eq!(at_the_top(fine), Ok(()), "{fine}");
        }
    }

    #[test]
    fn a_path_of_the_host_or_out_of_the_folder_is_refused() {
        for outside in [
            "import '/etc/a.js';",
            "import x from \"file:///etc/a.js\";",
            "export * from '../a.js';",
            "const x = open('/etc/passwd');",
            "const x = open('./a/../../b');",
            "const x = require('..\\\\b');",
            "const r = a / b; open('/etc/passwd'); const s = c / d;",
            "/* a */ open('FILE:///etc/passwd');",
            "const x = open(import.meta.resolve('/etc/passwd'), 'b');",
            "const x = open?.('/etc/passwd');",
            "const x = globalThis.open('/etc/passwd');",
            "const x = globalThis?.open('/etc/passwd');",
            "const x = `${open('/etc/passwd')}`;",
            "const x = `a ${ { b: `${open('/etc/passwd')}` } } c`;",
        ] {
            let refused = at_the_top(outside).unwrap_err();
            assert!(!refused.contains("etc"), "{refused}");
        }
        let refused = at_the_top("open('../x')").unwrap_err();
        assert!(refused.contains("outside the folder"), "{refused}");
    }

    #[test]
    fn a_path_a_value_makes_is_refused() {
        for made in [
            "open(name)",
            "open(name) + { a: 1 }",
            "open(import.meta.resolve(name))",
            "open(import.meta.resolve('./a') + name)",
            "`${open(name)}`",
            "open(`./${name}.csv`)",
            "open('./a' + name)",
            "require(__ENV.LIB)",
            "import('./' + x)",
            "open('\\x2fetc')",
        ] {
            let refused = at_the_top(made).unwrap_err();
            assert!(refused.contains("write each path as a text"), "{made}");
        }
    }

    #[test]
    fn a_module_may_climb_as_far_as_the_top_of_the_folder() {
        let climbs = b"import '../../a.js'";
        assert_eq!(check("one/two/x.js", climbs), Ok(()));
        assert!(check("one/x.js", climbs).is_err());
        for kind in ["x.ts", "x.mjs", "x.cjs"] {
            assert!(check(kind, climbs).is_err(), "{kind}");
        }
        assert_eq!(check("notes.md", climbs), Ok(()), "no script by its name");
        assert!(check_script("notes.md", climbs).is_err());
        assert_eq!(check("js", climbs), Ok(()));
    }

    #[test]
    fn a_comment_and_an_expression_are_no_part_of_a_script_and_a_division_is() {
        let of = |script: &str| -> String {
            let shown = |token: &Token| match token {
                Token::Word(word) => word.clone(),
                Token::Text(text) => format!("<{}>", text.as_deref().unwrap_or("?")),
                Token::Mark(mark) => mark.to_string(),
            };
            let parts: Vec<String> = tokens(script).iter().flatten().map(shown).collect();
            parts.join(" ")
        };
        for (script, parts) in [
            ("a // b\nc", "a c"),
            ("a /* b / * c **/ d", "a d"),
            ("a_b $c d1", "a_b $c d1"),
            ("/a'b/ c", "c"),
            ("x = /a'b/ ; c", "x = ; c"),
            ("return /a'b/ ; c", "return ; c"),
            ("/a\\/'b/ ; c", "; c"),
            ("/[/']/ ; c", "; c"),
            ("/[a]'/ ; c", "; c"),
            ("(/a\nb/ c", "( b / c"),
            ("a / b", "a / b"),
            ("(a) / b", "( a ) / b"),
            ("'a' / b", "<a> / b"),
            ("'a$b' `c$d` `e{f`", "<a$b> <c$d> <e{f>"),
            ("'${a}' `${a}` 'b\\'c'", "<${a}> <?> <?> a"),
            ("`a${ {b: `c${d}`} }e` f", "<?> f d { b : <?> }"),
        ] {
            assert_eq!(of(script), parts, "{script}");
        }
    }
}
