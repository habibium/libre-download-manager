//! `ldm add`, from its options to requests.

use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use ldm_ipc::Error as IpcError;
use ldm_ipc::protocol::Add;
use ldm_ipc::types::AddRequest;

use crate::args::{self, Text};
use crate::output::clean;
use crate::torrent::{self, Selection, Source};
use crate::{Error, connect, explain, follow, print_json};

/// Far above any real header, far below what could fill the memory.
const MAX_TEXT_BYTES: u64 = 256 * 1024;
const MAX_LIST_BYTES: u64 = 16 * 1024 * 1024;

/// Returns whether every link was added and, if followed, completed.
pub fn add(options: args::Add) -> Result<bool, Error> {
    let template = request_template(&options)?;
    let mut links = options.urls.clone();
    if let Some(list) = &options.list {
        links.extend(links_in(&read(list, MAX_LIST_BYTES)?));
        let single = options.output.is_some() || options.files.is_some() || options.checksum.is_some();
        if links.len() > 1 && (single || !options.mirrors.is_empty()) {
            let message = "--output, --checksum, --mirror and --files work with a single link";
            return Err(Error::Usage(message.into()));
        }
        if links.is_empty() {
            return Err(Error::Failed("the list holds no links".into()));
        }
    }

    let mut client = connect()?;
    let mut added = Vec::new();
    for link in &links {
        let failure = match torrent::source(link) {
            Ok(source) => match client.call::<Add>(with_source(template.clone(), source)) {
                Ok(info) => {
                    if !options.json {
                        let path = info.path();
                        writeln!(io::stdout(), "Added {}: {}", info.id, clean(&path.to_string_lossy()))?;
                    }
                    added.push(info);
                    continue;
                }
                Err(IpcError::Rpc(error)) => explain(&error),
                Err(error) => return Err(error.into()),
            },
            Err(message) => clean(&message),
        };
        eprintln!("ldm: {}: {failure}", clean(link));
    }
    if options.json {
        print_json(&mut io::stdout().lock(), &added)?;
    }
    let ids: Vec<_> = added.iter().map(|info| info.id).collect();
    let all_completed = !options.follow || ids.is_empty() || follow::follow(client, &ids)?;
    Ok(ids.len() == links.len() && all_completed)
}

pub fn with_source(request: AddRequest, source: Source) -> AddRequest {
    match source {
        Source::Link(url) => AddRequest { url, ..request },
        Source::Torrent(content) => AddRequest { torrent: Some(content), ..request },
    }
}

/// One per line. Lines that start with `#` are comments.
fn links_in(text: &str) -> Vec<String> {
    let mut links: Vec<String> = Vec::new();
    for line in text.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with('#')) {
        if !links.iter().any(|link| link == line) {
            links.push(line.to_owned());
        }
    }
    links
}

fn request_template(options: &args::Add) -> Result<AddRequest, Error> {
    let mut request = AddRequest {
        referrer: options.referer.clone(),
        user_agent: options.user_agent.clone(),
        connections: options.connections,
        speed_limit: options.limit,
        start_paused: options.paused,
        priority: options.priority,
        checksum: options.checksum.clone(),
        mirrors: options.mirrors.clone(),
        files: options.files.as_ref().and_then(Selection::indexes),
        ..AddRequest::default()
    };

    let mut directory = options.directory.clone();
    if let Some(output) = &options.output {
        let is_directory = output.to_string_lossy().ends_with(std::path::is_separator);
        let name = output.file_name().filter(|_| !is_directory);
        let name =
            name.ok_or_else(|| Error::Usage("--output needs a file name; use --dir for a directory".into()))?;
        let name = name.to_str().ok_or_else(|| Error::Usage("the file name is not valid UTF-8".into()))?;
        request.filename = Some(name.to_owned());
        if let Some(parent) = output.parent().filter(|parent| !parent.as_os_str().is_empty()) {
            directory = Some(directory.unwrap_or_default().join(parent));
        }
    }
    request.directory = directory.as_deref().map(absolute).transpose()?;

    for text in &options.headers {
        for line in read(text, MAX_TEXT_BYTES)?.lines().filter(|line| !line.trim().is_empty()) {
            let (name, value) = split_header(line)?;
            // The engine sends these only where they belong, unlike an extra header.
            match name.to_ascii_lowercase().as_str() {
                "cookie" => request.cookies = Some(value),
                "referer" => request.referrer = Some(value),
                "user-agent" => request.user_agent = Some(value),
                _ => request.headers.push((name, value)),
            }
        }
    }
    if let Some(cookie) = &options.cookie {
        request.cookies = Some(cookie_value(&read(cookie, MAX_TEXT_BYTES)?)?);
    }
    Ok(request)
}

