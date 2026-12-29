//! Many addresses in one: `[001-120]`, `[1-9:2]`, `[a-f]` and `{jpg,png}`.

/// Whatever is in brackets and is no pattern stays as it is, such as an address of IPv6. `None` if all of them
/// together may be longer than `room`.
pub(super) fn expand(text: &str, limit: usize, room: usize) -> Option<Vec<String>> {
    let pieces = pieces(text);
    let counts: Vec<usize> = pieces.iter().map(Piece::len).collect();
    let total = counts.iter().fold(1_usize, |total, &count| total.saturating_mul(count));
    let longest: usize = pieces.iter().map(Piece::longest).sum();
    if total > 1 && longest.saturating_mul(total.min(limit)) > room {
        return None;
    }
    let addresses = (0..total.min(limit))
        .map(|number| {
            // The last pattern changes with every address, the first one least.
            let mut number = number;
            let mut parts: Vec<String> = pieces
                .iter()
                .zip(&counts)
                .rev()
                .map(|(piece, count)| {
                    let index = number % count;
                    number /= count;
                    piece.at(index)
                })
                .collect();
            parts.reverse();
            parts.concat()
        })
        .collect();
    Some(addresses)
}

const MAX_DIGITS: usize = 18;

enum Piece<'a> {
    Text(&'a str),
    Numbers { from: u64, step: u64, count: usize, falls: bool, width: usize },
    Letters { from: u8, step: u64, count: usize, falls: bool },
    Words(Vec<&'a str>),
}

impl Piece<'_> {
    fn len(&self) -> usize {
        match self {
            Self::Text(_) => 1,
            Self::Numbers { count, .. } | Self::Letters { count, .. } => *count,
            Self::Words(words) => words.len(),
        }
    }

    /// In bytes, at most.
    fn longest(&self) -> usize {
        match self {
            Self::Text(text) => text.len(),
            Self::Numbers { .. } => MAX_DIGITS,
            Self::Letters { .. } => 1,
            Self::Words(words) => words.iter().map(|word| word.len()).max().unwrap_or(0),
        }
    }

    fn at(&self, index: usize) -> String {
        let moved = |from: u64, step: u64, falls: bool| {
            let distance = index as u64 * step;
            if falls { from - distance } else { from + distance }
        };
        match self {
            Self::Text(text) => (*text).to_owned(),
            Self::Numbers { from, step, falls, width, .. } => {
                format!("{:0width$}", moved(*from, *step, *falls))
            }
            Self::Letters { from, step, falls, .. } => {
                char::from(moved((*from).into(), *step, *falls) as u8).to_string()
            }
            Self::Words(words) => words[index].to_owned(),
        }
    }
}

fn pieces(text: &str) -> Vec<Piece<'_>> {
    let mut pieces = Vec::new();
    let (mut plain, mut position) = (0, 0);
    while let Some(start) = text[position..].find(['[', '{']).map(|start| position + start) {
        let is_range = text.as_bytes()[start] == b'[';
        let closing = if is_range { ']' } else { '}' };
        let end = text[start + 1..].find(closing).map(|end| start + 1 + end);
        let pattern = end.and_then(|end| {
            let inside = &text[start + 1..end];
            let pattern = if is_range { range(inside) } else { words(inside) };
            pattern.map(|pattern| (pattern, end + 1))
        });
        match pattern {
            Some((pattern, end)) => {
                pieces.extend([Piece::Text(&text[plain..start]), pattern]);
                (plain, position) = (end, end);
            }
            None => position = start + 1,
        }
    }
    pieces.push(Piece::Text(&text[plain..]));
    pieces
}

