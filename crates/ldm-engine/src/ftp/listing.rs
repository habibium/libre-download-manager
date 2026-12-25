//! What is in a folder, as a web page that leads to the files.

use std::fmt::Write;

const MAX_ENTRIES: usize = 10_000;

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Entry {
    /// As the server writes it, which need not be UTF-8.
    pub name: Vec<u8>,
    pub is_folder: bool,
}

/// `is_exact` for the answer to `MLSD`, whose form is settled by RFC 3659.
pub(super) fn parse(listing: &[u8], is_exact: bool) -> Vec<Entry> {
    let lines = listing.split(|&byte| byte == b'\n').map(|line| line.strip_suffix(b"\r").unwrap_or(line));
    let entries =
        lines.filter_map(|line| if is_exact { exact(line) } else { unix(line).or_else(|| dos(line)) });
    let is_inside = |entry: &Entry| {
        !matches!(&*entry.name, b"" | b"." | b"..")
            && !entry.name.iter().any(|byte| matches!(byte, b'/' | b'\r' | 0))
    };
    entries.filter(is_inside).take(MAX_ENTRIES).collect()
}

/// `type=file;size=5;modify=20240101000000; name`
fn exact(line: &[u8]) -> Option<Entry> {
    let space = line.iter().position(|&byte| byte == b' ')?;
    let facts = String::from_utf8_lossy(&line[..space]).to_ascii_lowercase();
    let kind = facts.split(';').find_map(|fact| fact.strip_prefix("type="))?;
    let is_folder = match kind {
        "dir" => true,
        "cdir" | "pdir" => return None,
        _ => false,
    };
    Some(Entry { name: line[space + 1..].to_vec(), is_folder })
}

/// `-rw-r--r-- 1 owner group 12345 Jan 31 12:00 name`, as `ls -l` writes it. Some leave out the group.
fn unix(line: &[u8]) -> Option<Entry> {
    let kind = *line.first().filter(|kind| b"-dl".contains(kind))?;
    if line.len() < 10 || !line[1..10].iter().all(|byte| b"rwxsStT-".contains(byte)) {
        return None;
    }
    let mut fields = Fields { line, position: 0 };
    let mut before: Option<&[u8]> = None;
    // The date is the only fixed point: a month behind the size, a day, and a time or year.
    for _ in 0..9 {
        let field = fields.next()?;
        let is_size = before.is_some_and(|size| size.iter().all(u8::is_ascii_digit));
        if is_size && is_month(field) {
            fields.next()?;
            fields.next()?;
            // Further spaces belong to the name.
            let name = line.get(fields.position + 1..)?;
            let name = match kind {
                b'l' => name.windows(4).position(|window| window == b" -> ").map_or(name, |end| &name[..end]),
                _ => name,
            };
            return Some(Entry { name: name.to_vec(), is_folder: kind == b'd' });
        }
        before = Some(field);
    }
    None
}

fn is_month(field: &[u8]) -> bool {
    const MONTHS: [&str; 12] =
        ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
    MONTHS.iter().any(|month| field.eq_ignore_ascii_case(month.as_bytes()))
}

/// `01-31-24  12:00PM       <DIR>          name`
fn dos(line: &[u8]) -> Option<Entry> {
    let mut fields = Fields { line, position: 0 };
    let (date, time, size) = (fields.next()?, fields.next()?, fields.next()?);
    let is_date =
        matches!(date.len(), 8 | 10) && date.iter().all(|byte| byte.is_ascii_digit() || *byte == b'-');
    let is_folder = size == b"<DIR>";
    if !is_date || !time.contains(&b':') || !is_folder && !size.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let name = &line[fields.position..];
    let start = if is_folder { name.iter().position(|&byte| byte != b' ')? } else { 1 };
    Some(Entry { name: name.get(start..)?.to_vec(), is_folder })
}

struct Fields<'a> {
    line: &'a [u8],
    position: usize,
}

impl<'a> Iterator for Fields<'a> {
    type Item = &'a [u8];

    fn next(&mut self) -> Option<&'a [u8]> {
        let start = self.position + self.line[self.position..].iter().position(|&byte| byte != b' ')?;
        let length = self.line[start..].iter().position(|&byte| byte == b' ');
        self.position = start + length.unwrap_or(self.line.len() - start);
        Some(&self.line[start..self.position])
    }
}

/// The addresses are relative, and hold the names byte by byte.
pub(super) fn page(folder: &str, entries: &[Entry]) -> String {
    let mut page = format!("<!DOCTYPE html>\n<title>{}</title>\n", escaped(folder));
    for Entry { name, is_folder } in entries {
        let slash = if *is_folder { "/" } else { "" };
        // The dot keeps names with a colon from being taken for a scheme.
        let _ = writeln!(
            page,
            "<a href=\"./{}{slash}\">{}{slash}</a><br>",
            super::percent_encode(name),
            escaped(&super::text(name))
        );
    }
    page
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(listing: &str, is_exact: bool) -> Vec<(String, bool)> {
        let entries = parse(listing.as_bytes(), is_exact);
        entries.into_iter().map(|entry| (super::super::text(&entry.name), entry.is_folder)).collect()
    }

    #[test]
    fn lists_of_unix() {
        let listing = "total 5\r\n\
            drwxr-xr-x   2 ftp      ftp          4096 Jan 31  2024 folder\r\n\
            -rw-r--r--   1 ftp      ftp         12345 Jan 31 12:00 a file.zip\r\n\
            -rw-r--r--   1 ftp                  12345 Feb  1 12:00  two spaces\r\n\
            lrwxrwxrwx   1 0        0               9 Mar  3  2020 link -> ../target\r\n\
            drwxr-xr-x   2 ftp      ftp          4096 Jan 31  2024 .\r\n\
            drwxr-xr-x   2 ftp      ftp          4096 Jan 31  2024 ..\r\n\
            -rw-r--r--   1 ftp      ftp             1 Jan 31  2024 ../../evil\r\n\
            something else\r\n";
        let expected = [("folder", true), ("a file.zip", false), (" two spaces", false), ("link", false)];
        assert_eq!(names(listing, false), expected.map(|(name, kind)| (name.to_owned(), kind)));
    }

    #[test]
    fn lists_of_windows() {
        let listing = "01-31-24  12:00PM       <DIR>          My Folder\n01-31-2024  12:00PM            12345 a b.zip\n";
        assert_eq!(names(listing, false), [("My Folder".to_owned(), true), ("a b.zip".to_owned(), false)]);
    }

    #[test]
    fn exact_lists() {
        let listing = "type=cdir;modify=20240101000000; /pub\r\nType=dir;UNIX.mode=0755; sub\r\n\
            type=file;size=5; a b.zip\r\nsize=5; no type\r\n\r\n";
        assert_eq!(names(listing, true), [("sub".to_owned(), true), ("a b.zip".to_owned(), false)]);
    }

    #[test]
    fn names_that_are_no_text() {
        let entries = parse(b"type=file; caf\xe9 <b>&.txt\n", true);
        let page = page("/x", &entries);
        assert!(page.contains("href=\"./caf%E9%20%3Cb%3E%26.txt\">café &lt;b&gt;&amp;.txt<"), "{page}");
        for nonsense in [&b"\0\0\0"[..], b"-", b"-rw-r--r--", b"d         ", b"- 1 Jan", b"01-01-24", b" "] {
            parse(nonsense, false);
            parse(nonsense, true);
        }
    }
}