fn split_header(line: &str) -> Result<(String, String), Error> {
    match line.split_once(':') {
        Some((name, value)) if !name.trim().is_empty() => Ok((name.trim().into(), value.trim().into())),
        // Does not repeat the text, which may be secret.
        _ => Err(Error::Usage("headers must look like 'Name: value'".into())),
    }
}

fn cookie_value(text: &str) -> Result<String, Error> {
    let text = text.trim();
    let is_header = text.get(..7).is_some_and(|start| start.eq_ignore_ascii_case("cookie:"));
    let value = if is_header { text[7..].trim() } else { text };
    if value.is_empty() || value.contains(['\n', '\r', '\t']) {
        return Err(Error::Usage("cookies must be a single line such as 'name=value; name2=value2'".into()));
    }
    Ok(value.to_owned())
}

fn read(text: &Text, limit: u64) -> Result<String, Error> {
    let (name, source): (String, Box<dyn Read>) = match text {
        Text::Inline(value) => return Ok(value.clone()),
        Text::Stdin => ("standard input".into(), Box::new(io::stdin())),
        Text::File(path) => {
            let name = path.display().to_string();
            let file = fs::File::open(path).map_err(|error| Error::Failed(format!("{name}: {error}")))?;
            (name, Box::new(file))
        }
    };
    let mut value = String::new();
    let size = source
        .take(limit + 1)
        .read_to_string(&mut value)
        .map_err(|error| Error::Failed(format!("{name}: {error}")))?;
    if size as u64 > limit {
        return Err(Error::Failed(format!("{name} is too large")));
    }
    Ok(value)
}

pub fn absolute(path: &Path) -> Result<PathBuf, Error> {
    if path.to_str().is_none() {
        return Err(Error::Usage("the directory name is not valid UTF-8".into()));
    }
    std::path::absolute(path).map_err(|error| Error::Failed(format!("{}: {error}", path.display())))
}

#[cfg(test)]
mod tests {
    use std::env;

    use super::*;

    fn template(options: args::Add) -> AddRequest {
        request_template(&options).unwrap_or_else(|error| panic!("{error}"))
    }

    #[test]
    fn output_may_contain_a_directory() {
        let cwd = env::current_dir().unwrap();
        let request = template(args::Add { output: Some("sub/a.iso".into()), ..args::Add::default() });
        assert_eq!(request.filename.as_deref(), Some("a.iso"));
        assert_eq!(request.directory, Some(cwd.join("sub")));

        let request = template(args::Add {
            directory: Some("/data".into()),
            output: Some("a.iso".into()),
            ..args::Add::default()
        });
        assert_eq!(request.directory, Some(std::path::absolute("/data").unwrap()));

        let request = template(args::Add { output: Some("a.iso".into()), ..args::Add::default() });
        assert_eq!(request.directory, None);

        let directory = args::Add { output: Some("sub/".into()), ..args::Add::default() };
        assert!(matches!(request_template(&directory), Err(Error::Usage(_))));
    }

    #[test]
    fn credentials_go_to_their_own_fields() {
        let inline = |text: &str| Text::Inline(text.into());
        let request = template(args::Add {
            headers: vec![inline("Cookie: a=1"), inline("X-Token: b: c"), inline("user-agent: UA")],
            ..args::Add::default()
        });
        assert_eq!(request.cookies.as_deref(), Some("a=1"));
        assert_eq!(request.user_agent.as_deref(), Some("UA"));
        assert_eq!(request.headers, [("X-Token".to_owned(), "b: c".to_owned())]);
    }

    #[test]
    fn cookies_are_one_line() {
        let value = |text| cookie_value(text).map_err(|error| error.to_string());
        assert_eq!(value("a=1; b=2\n").unwrap(), "a=1; b=2");
        assert_eq!(value("Cookie: a=1").unwrap(), "a=1");
        assert_eq!(value("é=1").unwrap(), "é=1");
        assert!(value("").is_err());
        assert!(
            value(".example.com\tTRUE\t/\tTRUE\t0\ta\tsecret").is_err_and(|error| !error.contains("secret"))
        );
    }

    #[test]
    fn malformed_headers_are_not_repeated() {
        assert!(split_header("topsecret").is_err_and(|error| !error.to_string().contains("topsecret")));
    }

    #[test]
    fn lists_hold_one_link_per_line() {
        let text = "# files\r\nhttps://e.com/a\r\n\n  my file.torrent \nhttps://e.com/a\n";
        assert_eq!(links_in(text), ["https://e.com/a", "my file.torrent"]);
    }

    #[test]
    fn files_are_counted_from_one() {
        let options = args::Add { files: Some(Selection::parse("1,3").unwrap()), ..args::Add::default() };
        assert_eq!(template(options).files, Some(vec![0, 2]));
        let options = args::Add { files: Some(Selection::All), ..args::Add::default() };
        assert_eq!(template(options).files, None);
    }
}
