//! What the engine says to people: an English template with `{name}` placeholders and the values
//! that fill them, so a front end can show the template in its own language (English is the key)
//! and fill in the same values. As text (`Display`) a message is the English, which is what agents,
//! the command line and log files read.

use std::fmt;

/// A message: its English template and the values of its placeholders.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    /// The template; for a count, its form for one.
    pub template: &'static str,
    pub args: Vec<(&'static str, String)>,
    /// For a message about a count: the count, filled in as `{n}`, and the template's form for
    /// other counts. A language with more forms picks its own from the count.
    pub count: Option<(u64, &'static str)>,
}

impl Message {
    /// The values as the pairs a translation function takes.
    pub fn pairs(&self) -> Vec<(&str, &str)> {
        self.args.iter().map(|(name, value)| (*name, value.as_str())).collect()
    }
}

impl fmt::Display for Message {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let template = match self.count {
            Some((n, other)) if n != 1 => other,
            _ => self.template,
        };
        let n = self.count.map(|(n, _)| n.to_string()).unwrap_or_default();
        let mut pairs = self.pairs();
        if self.count.is_some() {
            pairs.push(("n", &n));
        }
        f.write_str(&fill(template, &pairs))
    }
}

/// `template` with each `{name}` it holds replaced by that name's value; a placeholder without a
/// value stays as it is. Values are not looked into, so a value holding `{name}` stays too.
pub fn fill(template: &str, args: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let value = after.find('}').and_then(|close| args.iter().find(|(name, _)| *name == &after[..close]).map(|(_, v)| (close, *v)));
        match value {
            Some((close, value)) => {
                out.push_str(value);
                rest = &after[close + 1..];
            }
            None => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// A [`Message`]: `msg!("{file} cannot be read: {why}", file = path.display(), why = error)`. Each
/// value is kept as its text (`Display`). A message about a count gives the count and its forms
/// for one and for other counts first, with `{n}` for the number:
/// `msg!(count = files; "1 file is missing", "{n} files are missing")`.
#[macro_export]
macro_rules! msg {
    (count = $n:expr; $one:literal, $other:literal $(, $name:ident = $value:expr)* $(,)?) => {
        $crate::message::Message { template: $one, args: vec![$((stringify!($name), ($value).to_string())),*], count: Some((($n) as u64, $other)) }
    };
    ($template:literal $(, $name:ident = $value:expr)* $(,)?) => {
        $crate::message::Message { template: $template, args: vec![$((stringify!($name), ($value).to_string())),*], count: None }
    };
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_message_reads_as_its_english_with_the_values_filled_in() {
        let (file, count) = ("door.png", 3);
        let message = crate::msg!("{file} has {count} problems; {other} stays", file = file, count = count);
        assert_eq!(message.to_string(), "door.png has 3 problems; {other} stays");
        assert_eq!(message.template, "{file} has {count} problems; {other} stays", "the template is kept to be translated");
        assert_eq!(super::fill("{a}{b}", &[("a", "{b}"), ("b", "x")]), "{b}x", "a value is not filled in again");
    }

    #[test]
    fn a_count_picks_its_english_form() {
        let say = |n: usize| crate::msg!(count = n; "1 file in {dir}", "{n} files in {dir}", dir = "art").to_string();
        assert_eq!((say(1), say(3), say(0)), ("1 file in art".to_owned(), "3 files in art".to_owned(), "0 files in art".to_owned()));
    }
}
