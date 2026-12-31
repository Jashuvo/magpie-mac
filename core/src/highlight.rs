//! Colours code for the preview. One small reader for every language: it knows strings, comments, numbers
//! and the words that languages share. It never needs to be exact, only pleasant and quick.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tok {
    Plain,
    Word,
    Str,
    Num,
    Note,
    Name,
}

const WORDS: &[&str] = &[
    "abstract", "and", "as", "assert", "async", "await", "auto", "begin", "bool", "boolean", "break", "by", "case", "catch", "char", "class", "const", "continue", "create", "def", "default", "defer", "del", "delete",
    "do", "double", "dyn", "elif", "else", "end", "enum", "except", "export", "extends", "extern", "false", "final", "finally", "float", "fn", "for", "from", "func", "function", "global", "go", "group", "guard", "if",
    "impl", "implements", "import", "in", "include", "insert", "instanceof", "int", "interface", "into", "is", "join", "lambda", "let", "limit", "long", "loop", "match", "mod", "move", "mut", "namespace", "new", "nil",
    "none", "not", "null", "on", "or", "order", "override", "package", "pass", "private", "protected", "protocol", "pub", "public", "raise", "ref", "return", "select", "self", "set", "static", "str", "string",
    "struct", "super", "switch", "table", "then", "this", "throw", "throws", "trait", "true", "try", "type", "typeof", "undefined", "union", "unsafe", "update", "use", "using", "val", "values", "var", "void", "where",
    "while", "with", "yield", "echo", "fi", "done", "esac", "sudo",
];

/// Lines of (kind, text) pieces. `lines` and `wide` keep a huge file from costing anything.
pub fn lines(text: &str, max_lines: usize, wide: usize) -> Vec<Vec<(Tok, String)>> {
    let mut out = vec![];
    let mut block = false;
    for l in text.lines().take(max_lines) {
        let l: String = l.replace('\t', "    ").chars().take(wide).collect();
        out.push(line(&l, &mut block));
    }
    out
}

fn line(l: &str, block: &mut bool) -> Vec<(Tok, String)> {
    let c: Vec<char> = l.chars().collect();
    let mut out: Vec<(Tok, String)> = vec![];
    let mut put = |t: Tok, s: &[char]| {
        if s.is_empty() {
            return;
        }
        match out.last_mut() {
            Some((k, o)) if *k == t => o.extend(s),
            _ => out.push((t, s.iter().collect())),
        }
    };
    let at = |i: usize, s: &str| s.chars().enumerate().all(|(k, x)| c.get(i + k) == Some(&x));
    let start = c.iter().position(|x| !x.is_whitespace()).unwrap_or(0);
    let mut i = 0;
    while i < c.len() {
        if *block {
            let end = (i..c.len()).find(|k| at(*k, "*/") || at(*k, "-->"));
            let to = end.map_or(c.len(), |k| k + if at(k, "*/") { 2 } else { 3 });
            put(Tok::Note, &c[i..to]);
            *block = end.is_none();
            i = to;
            continue;
        }
        let ch = c[i];
        if at(i, "/*") || at(i, "<!--") {
            *block = true;
            continue;
        }
        let web = i > 0 && c[i - 1] == ':';
        if (at(i, "//") && !web) || (i == start && (ch == '#' && !at(i, "#include") && !at(i, "#define") && !at(i, "#[")) || at(i, "-- ")) || (ch == '#' && i > 0 && c[i - 1] == ' ' && at(i, "# ")) {
            put(Tok::Note, &c[i..]);
            break;
        }
        if matches!(ch, '"' | '\'' | '`') {
            let mut k = i + 1;
            while k < c.len() && c[k] != ch {
                k += if c[k] == '\\' { 2 } else { 1 };
            }
            // An apostrophe in a word, or a quote that never closes, is not a string.
            if k < c.len() && !(ch == '\'' && i > 0 && c[i - 1].is_alphanumeric()) {
                put(Tok::Str, &c[i..=k]);
                i = k + 1;
                continue;
            }
        }
        if ch.is_ascii_digit() {
            let k = (i..c.len()).find(|k| !(c[*k].is_ascii_alphanumeric() || matches!(c[*k], '.' | '_'))).unwrap_or(c.len());
            put(Tok::Num, &c[i..k]);
            i = k;
            continue;
        }
        if ch.is_alphabetic() || ch == '_' || ch == '$' {
            let k = (i + 1..c.len()).find(|k| !(c[*k].is_alphanumeric() || c[*k] == '_')).unwrap_or(c.len());
            let w: String = c[i..k].iter().collect();
            let after = c[k..].iter().find(|x| **x != ' ');
            let low = w.to_ascii_lowercase();
            let shout = w.len() > 1 && w.chars().all(|x| !x.is_ascii_lowercase());
            let t = if (w == low || shout) && WORDS.contains(&low.as_str()) || matches!(w.as_str(), "True" | "False" | "None" | "Self") {
                Tok::Word
            } else if after == Some(&'(') || (i > 0 && (c[i - 1] == '<' || (i > 1 && c[i - 1] == '/' && c[i - 2] == '<'))) {
                Tok::Name
            } else {
                Tok::Plain
            };
            put(t, &c[i..k]);
            i = k;
            continue;
        }
        put(Tok::Plain, &c[i..=i]);
        i += 1;
    }
    out
}
