//! JSON with comments and trailing commas ("JSONC"), as VS Code writes its
//! settings and theme files.

/// Parses JSONC into a `serde_json::Value`.
pub fn parse(text: &str) -> serde_json::Result<serde_json::Value> {
    serde_json::from_str(&strip(text))
}

/// Removes `//` and `/* */` comments and trailing commas, leaving strings
/// untouched. Comments become spaces so error positions stay meaningful.
pub fn strip(text: &str) -> String {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    let mut in_string = false;
    while i < bytes.len() {
        let b = bytes[i];
        if in_string {
            let ch = text[i..].chars().next().unwrap_or('\0');
            out.push(ch);
            if b == b'\\' {
                if let Some(next) = text[i + 1..].chars().next() {
                    out.push(next);
                    i += 1 + next.len_utf8();
                    continue;
                }
            } else if b == b'"' {
                in_string = false;
            }
            i += ch.len_utf8();
            continue;
        }
        match b {
            b'"' => {
                in_string = true;
                out.push('"');
                i += 1;
            }
            b'/' if bytes.get(i + 1) == Some(&b'/') => {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                i += 2;
                while i < bytes.len() && !(bytes[i] == b'*' && bytes.get(i + 1) == Some(&b'/')) {
                    if bytes[i] == b'\n' {
                        out.push('\n');
                    }
                    i += 1;
                }
                i += 2;
                out.push(' ');
            }
            b',' => {
                // Drop the comma when only whitespace/comments precede `}` or `]`.
                let rest = strip_leading_trivia(&text[i + 1..]);
                if !(rest.starts_with('}') || rest.starts_with(']')) {
                    out.push(',');
                }
                i += 1;
            }
            _ => {
                let ch = text[i..].chars().next().unwrap_or('\0');
                out.push(ch);
                i += ch.len_utf8();
            }
        }
    }
    out
}

fn strip_leading_trivia(mut s: &str) -> &str {
    loop {
        s = s.trim_start();
        if let Some(rest) = s.strip_prefix("//") {
            s = rest.find('\n').map_or("", |n| &rest[n..]);
        } else if let Some(rest) = s.strip_prefix("/*") {
            s = rest.find("*/").map_or("", |n| &rest[n + 2..]);
        } else {
            return s;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comments_and_trailing_commas() {
        let v = parse(
            "{\n  // line\n  \"a\": \"x // not a comment\", /* block */\n  \"b\": [1, 2,],\n  \"c\": \"q\\\"/*\",\n}",
        )
        .unwrap();
        assert_eq!(v["a"], "x // not a comment");
        assert_eq!(v["b"], serde_json::json!([1, 2]));
        assert_eq!(v["c"], "q\"/*");
    }

    #[test]
    fn trailing_comma_before_comment() {
        let v = parse("{\"a\": 1, // last\n}").unwrap();
        assert_eq!(v["a"], 1);
    }
}
