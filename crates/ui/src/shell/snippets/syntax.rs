//! The protocol's snippet syntax: `$1`, `${1:text}`, `${1|one,two|}` and `$0`.
use super::Expansion;
use std::{iter::Peekable, ops::Range, str::Chars};

struct Parser<'a> {
    source: Peekable<Chars<'a>>,
    indent: &'a str,
    text: String,
    start: usize,
    /// By number. Zero is where the cursor goes last.
    fields: Vec<(u32, Range<usize>)>,
}

impl Parser<'_> {
    fn push(&mut self, c: char) {
        self.text.push(c);
        if c == '\n' {
            self.text.push_str(self.indent);
        }
    }

    fn position(&self) -> usize {
        self.start + self.text.len()
    }

    /// Up to one of these characters, which is also consumed.
    fn until(&mut self, ends: &[char]) -> Option<char> {
        while let Some(c) = self.source.next() {
            match c {
                '\\' => {
                    if let Some(c) = self.source.next() {
                        self.push(c);
                    }
                }
                '$' => self.field(),
                _ if ends.contains(&c) => return Some(c),
                _ => self.push(c),
            }
        }
        None
    }

    fn name(&mut self) -> String {
        let number = self.source.peek().is_some_and(char::is_ascii_digit);
        let part = |c: &char| c.is_ascii_digit() || (!number && (c.is_alphabetic() || *c == '_'));
        let mut name = String::new();
        while let Some(c) = self.source.next_if(part) {
            name.push(c);
        }
        name
    }

    fn field(&mut self) {
        let start = self.position();
        let braces = self.source.next_if_eq(&'{').is_some();
        let name = self.name();
        if name.is_empty() && !braces {
            return self.push('$');
        }
        if braces {
            match self.source.next() {
                Some(':') => {
                    self.until(&['}']);
                }
                // The first choice, since there's no menu for the others.
                Some('|') => {
                    let mut end = self.until(&[',', '|']);
                    let first = self.text.len();
                    while end == Some(',') {
                        end = self.until(&[',', '|']);
                    }
                    self.text.truncate(first);
                    self.source.next_if_eq(&'}');
                }
                Some('}') | None => {}
                // A transformation of something that isn't known here.
                Some(_) => {
                    let end = self.text.len();
                    self.until(&['}']);
                    self.text.truncate(end);
                }
            }
        }
        // Variables only contribute their default. Later uses of a number
        // repeat the first one, so there's only one field for it.
        if let Ok(number) = name.parse()
            && self.fields.iter().all(|(known, _)| *known != number)
        {
            self.fields.push((number, start..self.position()));
        }
    }
}

/// `start` is where the text goes. New lines get the indentation of the
/// current one.
pub fn parse(source: &str, indent: &str, start: usize) -> Expansion {
    let mut parser = Parser {
        source: source.chars().peekable(),
        indent,
        text: String::with_capacity(source.len()),
        start,
        fields: vec![],
    };
    parser.until(&[]);
    let Parser {
        text, mut fields, ..
    } = parser;
    fields.sort_by_key(|(number, _)| *number);
    let last = fields.iter().position(|(number, _)| *number == 0);
    let last = last.map(|i| fields.remove(i).1);
    Expansion {
        finish: last.as_ref().map_or(start + text.len(), |range| range.end),
        // A single place to continue typing at isn't worth a field.
        fields: match last {
            Some(range) if fields.is_empty() && !range.is_empty() => vec![range],
            _ => fields.into_iter().map(|(_, range)| range).collect(),
        },
        text,
        start,
        source: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_follow_their_numbers_and_keep_the_first_choice() {
        for (source, text, fields, finish) in [
            ("plain", "plain", vec![], 5),
            ("len()$0", "len()", vec![], 5),
            ("println!(\"$0\")", "println!(\"\")", vec![], 10),
            ("f(${1:a}, ${2:b})$0", "f(a, b)", vec!["a", "b"], 7),
            ("${2:b} ${1:🦀} $2", "b 🦀 ", vec!["🦀", "b"], 7),
            ("${1|pub,priv|} x", "pub x", vec!["pub"], 5),
            ("Some(${1:f(${2:x})})", "Some(f(x))", vec!["f(x)", "x"], 10),
            ("\\$a \\} ${TM_FILE:name}$", "$a } name$", vec![], 10),
            ("$1px", "px", vec![""], 2),
            ("${0:body}", "body", vec!["body"], 4),
            ("if $1 {\n    $0\n}", "if  {\n      \n  }", vec![""], 12),
            ("${1:open", "open", vec!["open"], 4),
        ] {
            let found = parse(source, "  ", 100);
            assert_eq!(found.text, text, "{source}");
            let found_fields: Vec<_> = found
                .fields
                .iter()
                .map(|range| &found.text[range.start - 100..range.end - 100])
                .collect();
            assert_eq!(found_fields, fields, "{source}");
            assert_eq!(found.finish, 100 + finish, "{source}");
        }
    }
}
