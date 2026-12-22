//! The encoding of torrent files, trackers, the DHT and protocol extensions.

/// Keeps hostile input from overflowing the stack or filling the memory: every value takes many
/// times the two bytes that it may have cost to send.
const MAX_DEPTH: usize = 32;
const MAX_VALUES: usize = 1_000_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value<'a> {
    Integer(i64),
    Bytes(&'a [u8]),
    List(Vec<Value<'a>>),
    Dictionary(Dictionary<'a>),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Dictionary<'a>(Vec<(&'a [u8], Value<'a>)>);

impl<'a> Value<'a> {
    pub fn integer(&self) -> Option<i64> {
        match self {
            Self::Integer(integer) => Some(*integer),
            _ => None,
        }
    }

    pub fn bytes(&self) -> Option<&'a [u8]> {
        match self {
            Self::Bytes(bytes) => Some(bytes),
            _ => None,
        }
    }

    pub fn list(&self) -> Option<&[Value<'a>]> {
        match self {
            Self::List(list) => Some(list),
            _ => None,
        }
    }

    pub fn dictionary(&self) -> Option<&Dictionary<'a>> {
        match self {
            Self::Dictionary(dictionary) => Some(dictionary),
            _ => None,
        }
    }
}

impl<'a> From<&'a str> for Value<'a> {
    fn from(text: &'a str) -> Self {
        Self::Bytes(text.as_bytes())
    }
}

impl<'a> From<&'a [u8]> for Value<'a> {
    fn from(bytes: &'a [u8]) -> Self {
        Self::Bytes(bytes)
    }
}

impl From<i64> for Value<'_> {
    fn from(integer: i64) -> Self {
        Self::Integer(integer)
    }
}

impl<'a> From<Dictionary<'a>> for Value<'a> {
    fn from(dictionary: Dictionary<'a>) -> Self {
        Self::Dictionary(dictionary)
    }
}

impl<'a> Dictionary<'a> {
    pub fn get(&self, key: &str) -> Option<&Value<'a>> {
        self.0.iter().find(|(other, _)| *other == key.as_bytes()).map(|(_, value)| value)
    }

    pub fn integer(&self, key: &str) -> Option<i64> {
        self.get(key)?.integer()
    }

    pub fn bytes(&self, key: &str) -> Option<&'a [u8]> {
        self.get(key)?.bytes()
    }

    pub fn text(&self, key: &str) -> Option<String> {
        self.bytes(key).map(|bytes| String::from_utf8_lossy(bytes).into_owned())
    }

    pub fn list(&self, key: &str) -> Option<&[Value<'a>]> {
        self.get(key)?.list()
    }

    pub fn dictionary(&self, key: &str) -> Option<&Dictionary<'a>> {
        self.get(key)?.dictionary()
    }

    pub fn with(mut self, key: &'a str, value: impl Into<Value<'a>>) -> Self {
        self.0.push((key.as_bytes(), value.into()));
        self
    }

    pub fn encode(self) -> Vec<u8> {
        let mut output = Vec::new();
        Value::Dictionary(self).write(&mut output);
        output
    }
}

impl Value<'_> {
    fn write(&self, output: &mut Vec<u8>) {
        match self {
            Self::Integer(integer) => output.extend(format!("i{integer}e").bytes()),
            Self::Bytes(bytes) => write_bytes(bytes, output),
            Self::List(list) => {
                output.push(b'l');
                list.iter().for_each(|value| value.write(output));
                output.push(b'e');
            }
            Self::Dictionary(Dictionary(entries)) => {
                let mut entries: Vec<_> = entries.iter().collect();
                entries.sort_by_key(|(key, _)| *key);
                output.push(b'd');
                for (key, value) in entries {
                    write_bytes(key, output);
                    value.write(output);
                }
                output.push(b'e');
            }
        }
    }
}

fn write_bytes(bytes: &[u8], output: &mut Vec<u8>) {
    output.extend(format!("{}:", bytes.len()).bytes());
    output.extend(bytes);
}

/// A dictionary and the number of bytes that it takes; others may follow.
pub fn parse_prefix(input: &[u8]) -> Option<(Dictionary<'_>, usize)> {
    let mut parser = Parser { input, position: 0, values: 0 };
    match parser.value(0)? {
        Value::Dictionary(dictionary) => Some((dictionary, parser.position)),
        _ => None,
    }
}

