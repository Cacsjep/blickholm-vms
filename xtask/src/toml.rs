//! A small reader for the part of TOML that Cargo manifests use. It keeps every value with its full
//! path (`target`, `cfg(windows)`, `dependencies`, `foo`), so that the different ways to write the
//! same table look the same afterwards. What it cannot read is a problem with its line, never
//! skipped in silence. It does not read multi-line strings.

#[cfg(test)]
mod tests;

/// Arrays and inline tables inside each other: more than this is not a manifest.
const MAX_DEPTH: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Text(String),
    Number(i64),
    List(Vec<Value>),
    /// Among the leaves of a document always empty: it only says that the table is there.
    Table(Vec<(Vec<String>, Value)>),
    /// A truth value, a fraction or a date: nothing here asks for what it says.
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Leaf {
    pub path: Vec<String>,
    pub value: Value,
    pub line: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub line: usize,
    pub text: String,
}

#[derive(Debug, Default)]
pub struct Document {
    pub leaves: Vec<Leaf>,
    pub problems: Vec<Problem>,
}

impl Document {
    pub fn get(&self, path: &[&str]) -> Option<&Value> {
        self.leaves
            .iter()
            .find(|leaf| leaf.path == path)
            .map(|leaf| &leaf.value)
    }
}

pub fn read(text: &str) -> Document {
    let mut reader = Reader::new(text);
    let mut document = Document::default();
    let mut table = Vec::new();
    loop {
        reader.skip_blank();
        if reader.peek().is_none() {
            return document;
        }
        let line = reader.line;
        if let Err(text) = reader.statement(&mut table, &mut document.leaves) {
            document.problems.push(Problem { line, text });
            reader.skip_line();
        }
    }
}

fn add(leaves: &mut Vec<Leaf>, path: Vec<String>, value: Value, line: usize) {
    match value {
        Value::Table(entries) => {
            leaves.push(Leaf {
                path: path.clone(),
                value: Value::Table(Vec::new()),
                line,
            });
            for (key, inner) in entries {
                let mut full = path.clone();
                full.extend(key);
                add(leaves, full, inner, line);
            }
        }
        value => leaves.push(Leaf { path, value, line }),
    }
}

struct Reader {
    chars: Vec<char>,
    at: usize,
    line: usize,
}

