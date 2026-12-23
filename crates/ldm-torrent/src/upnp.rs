//! Asks the router to let connections from outside through (UPnP IGD). Only if the user wants that.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use ldm_engine::{Request, Route, Transport};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpStream, UdpSocket};
use tokio::time::{Instant, timeout, timeout_at};
use url::Url;

use crate::CLIENT;
use crate::address::is_local;

const GROUP: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(239, 255, 255, 250)), 1900);
const SEARCH_TIME: Duration = Duration::from_secs(3);
const TIMEOUT: Duration = Duration::from_secs(5);
/// Ends by itself if we cannot say goodbye.
const LEASE: Duration = Duration::from_secs(60 * 60);
const MAX_ANSWER: usize = 256 * 1024;
const SERVICES: [&str; 2] = ["WANIPConnection", "WANPPPConnection"];

#[derive(Debug, Clone, PartialEq, Eq)]
struct Router {
    control: Url,
    service: String,
    /// Our address in its network.
    own: IpAddr,
}

/// Keeps the port open until dropped.
pub struct OpenPort {
    router: Router,
    port: u16,
}

impl Drop for OpenPort {
    fn drop(&mut self) {
        let (router, port) = (self.router.clone(), self.port);
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                for protocol in ["TCP", "UDP"] {
                    let _ = router.close(protocol, port).await;
                }
            });
        }
    }
}

/// Runs until dropped. Routers forget, and networks change.
pub async fn keep_open(transport: Arc<dyn Transport>, port: u16) {
    let mut open: Option<OpenPort> = None;
    loop {
        if open.is_none()
            && let Some(router) = find(&transport).await
        {
            open = Some(OpenPort { router, port });
        }
        if let Some(OpenPort { router, .. }) = &open {
            let results = [router.open("TCP", port).await, router.open("UDP", port).await];
            if results.contains(&Err(())) {
                open = None;
            }
        }
        tokio::time::sleep(LEASE / 2).await;
    }
}

async fn find(transport: &Arc<dyn Transport>) -> Option<Router> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).await.ok()?;
    for version in [1, 2] {
        let search = format!(
            "M-SEARCH * HTTP/1.1\r\nHOST: {GROUP}\r\nMAN: \"ssdp:discover\"\r\nMX: 2\r\n\
             ST: urn:schemas-upnp-org:device:InternetGatewayDevice:{version}\r\n\r\n"
        );
        socket.send_to(search.as_bytes(), GROUP).await.ok()?;
    }
    let end = Instant::now() + SEARCH_TIME;
    let mut buffer = vec![0; 2048];
    while let Ok(received) = timeout_at(end, socket.recv_from(&mut buffer)).await {
        let Ok((length, from)) = received else { continue };
        let Some(location) = location(&buffer[..length], from.ip()) else { continue };
        if let Some(router) = describe(transport, location).await {
            return Some(router);
        }
    }
    None
}

/// Only what the router says about itself.
pub fn location(answer: &[u8], from: IpAddr) -> Option<Url> {
    let text = std::str::from_utf8(answer).ok()?;
    let mut headers = text.lines().filter_map(|line| line.split_once(':'));
    let (_, location) = headers.find(|(name, _)| name.eq_ignore_ascii_case("location"))?;
    let url = Url::parse(location.trim()).ok()?;
    let host: IpAddr = url.host_str()?.parse().ok()?;
    (url.scheme() == "http" && host == from && is_local(host)).then_some(url)
}

async fn describe(transport: &Arc<dyn Transport>, location: Url) -> Option<Router> {
    let host = location.host_str()?.to_owned();
    let headers = vec![("User-Agent".into(), CLIENT.into())];
    let route = Route { public_redirects: true, ..Route::default() };
    let request = Request { url: location.to_string(), headers, route };
    let description =
        timeout(TIMEOUT, async { transport.get(request).await.ok()?.read_all(MAX_ANSWER).await.ok() });
    let description = String::from_utf8_lossy(&description.await.ok()??).into_owned();
    let (service, control) = service(&description)?;
    let control =
        location.join(&control).ok().filter(|url| url.host_str() == Some(&host) && url.scheme() == "http")?;
    let route = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).await.ok()?;
    route.connect((host.as_str(), control.port_or_known_default()?)).await.ok()?;
    Some(Router { control, service, own: route.local_addr().ok()?.ip() })
}

/// The kind of the service that opens ports, and its address.
pub fn service(description: &str) -> Option<(String, String)> {
    description.split("<service>").skip(1).find_map(|service| {
        let service = service.split("</service>").next()?;
        let kind = element(service, "serviceType")?;
        let is_right = SERVICES.iter().any(|name| kind.contains(&format!(":service:{name}:")));
        let is_plain = kind.chars().all(|c| c.is_ascii_alphanumeric() || ":-._".contains(c));
        (is_right && is_plain).then_some(())?;
        Some((kind.to_owned(), element(service, "controlURL")?.replace("&amp;", "&")))
    })
}

fn element<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
    let start = xml.find(&format!("<{name}>"))? + name.len() + 2;
    let length = xml[start..].find(&format!("</{name}>"))?;
    Some(xml[start..start + length].trim())
}