pub fn parse(input: &[u8]) -> Option<Dictionary<'_>> {
    parse_prefix(input).map(|(dictionary, _)| dictionary)
}

/// The bytes of an entry as they are in `input`, which a hash may cover.
pub fn raw_entry<'a>(input: &'a [u8], key: &str) -> Option<&'a [u8]> {
    let mut parser = Parser { input, position: 0, values: 0 };
    parser.expect(b'd')?;
    while parser.peek()? != b'e' {
        let found = parser.bytes()? == key.as_bytes();
        let start = parser.position;
        parser.value(1)?;
        if found {
            return Some(&input[start..parser.position]);
        }
    }
    None
}

struct Parser<'a> {
    input: &'a [u8],
    position: usize,
    values: usize,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<u8> {
        self.input.get(self.position).copied()
    }

    fn expect(&mut self, byte: u8) -> Option<()> {
        (self.peek()? == byte).then(|| self.position += 1)
    }

    fn value(&mut self, depth: usize) -> Option<Value<'a>> {
        self.values += 1;
        if depth > MAX_DEPTH || self.values > MAX_VALUES {
            return None;
        }
        match self.peek()? {
            b'i' => {
                self.position += 1;
                self.number(b'e').map(Value::Integer)
            }
            b'l' => {
                self.position += 1;
                let mut list = Vec::new();
                while self.peek()? != b'e' {
                    list.push(self.value(depth + 1)?);
                }
                self.position += 1;
                Some(Value::List(list))
            }
            b'd' => {
                self.position += 1;
                let mut entries = Vec::new();
                while self.peek()? != b'e' {
                    let key = self.bytes()?;
                    entries.push((key, self.value(depth + 1)?));
                }
                self.position += 1;
                Some(Value::Dictionary(Dictionary(entries)))
            }
            _ => self.bytes().map(Value::Bytes),
        }
    }

    fn number(&mut self, end: u8) -> Option<i64> {
        let rest = &self.input[self.position..];
        // As long as the smallest number of 64 bits.
        let length = rest.iter().take(21).position(|&byte| byte == end)?;
        let text = std::str::from_utf8(&rest[..length]).ok()?;
        self.position += length + 1;
        text.parse().ok()
    }

    fn bytes(&mut self) -> Option<&'a [u8]> {
        let length = usize::try_from(self.number(b':')?).ok()?;
        let bytes = self.input.get(self.position..self.position.checked_add(length)?)?;
        self.position += length;
        Some(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_round_trip() {
        let input = b"d1:ai-3e1:bl4:spamde0:e1:cd1:x0:ee";
        let (dictionary, length) = parse_prefix(input).unwrap();
        assert_eq!(length, input.len());
        assert_eq!(dictionary.integer("a"), Some(-3));
        assert_eq!(dictionary.list("b").unwrap().len(), 3);
        assert_eq!(dictionary.dictionary("c").unwrap().bytes("x"), Some(&b""[..]));
        assert_eq!(dictionary.encode(), input);
        assert_eq!(parse_prefix(b"de rest").unwrap().1, 2);
    }

    #[test]
    fn keys_are_sorted() {
        let dictionary = Dictionary::default().with("b", 1).with("a", "x");
        assert_eq!(dictionary.encode(), b"d1:a1:x1:bi1ee");
    }

    #[test]
    fn raw_entries_are_exact() {
        let input = b"d4:infod1:b0:1:a0:e1:zi1ee";
        assert_eq!(raw_entry(input, "info"), Some(&b"d1:b0:1:a0:e"[..]));
        assert_eq!(raw_entry(input, "none"), None);
    }

    #[test]
    fn hostile_input_is_refused() {
        for input in [
            &b""[..],
            b"i1e",
            b"d",
            b"d1:a",
            b"d1:a5:abce",
            b"d-1:ae",
            b"d1:ai99999999999999999999ee",
            b"d99999999999999999999:ae",
            b"d9223372036854775807:ae",
            b"d1:aiee",
            b"d1:ai 1ee",
        ] {
            assert_eq!(parse(input), None, "{}", String::from_utf8_lossy(input));
        }
        let deep = [&b"d1:a"[..], &b"l".repeat(100_000)].concat();
        assert_eq!(parse(&deep), None);
        let many = [&b"d1:al"[..], &b"le".repeat(MAX_VALUES + 1), b"ee"].concat();
        assert_eq!(parse(&many), None);
    }
}