impl Reader {
    fn new(text: &str) -> Self {
        let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
        Self {
            chars: text.chars().collect(),
            at: 0,
            line: 1,
        }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    fn take(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.at += 1;
        if c == '\n' {
            self.line += 1;
        }
        Some(c)
    }

    /// The next character, but never the end of the line: an error leaves that for `skip_line`.
    fn take_in_line(&mut self) -> Option<char> {
        if self.peek() == Some('\n') {
            return None;
        }
        self.take()
    }

    fn eat(&mut self, wanted: char) -> bool {
        let found = self.peek() == Some(wanted);
        if found {
            self.take();
        }
        found
    }

    fn take_while(&mut self, wanted: impl Fn(char) -> bool) -> String {
        let mut taken = String::new();
        while let Some(c) = self.peek().filter(|c| wanted(*c)) {
            taken.push(c);
            self.take();
        }
        taken
    }

    fn skip_spaces(&mut self) {
        self.take_while(|c| matches!(c, ' ' | '\t' | '\r'));
    }

    fn skip_comment(&mut self) {
        if self.peek() == Some('#') {
            self.take_while(|c| c != '\n');
        }
    }

    /// Skips spaces, line ends and comments.
    fn skip_blank(&mut self) {
        while self.peek().is_some_and(|c| c == '#' || c.is_whitespace()) {
            self.skip_comment();
            self.take_while(char::is_whitespace);
        }
    }

    fn skip_line(&mut self) {
        self.take_while(|c| c != '\n');
        self.take();
    }

    fn statement(&mut self, table: &mut Vec<String>, leaves: &mut Vec<Leaf>) -> Result<(), String> {
        let line = self.line;
        if self.peek() == Some('[') {
            // When the header cannot be read, the lines below it must not count for the table above.
            table.clear();
            let path = self.header()?;
            self.end_of_line()?;
            table.clone_from(&path);
            add(leaves, path, Value::Table(Vec::new()), line);
            return Ok(());
        }
        let (key, value) = self.pair(0)?;
        self.end_of_line()?;
        let mut path = table.clone();
        path.extend(key);
        add(leaves, path, value, line);
        Ok(())
    }

    fn header(&mut self) -> Result<Vec<String>, String> {
        self.eat('[');
        let double = self.eat('[');
        let path = self.key()?;
        if !self.eat(']') || (double && !self.eat(']')) {
            return Err("the table header has no closing bracket".to_owned());
        }
        Ok(path)
    }

    fn end_of_line(&mut self) -> Result<(), String> {
        self.skip_spaces();
        self.skip_comment();
        match self.peek() {
            None | Some('\n') => Ok(()),
            Some(c) => Err(format!("`{c}` stands where the line should end")),
        }
    }

    fn pair(&mut self, depth: usize) -> Result<(Vec<String>, Value), String> {
        let key = self.key()?;
        if !self.eat('=') {
            return Err(format!("there is no `=` after `{}`", key.join(".")));
        }
        Ok((key, self.value(depth)?))
    }

    /// A key with its dots, and the spaces around it.
    fn key(&mut self) -> Result<Vec<String>, String> {
        let mut path = Vec::new();
        loop {
            self.skip_spaces();
            let part = match self.peek() {
                Some('"') => self.basic_string()?,
                Some('\'') => self.literal_string()?,
                _ => {
                    let bare = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-');
                    let word = self.take_while(bare);
                    if word.is_empty() {
                        return Err("there is no key where one should be".to_owned());
                    }
                    word
                }
            };
            path.push(part);
            self.skip_spaces();
            if !self.eat('.') {
                return Ok(path);
            }
        }
    }

    fn value(&mut self, depth: usize) -> Result<Value, String> {
        if depth > MAX_DEPTH {
            return Err("the value is nested too deep".to_owned());
        }
        self.skip_spaces();
        match self.peek() {
            Some('"') => self.basic_string().map(Value::Text),
            Some('\'') => self.literal_string().map(Value::Text),
            Some('[') => self.list(depth),
            Some('{') => self.inline_table(depth),
            _ => self.plain(),
        }
    }

    /// A number, a truth value or a date.
    fn plain(&mut self) -> Result<Value, String> {
        let word = self.take_while(|c| !c.is_whitespace() && !matches!(c, ',' | ']' | '}' | '#'));
        if word.is_empty() {
            return Err("there is no value after the `=` or `,`".to_owned());
        }
        if word == "true" || word == "false" {
            return Ok(Value::Other);
        }
        if let Ok(number) = word.replace('_', "").parse::<i64>() {
            return Ok(Value::Number(number));
        }
        if word.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '+' | '-')) {
            return Ok(Value::Other);
        }
        Err(format!("`{word}` is not a value"))
    }

    fn list(&mut self, depth: usize) -> Result<Value, String> {
        self.eat('[');
        let mut values = Vec::new();
        loop {
            self.skip_blank();
            if self.eat(']') {
                return Ok(Value::List(values));
            }
            values.push(self.value(depth + 1)?);
            self.skip_blank();
            if !self.eat(',') && self.peek() != Some(']') {
                return Err("the list has no closing bracket or misses a comma".to_owned());
            }
        }
    }

    fn inline_table(&mut self, depth: usize) -> Result<Value, String> {
        self.eat('{');
        let mut entries = Vec::new();
        loop {
            self.skip_blank();
            if self.eat('}') {
                return Ok(Value::Table(entries));
            }
            entries.push(self.pair(depth + 1)?);
            self.skip_blank();
            if !self.eat(',') && self.peek() != Some('}') {
                return Err("the inline table has no closing brace or misses a comma".to_owned());
            }
        }
    }

    /// Takes the opening quote, and refuses the three quotes of a multi-line string.
    fn open_quote(&mut self, quote: char) -> Result<(), String> {
        self.eat(quote);
        if self.peek() == Some(quote) && self.chars.get(self.at + 1) == Some(&quote) {
            return Err("xtask does not read multi-line strings: write it on one line".to_owned());
        }
        Ok(())
    }

    fn literal_string(&mut self) -> Result<String, String> {
        self.open_quote('\'')?;
        let text = self.take_while(|c| c != '\'' && c != '\n');
        if self.eat('\'') {
            Ok(text)
        } else {
            Err("the text has no closing quote".to_owned())
        }
    }

    fn basic_string(&mut self) -> Result<String, String> {
        self.open_quote('"')?;
        let mut text = String::new();
        loop {
            match self.take_in_line() {
                None => return Err("the text has no closing quote".to_owned()),
                Some('"') => return Ok(text),
                Some('\\') => text.push(self.escape()?),
                Some(c) => text.push(c),
            }
        }
    }

    fn escape(&mut self) -> Result<char, String> {
        match self.take_in_line() {
            Some('"') => Ok('"'),
            Some('\\') => Ok('\\'),
            Some('n') => Ok('\n'),
            Some('t') => Ok('\t'),
            Some('r') => Ok('\r'),
            Some('u') => self.code_point(4),
            Some('U') => self.code_point(8),
            _ => Err("the text has an escape after `\\` that xtask does not know".to_owned()),
        }
    }

    fn code_point(&mut self, digits: usize) -> Result<char, String> {
        let mut hex = String::new();
        for _ in 0..digits {
            hex.extend(self.take_in_line());
        }
        u32::from_str_radix(&hex, 16)
            .ok()
            .and_then(char::from_u32)
            .ok_or_else(|| format!("`{hex}` is not the code of a character"))
    }
}
