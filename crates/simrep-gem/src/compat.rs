//! SIMION's compatibility mode for `;` comments and space-separated numbers.
//! A Lua `--` comment in the file disables both (GEM "New syntax" manual page).

/// End of a quoted or long-bracket string starting at `start`.
fn string_end(text: &str, start: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    if matches!(bytes[start], b'\'' | b'"') {
        let mut pos = start + 1;
        while pos < bytes.len() {
            match bytes[pos] {
                b'\\' => pos += 1,
                c if c == bytes[start] => return Some(pos + 1),
                _ => {}
            }
            pos += 1;
        }
        return Some(bytes.len());
    }
    if bytes[start] != b'[' {
        return None;
    }
    let level = bytes[start + 1..]
        .iter()
        .take_while(|&&c| c == b'=')
        .count();
    let body = start + level + 2;
    if bytes.get(body - 1) != Some(&b'[') {
        return None;
    }
    let close = format!("]{}]", "=".repeat(level));
    let end = text.as_bytes()[body..]
        .windows(close.len())
        .position(|w| w == close.as_bytes());
    Some(end.map_or(bytes.len(), |i| body + i + close.len()))
}

fn line_end(text: &str, start: usize) -> usize {
    text.as_bytes()[start..]
        .iter()
        .position(|&c| c == b'\n')
        .map_or(text.len(), |i| start + i)
}

/// Verbatim Lua that compatibility mode does not touch: strings, `#` lines
/// and `$(...)` substitutions.
fn verbatim_end(text: &str, start: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    if let Some(end) = string_end(text, start) {
        return Some(end);
    }
    if bytes[start] == b'#' {
        let line = bytes[..start].iter().rposition(|&c| c == b'\n');
        let blank = bytes[line.map_or(0, |i| i + 1)..start]
            .iter()
            .all(u8::is_ascii_whitespace);
        return blank.then(|| line_end(text, start));
    }
    if !bytes[start..].starts_with(b"$(") {
        return None;
    }
    let mut depth = 0;
    let mut pos = start + 1;
    while pos < bytes.len() {
        if let Some(end) = string_end(text, pos) {
            pos = end;
            continue;
        }
        match bytes[pos] {
            b'(' => depth += 1,
            b')' => depth -= 1,
            _ => {}
        }
        pos += 1;
        if depth == 0 {
            break;
        }
    }
    Some(pos)
}

/// Whether no Lua comment disables compatibility mode in this file.
pub(crate) fn enabled(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut pos = 0;
    while pos < bytes.len() {
        if let Some(end) = verbatim_end(text, pos) {
            pos = end;
        } else if bytes[pos] == b';' {
            pos = line_end(text, pos);
        } else if bytes[pos..].starts_with(b"--") {
            return false;
        } else {
            pos += 1;
        }
    }
    true
}

#[derive(Clone, Copy, PartialEq)]
enum Last {
    Number,
    /// An identifier, which can end an argument (or name a following call).
    Name,
    Other,
}

#[derive(Clone, Copy, PartialEq)]
enum Scope {
    List,
    /// A `for`/`while` header up to its `do`, or a condition up to `then`.
    Header,
    Block,
    /// The body of a loop or condition that generates list values.
    Values,
    Other,
}

