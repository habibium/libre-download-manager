//! The `Link` header (RFC 8288), as far as it tells about mirrors (RFC 6249).

pub(crate) struct Link {
    pub target: String,
    relations: String,
    media_type: String,
    /// The lower the better.
    pub priority: u32,
}

impl Link {
    pub fn is_duplicate(&self) -> bool {
        self.has_relation("duplicate")
    }

    pub fn is_metalink(&self) -> bool {
        self.has_relation("describedby")
            && matches!(self.media_type.as_str(), "application/metalink4+xml" | "application/metalink+xml")
    }

    fn has_relation(&self, wanted: &str) -> bool {
        self.relations.split_ascii_whitespace().any(|relation| relation.eq_ignore_ascii_case(wanted))
    }
}

/// All links in one header value. Skips what it does not understand.
pub(crate) fn parse(value: &str) -> Vec<Link> {
    let mut links = Vec::new();
    let mut rest = value;
    while let Some((target, after)) = rest.split_once('<').and_then(|(_, rest)| rest.split_once('>')) {
        let end = end_of_link(after);
        let mut link = Link {
            target: target.trim().to_owned(),
            relations: String::new(),
            media_type: String::new(),
            priority: u32::MAX,
        };
        for parameter in split_outside_quotes(&after[..end], ';') {
            let Some((name, value)) = parameter.split_once('=') else { continue };
            let value = value.trim().trim_matches('"');
            match name.trim().to_ascii_lowercase().as_str() {
                "rel" => link.relations = value.to_owned(),
                "type" => link.media_type = value.to_ascii_lowercase(),
                "pri" => link.priority = value.parse().unwrap_or(u32::MAX),
                _ => {}
            }
        }
        links.push(link);
        rest = &after[end..];
    }
    links
}

fn end_of_link(text: &str) -> usize {
    split_outside_quotes(text, ',').next().map_or(text.len(), str::len)
}

fn split_outside_quotes(text: &str, separator: char) -> impl Iterator<Item = &str> {
    let mut is_quoted = false;
    text.split(move |c| {
        is_quoted ^= c == '"';
        c == separator && !is_quoted
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_mirrorbrain_sends() {
        let links = parse(
            "<http://a.example/f.iso.meta4>; rel=describedby; type=\"application/metalink4+xml\", \
             <https://b.example/x,y;z/f.iso>; rel=duplicate; pri=2; geo=de,\
             <https://c.example/f.iso>;rel=\"Duplicate other\";title=\"a, <b>; pri=9\" ; pri=1",
        );
        let targets: Vec<_> = links.iter().map(|link| link.target.as_str()).collect();
        assert_eq!(
            targets,
            ["http://a.example/f.iso.meta4", "https://b.example/x,y;z/f.iso", "https://c.example/f.iso"]
        );
        assert!(links[0].is_metalink() && !links[0].is_duplicate());
        assert!(links[1].is_duplicate() && links[2].is_duplicate());
        assert_eq!([links[0].priority, links[1].priority, links[2].priority], [u32::MAX, 2, 1]);
    }

    #[test]
    fn nonsense_is_skipped() {
        assert!(parse("").is_empty());
        assert!(parse("https://a.example/").is_empty());
        assert!(parse("<https://a.example/").is_empty());
        let links = parse("<https://a.example/>, <>; rel, <x>; pri=many; rel=\"next");
        assert_eq!(links.len(), 3);
        assert!(links.iter().all(|link| !link.is_duplicate() && !link.is_metalink()));
    }
}
