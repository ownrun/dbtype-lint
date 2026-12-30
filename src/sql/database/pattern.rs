//! Read the patterns of MySQL and MariaDB.

/// Before one of these, `$` finds the end of the text. The last one of `\r\n` counts with the first.
const LINE_ENDS: &str = r"\n\x0B\x0C\r\x{85}\x{2028}\x{2029}";

/// A pattern of MySQL in the words of `regex_syntax`, and whether it has a `$`. That accepts a line end
/// after the text, if `takes_line`. Nothing if the linter does not know a part.
///
/// shortcut: `^[^\n]+$` refuses `\r\n` and is read as if it did not. Look at the character before `$` if
/// a rule about `\r` ever matters.
pub fn mysql_pattern(text: &str, takes_line: bool, is_maria: bool) -> Option<(String, bool)> {
    // MariaDB has the patterns of Perl, MySQL those of ICU.
    // shortcut: before PCRE2 10.43, `\w` has no marks. Look at the version if a rule about them matters.
    let line_ends = if is_maria { r"\n" } else { LINE_ENDS };
    let (letters, numbers, small, large) = match is_maria {
        true => (r"\p{L}", r"\p{N}", r"\p{Ll}", r"\p{Lu}"),
        false => (
            r"\p{Alphabetic}",
            r"\p{Nd}",
            r"\p{Lowercase}",
            r"\p{Uppercase}",
        ),
    };
    let mut found = String::new();
    let mut has_end = false;
    let mut is_in_set = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let is_count = !is_in_set && matches!(c, '*' | '+' | '?' | '}');
        match c {
            '\\' => match chars.next()? {
                'd' => found.push_str(r"\p{Nd}"),
                'D' => found.push_str(r"\P{Nd}"),
                'w' if is_maria => found.push_str(r"[\p{L}\p{N}\p{Mn}\p{Pc}]"),
                'W' if is_maria => found.push_str(r"[^\p{L}\p{N}\p{Mn}\p{Pc}]"),
                'u' if is_maria => return None,
                c @ ('w' | 'W' | 's' | 'S' | 'n' | 'r' | 't' | 'f' | 'x' | 'u' | 'A' | 'z') => {
                    found.extend(['\\', c]);
                }
                c if c.is_ascii_punctuation() => {
                    found.push_str(&regex_syntax::escape(&c.to_string()));
                }
                _ => return None,
            },
            '[' if is_in_set => {
                // `[[:alpha:]]`
                let rest: String = chars.clone().collect();
                let (name, _) = rest.strip_prefix(':')?.split_once(":]")?;
                match name {
                    "alpha" => found.push_str(letters),
                    "digit" => found.push_str(r"\p{Nd}"),
                    "alnum" => found.extend([letters, numbers]),
                    "lower" => found.push_str(small),
                    "upper" => found.push_str(large),
                    _ => return None,
                }
                chars.nth(name.len() + 2);
            }
            '[' => {
                is_in_set = true;
                found.push('[');
                found.extend(chars.next_if_eq(&'^'));
            }
            ']' if is_in_set => {
                is_in_set = false;
                found.push(']');
            }
            // Sets that are put together.
            '-' | '&' if is_in_set && chars.peek() == Some(&c) => return None,
            '&' | '~' if is_in_set => found.extend(['\\', c]),
            '.' if !is_in_set => found.push_str(&format!("[^{line_ends}]")),
            '$' if !is_in_set => {
                has_end = true;
                if takes_line {
                    found.push_str(&match is_maria {
                        true => r"\n?".to_owned(),
                        false => format!(r"(?:\r\n|[{line_ends}])?"),
                    });
                }
                found.push('$');
            }
            '(' if !is_in_set && chars.peek() == Some(&'?') => {
                chars.next();
                chars.next_if_eq(&':')?;
                found.push_str("(?:");
            }
            // `a++` takes all it can and gives nothing back.
            _ if is_count && chars.peek() == Some(&'+') => return None,
            c => found.push(c),
        }
    }
    Some((found, has_end))
}