fn range(inside: &str) -> Option<Piece<'_>> {
    let (range, step) = match inside.split_once(':') {
        Some((range, step)) => (range, step.parse().ok().filter(|&step: &u64| step > 0)?),
        None => (inside, 1),
    };
    let (from, to) = range.split_once('-')?;
    let count = |from: u64, to: u64| usize::try_from(from.abs_diff(to) / step).ok()?.checked_add(1);
    if let (&[from], &[to]) = (from.as_bytes(), to.as_bytes())
        && (from.is_ascii_lowercase() && to.is_ascii_lowercase()
            || from.is_ascii_uppercase() && to.is_ascii_uppercase())
    {
        return Some(Piece::Letters { from, step, count: count(from.into(), to.into())?, falls: from > to });
    }
    let is_number = |text: &str| {
        (1..=MAX_DIGITS).contains(&text.len()) && text.bytes().all(|digit| digit.is_ascii_digit())
    };
    if !is_number(from) || !is_number(to) {
        return None;
    }
    let width = if from.starts_with('0') || to.starts_with('0') { from.len() } else { 0 };
    let (from, to) = (from.parse().ok()?, to.parse().ok()?);
    Some(Piece::Numbers { from, step, count: count(from, to)?, falls: from > to, width })
}

fn words(inside: &str) -> Option<Piece<'_>> {
    let is_plain = |word: &&str| word.chars().all(|c| c.is_alphanumeric() || "-_.~%+/ ".contains(c));
    let words: Vec<&str> = inside.split(',').collect();
    (words.len() > 1 && words.iter().all(is_plain) && words.iter().any(|word| !word.is_empty()))
        .then_some(Piece::Words(words))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(text: &str) -> Vec<String> {
        expand(text, 10_000, usize::MAX).unwrap()
    }

    #[test]
    fn numbers_and_letters() {
        let many = all("http://a/[001-120].jpg");
        assert_eq!(
            (many.len(), many[0].as_str(), many[119].as_str()),
            (120, "http://a/001.jpg", "http://a/120.jpg")
        );
        assert_eq!(all("[8-11]"), ["8", "9", "10", "11"]);
        assert_eq!(all("[08-11]"), ["08", "09", "10", "11"]);
        assert_eq!(all("[1-9:2]"), ["1", "3", "5", "7", "9"]);
        assert_eq!(all("[1-6:2]"), ["1", "3", "5"]);
        assert_eq!(all("[3-1]"), ["3", "2", "1"]);
        assert_eq!(all("x[a-f:2]"), ["xa", "xc", "xe"]);
        assert_eq!(all("[C-A]"), ["C", "B", "A"]);
        assert_eq!(all("[5-5]"), ["5"]);
    }

    #[test]
    fn several_at_a_time() {
        assert_eq!(all("[1-2]{a,b}"), ["1a", "1b", "2a", "2b"]);
        assert_eq!(all("img{,_big}.{jpg,png}"), ["img.jpg", "img.png", "img_big.jpg", "img_big.png"]);
    }

    #[test]
    fn other_brackets_stay() {
        for text in [
            "http://[::1]/a",
            "http://[2001:db8::1]:8080/a",
            "http://[fe80::1-2]/a",
            "http://a/?x[]=1&y[0]=2",
            "http://a/[draft]",
            "http://a/[1-]",
            "http://a/[1-2:0]",
            "http://a/[a-F]",
            "http://a/[a-10]",
            "http://a/{550e8400-e29b}",
            "http://a/{a:1,b:2}",
            "http://a/{,}",
            "http://a/[1-3",
            "http://a/]1-3[",
            "http://a/[99999999999999999999-1]",
        ] {
            assert_eq!(all(text), [text]);
        }
        assert_eq!(all("http://[::1]/[1-2]"), ["http://[::1]/1", "http://[::1]/2"]);
    }

    #[test]
    fn there_is_an_end() {
        assert_eq!(all("[0-999999999999999999]").len(), 10_000);
        assert_eq!(all(&"[0-999999999999999999]".repeat(50)).len(), 10_000);
        assert_eq!(expand("[1-9]", 0, 100).unwrap().len(), 0);
        assert!(expand("[1-9]/a", 10, 200).is_some());
        assert!(expand("[1-9]/a", 10, 20).is_none());
        // Without a pattern, nothing is multiplied.
        assert_eq!(expand("http://a/b", 10, 2).unwrap(), ["http://a/b"]);
    }
}
