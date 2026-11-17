//! Lexer jazyka IDL: tokeny s radkem a sloupcem (chyby `soubor:r:s: ...`).

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    Ident(String),
    Num(i64),
    Str(String),
    /// `///` komentar (dokumentace dalsi polozky).
    Doc(String),
    Sym(&'static str),
}

#[derive(Clone, Debug)]
pub struct Token {
    pub tok: Tok,
    pub line: usize,
    pub col: usize,
}

const SYMS: &[&str] = &["->", "{", "}", "(", ")", "<", ">", ";", ":", ",", "=", "@", "|", "."];

pub fn lex(src: &str) -> Result<Vec<Token>, (usize, usize, String)> {
    let mut out = Vec::new();
    let chars: Vec<char> = src.chars().collect();
    let (mut i, mut line, mut col) = (0usize, 1usize, 1usize);
    let adv = |i: &mut usize, line: &mut usize, col: &mut usize, chars: &[char]| {
        let c = chars[*i];
        *i += 1;
        if c == '\n' {
            *line += 1;
            *col = 1;
        } else {
            *col += 1;
        }
    };
    while i < chars.len() {
        let c = chars[i];
        let (l0, c0) = (line, col);
        if c.is_whitespace() {
            adv(&mut i, &mut line, &mut col, &chars);
            continue;
        }
        if c == '/' && chars.get(i + 1) == Some(&'/') {
            let doc = chars.get(i + 2) == Some(&'/') && chars.get(i + 3) != Some(&'/');
            let start = i + if doc { 3 } else { 2 };
            let mut j = start;
            while j < chars.len() && chars[j] != '\n' {
                j += 1;
            }
            if doc {
                let text: String = chars[start..j].iter().collect();
                out.push(Token { tok: Tok::Doc(text.trim().to_string()), line: l0, col: c0 });
            }
            while i < j {
                adv(&mut i, &mut line, &mut col, &chars);
            }
            continue;
        }
        if c.is_ascii_alphabetic() || c == '_' {
            let mut s = String::new();
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                s.push(chars[i]);
                adv(&mut i, &mut line, &mut col, &chars);
            }
            out.push(Token { tok: Tok::Ident(s), line: l0, col: c0 });
            continue;
        }
        if c.is_ascii_digit() || (c == '-' && chars.get(i + 1).is_some_and(|d| d.is_ascii_digit())) {
            let mut s = String::new();
            s.push(c);
            adv(&mut i, &mut line, &mut col, &chars);
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                s.push(chars[i]);
                adv(&mut i, &mut line, &mut col, &chars);
            }
            let clean = s.replace('_', "");
            let v = if let Some(h) = clean.strip_prefix("0x") {
                i64::from_str_radix(h, 16).ok()
            } else {
                clean.parse().ok()
            };
            let v = v.ok_or((l0, c0, format!("neplatne cislo {s}")))?;
            out.push(Token { tok: Tok::Num(v), line: l0, col: c0 });
            continue;
        }
        if c == '"' {
            adv(&mut i, &mut line, &mut col, &chars);
            let mut s = String::new();
            while i < chars.len() && chars[i] != '"' {
                if chars[i] == '\n' {
                    return Err((l0, c0, String::from("neukonceny retezec")));
                }
                s.push(chars[i]);
                adv(&mut i, &mut line, &mut col, &chars);
            }
            if i >= chars.len() {
                return Err((l0, c0, String::from("neukonceny retezec")));
            }
            adv(&mut i, &mut line, &mut col, &chars);
            out.push(Token { tok: Tok::Str(s), line: l0, col: c0 });
            continue;
        }
        let rest: String = chars[i..chars.len().min(i + 2)].iter().collect();
        let Some(sym) = SYMS.iter().find(|s| rest.starts_with(**s)) else {
            return Err((l0, c0, format!("neocekavany znak {c:?}")));
        };
        for _ in 0..sym.len() {
            adv(&mut i, &mut line, &mut col, &chars);
        }
        out.push(Token { tok: Tok::Sym(sym), line: l0, col: c0 });
    }
    Ok(out)
}