impl Router {
    async fn open(&self, protocol: &str, port: u16) -> Result<(), ()> {
        let request = |lease: u64| {
            format!(
                "<NewRemoteHost></NewRemoteHost><NewExternalPort>{port}</NewExternalPort>\
                 <NewProtocol>{protocol}</NewProtocol><NewInternalPort>{port}</NewInternalPort>\
                 <NewInternalClient>{}</NewInternalClient><NewEnabled>1</NewEnabled>\
                 <NewPortMappingDescription>Libre Download Manager</NewPortMappingDescription>\
                 <NewLeaseDuration>{lease}</NewLeaseDuration>",
                self.own
            )
        };
        match self.call("AddPortMapping", &request(LEASE.as_secs())).await {
            Some((200, _)) => Ok(()),
            // Some routers only know permanent entries.
            Some((_, answer)) if element(&answer, "errorCode") == Some("725") => {
                match self.call("AddPortMapping", &request(0)).await {
                    Some((200, _)) => Ok(()),
                    _ => Err(()),
                }
            }
            _ => Err(()),
        }
    }

    async fn close(&self, protocol: &str, port: u16) -> Option<()> {
        let request = format!(
            "<NewRemoteHost></NewRemoteHost><NewExternalPort>{port}</NewExternalPort><NewProtocol>{protocol}</NewProtocol>"
        );
        self.call("DeletePortMapping", &request).await.map(|_| ())
    }

    /// Routers answer in one piece and close the connection, so this needs no more of HTTP.
    async fn call(&self, action: &str, arguments: &str) -> Option<(u16, String)> {
        let body = format!(
            "<?xml version=\"1.0\"?><s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" \
             s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\"><s:Body>\
             <u:{action} xmlns:u=\"{0}\">{arguments}</u:{action}></s:Body></s:Envelope>",
            self.service
        );
        let (host, port) = (self.control.host_str()?, self.control.port_or_known_default()?);
        let target = &self.control[url::Position::BeforePath..url::Position::AfterQuery];
        let request = format!(
            "POST {target} HTTP/1.1\r\nHost: {host}:{port}\r\nUser-Agent: {CLIENT}\r\nConnection: close\r\n\
             Content-Type: text/xml; charset=\"utf-8\"\r\nSOAPAction: \"{}#{action}\"\r\nContent-Length: {}\r\n\r\n{body}",
            self.service,
            body.len()
        );
        let exchange = async {
            let mut stream = TcpStream::connect((host, port)).await.ok()?;
            stream.write_all(request.as_bytes()).await.ok()?;
            let mut answer = Vec::new();
            stream.take(MAX_ANSWER as u64).read_to_end(&mut answer).await.ok()?;
            Some(String::from_utf8_lossy(&answer).into_owned())
        };
        let answer = timeout(TIMEOUT, exchange).await.ok()??;
        let status = answer.split(' ').nth(1)?.parse().ok()?;
        Some((status, answer))
    }
}

#[cfg(test)]
mod tests {
    use tokio::net::TcpListener;

    use super::*;

    const DESCRIPTION: &str = "<root><device><serviceList><service>\
        <serviceType>urn:schemas-upnp-org:service:Layer3Forwarding:1</serviceType><controlURL>/no</controlURL></service>\
        <service><serviceType>urn:schemas-upnp-org:service:WANIPConnection:1</serviceType>\
        <controlURL>/ctl?a=1&amp;b=2</controlURL></service></serviceList></device></root>";

    #[test]
    fn descriptions_are_read() {
        let (kind, control) = service(DESCRIPTION).unwrap();
        assert_eq!(
            (kind.as_str(), control.as_str()),
            ("urn:schemas-upnp-org:service:WANIPConnection:1", "/ctl?a=1&b=2")
        );
        assert_eq!(service("<service><serviceType>x</serviceType></service>"), None);
        assert_eq!(service("<html>"), None);
    }

    #[test]
    fn only_routers_in_the_own_network_count() {
        let answer = |url: &str| format!("HTTP/1.1 200 OK\r\nST: x\r\nLocation: {url}\r\n\r\n").into_bytes();
        let router = "192.168.1.1".parse().unwrap();
        assert!(location(&answer("http://192.168.1.1:5000/d.xml"), router).is_some());
        assert!(location(&answer("http://192.168.1.2:5000/d.xml"), router).is_none());
        assert!(location(&answer("https://192.168.1.1/d.xml"), router).is_none());
        assert!(location(&answer("http://8.8.8.8/d.xml"), "8.8.8.8".parse().unwrap()).is_none());
        assert!(location(b"\xff", router).is_none());
    }

    #[tokio::test]
    async fn ports_are_opened_for_good_if_there_is_no_other_way() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let control = Url::parse(&format!("http://{}/ctl", listener.local_addr().unwrap())).unwrap();
        let router = Router {
            control,
            service: "urn:schemas-upnp-org:service:WANIPConnection:1".into(),
            own: "192.168.1.5".parse().unwrap(),
        };
        let server = tokio::spawn(async move {
            let mut seen = Vec::new();
            for answer in ["HTTP/1.1 500 X\r\n\r\n<errorCode>725</errorCode>", "HTTP/1.1 200 OK\r\n\r\n"] {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut buffer = vec![0; 8192];
                let length = stream.read(&mut buffer).await.unwrap();
                seen.push(String::from_utf8_lossy(&buffer[..length]).into_owned());
                stream.write_all(answer.as_bytes()).await.unwrap();
            }
            seen
        });
        assert_eq!(router.open("TCP", 6881).await, Ok(()));
        let seen = server.await.unwrap();
        assert!(seen[0].starts_with("POST /ctl HTTP/1.1\r\n") && seen[0].contains("<NewLeaseDuration>3600<"));
        assert!(seen[0].contains("WANIPConnection:1#AddPortMapping\""));
        assert!(
            seen[1].contains("<NewLeaseDuration>0<") && seen[1].contains("<NewInternalClient>192.168.1.5<")
        );
    }
}
