//! Text helpers. Lengths count characters, as the Bash version's ${#s} does in a UTF-8 locale.

pub fn nchars(s: &str) -> usize {
    s.chars().count()
}

/// Display width of one character on a terminal: 0 for combining marks, 2 for emoji and wide CJK.
pub fn cwidth(c: char) -> usize {
    let u = c as u32;
    match u {
        0 => 0,
        0x300..=0x36f | 0x200b..=0x200f | 0xfe00..=0xfe0f | 0x20d0..=0x20ff => 0,
        0x1100..=0x115f | 0x2e80..=0xa4cf | 0xac00..=0xd7a3 | 0xf900..=0xfaff | 0xfe30..=0xfe4f
        | 0xff00..=0xff60 | 0xffe0..=0xffe6 | 0x1f300..=0x1f64f | 0x1f900..=0x1f9ff
        | 0x1f680..=0x1f6ff | 0x1fa70..=0x1faff | 0x20000..=0x3fffd | 0x2764 => 2,
        _ => 1,
    }
}

pub fn dwidth(s: &str) -> usize {
    s.chars().map(cwidth).sum()
}

/// The first n characters.
pub fn take(s: &str, n: usize) -> &str {
    match s.char_indices().nth(n) {
        Some((i, _)) => &s[..i],
        None => s,
    }
}

/// The text from character n on.
pub fn skip(s: &str, n: usize) -> &str {
    match s.char_indices().nth(n) {
        Some((i, _)) => &s[i..],
        None => "",
    }
}

/// Clip to m characters, ending with an ellipsis when cut.
pub fn clip(t: &str, m: usize) -> String {
    if nchars(t) > m {
        let m = m.max(2);
        let mut s = take(t, m - 1).to_string();
        s.push('…');
        s
    } else {
        t.to_string()
    }
}

/// Word wrap: a newline in the text starts a new line; words longer than the width are cut.
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(4);
    let mut out = Vec::new();
    for para in text.split('\n') {
        let mut line = String::new();
        for w in para.split(|c| c == ' ' || c == '\t').filter(|w| !w.is_empty()) {
            let mut word = w;
            while nchars(word) > width {
                if !line.is_empty() {
                    out.push(core::mem::take(&mut line));
                }
                out.push(take(word, width).to_string());
                word = skip(word, width);
            }
            if line.is_empty() {
                line = word.to_string();
            } else if nchars(&line) + 1 + nchars(word) <= width {
                line.push(' ');
                line.push_str(word);
            } else {
                out.push(core::mem::replace(&mut line, word.to_string()));
            }
        }
        out.push(line);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wrapping() {
        assert_eq!(wrap("", 10), vec![""]);
        assert_eq!(wrap("aaa bbb ccc", 7), vec!["aaa bbb", "ccc"]);
        assert_eq!(wrap("abcdefghij x", 4), vec!["abcd", "efgh", "ij x"]);
        assert_eq!(clip("Hello world", 6), "Hello…");
        assert_eq!(dwidth("2026  🌑  🌨️ 34°F"), 17);
    }
}