/// Drop `;` comments and make space-separated numeric arguments explicit.
/// `a -5` or `a -b` inside an argument or table list is two values, `a - 5` is
/// one. SIMION splits at '+' only before a digit (`a +b` is a sum).
pub(crate) fn normalize(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut scopes = Vec::new();
    let mut last = Last::Other;
    let mut callable = false;
    // An assignment inside a value-generating loop is an ordinary statement.
    let mut assignment = false;
    let mut pos = 0;
    while pos < bytes.len() {
        let c = bytes[pos];
        let list = match scopes.last() {
            Some(Scope::List) => true,
            Some(Scope::Values) => !assignment,
            _ => false,
        };
        let spaced = pos > 0 && (bytes[pos - 1].is_ascii_whitespace());
        let digit = |i: usize| {
            bytes.get(i).is_some_and(u8::is_ascii_digit)
                || bytes.get(i) == Some(&b'.') && bytes.get(i + 1).is_some_and(u8::is_ascii_digit)
        };
        let signed = matches!(c, b'-' | b'+') && digit(pos + 1);
        let negative = c == b'-'
            && bytes
                .get(pos + 1)
                .is_some_and(|&c| c.is_ascii_alphabetic() || matches!(c, b'_' | b'('));
        let substitution = bytes[pos..].starts_with(b"$(");
        if list
            && spaced
            && (last == Last::Number && (digit(pos) || substitution)
                || last != Last::Other && (signed || negative))
        {
            out.push(',');
            last = Last::Other;
        }
        // Lua has no unary plus.
        if signed && c == b'+' && out.trim_end().ends_with(['(', ',', '{', '=', '*', '/']) {
            pos += 1;
            continue;
        }
        if let Some(end) = verbatim_end(text, pos) {
            out.push_str(&text[pos..end]);
            if substitution {
                last = Last::Number;
            } else if c != b'#' {
                last = Last::Other;
            }
            callable = false;
            pos = end;
        } else if c == b';' {
            pos = line_end(text, pos);
        } else if digit(pos) {
            let start = pos;
            while bytes
                .get(pos)
                .is_some_and(|&c| c.is_ascii_alphanumeric() || c == b'.')
            {
                let exponent = matches!(bytes[pos], b'e' | b'E')
                    && !bytes[start..pos].iter().any(|c| matches!(c, b'x' | b'X'));
                pos += 1;
                if exponent && matches!(bytes.get(pos), Some(b'+' | b'-')) {
                    pos += 1;
                }
            }
            out.push_str(&text[start..pos]);
            last = Last::Number;
            callable = false;
        } else if c.is_ascii_alphabetic() || c == b'_' {
            let start = pos;
            while bytes
                .get(pos)
                .is_some_and(|&c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.'))
            {
                pos += 1;
            }
            let word = &text[start..pos];
            out.push_str(word);
            match word {
                "for" | "while" | "if" => scopes.push(Scope::Header),
                "do" | "then" if scopes.last() == Some(&Scope::Header) => {
                    scopes.pop();
                    scopes.push(match scopes.last() {
                        Some(Scope::List | Scope::Values) => Scope::Values,
                        _ => Scope::Block,
                    });
                    assignment = false;
                }
                "elseif" if matches!(scopes.last(), Some(Scope::Block | Scope::Values)) => {
                    *scopes.last_mut().unwrap() = Scope::Header;
                }
                "function" | "do" | "repeat" => scopes.push(Scope::Block),
                "end" | "until" if matches!(scopes.last(), Some(Scope::Block | Scope::Values)) => {
                    scopes.pop();
                }
                _ => {}
            }
            let keyword = matches!(
                word,
                "and"
                    | "break"
                    | "do"
                    | "else"
                    | "elseif"
                    | "end"
                    | "false"
                    | "for"
                    | "if"
                    | "in"
                    | "local"
                    | "nil"
                    | "not"
                    | "or"
                    | "repeat"
                    | "return"
                    | "then"
                    | "true"
                    | "until"
                    | "while"
            );
            // `function(x)` parameters never contain numbers.
            last = if keyword || word == "function" {
                Last::Other
            } else {
                Last::Name
            };
            callable = !keyword;
        } else {
            match c {
                b'(' if callable => scopes.push(Scope::List),
                b'(' | b'[' => scopes.push(Scope::Other),
                // `e(1) {` and `within {` open statement blocks, others tables.
                b'{' => {
                    let word = out.trim_end();
                    let scope = word.ends_with(')')
                        || word
                            .rsplit(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                            .next()
                            .map(str::to_ascii_lowercase)
                            .is_some_and(|w| crate::within(&w).is_some() || crate::is_fill(&w));
                    scopes.push(if scope { Scope::Other } else { Scope::List });
                }
                b')' | b']' | b'}' => {
                    // Unbalanced blocks inside brackets are reported by Lua.
                    while matches!(
                        scopes.pop(),
                        Some(Scope::Block | Scope::Values | Scope::Header)
                    ) {}
                }
                _ => {}
            }
            if scopes.last() == Some(&Scope::Values) {
                match c {
                    b'=' => assignment = true,
                    // Each line of the loop body is its own value list.
                    b'\n' => {
                        assignment = false;
                        last = Last::Other;
                    }
                    _ => {}
                }
            }
            let start = pos;
            pos += 1;
            while !text.is_char_boundary(pos) {
                pos += 1;
            }
            out.push_str(&text[start..pos]);
            if !c.is_ascii_whitespace() {
                last = Last::Other;
                callable = matches!(c, b')' | b']');
            }
        }
    }
    out
}
