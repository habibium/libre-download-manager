//! Proxies that say what they were asked for. The names of servers only exist in here.

use std::collections::HashMap;
use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, copy_bidirectional};
use tokio::net::{TcpListener, TcpStream};
use tokio::runtime::Runtime;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::ServerConfig;

use crate::auth::ServerLogin;

#[derive(Clone, Default)]
pub struct ProxyOptions {
    /// Speaks SOCKS5 instead of HTTP.
    pub is_socks: bool,
    pub login: Option<ServerLogin>,
    /// For a proxy that is reached over TLS.
    pub tls: Option<Arc<ServerConfig>>,
    /// Where `host:port` really is. Addresses that are not in here are used as they are.
    pub hosts: HashMap<String, SocketAddr>,
    /// Only passes on requests, and makes no connections.
    pub refuses_connect: bool,
}

pub struct ProxyServer {
    shared: Arc<Shared>,
    address: SocketAddr,
    runtime: Option<Runtime>,
}

struct Shared {
    options: Mutex<ProxyOptions>,
    asked: Mutex<Vec<String>>,
    logins: Mutex<Vec<String>>,
}

impl ProxyServer {
    pub fn start(options: ProxyOptions) -> Self {
        let runtime = crate::new_runtime();
        let (listener, address) = crate::listen();
        let shared = Arc::new(Shared {
            options: Mutex::new(options),
            asked: Mutex::default(),
            logins: Mutex::default(),
        });
        let server = shared.clone();
        runtime.spawn(async move {
            let listener = TcpListener::from_std(listener).unwrap();
            while let Ok((stream, _)) = listener.accept().await {
                let shared = server.clone();
                tokio::spawn(async move {
                    let tls = lock(&shared.options).tls.clone();
                    match tls {
                        Some(config) => {
                            let stream = TlsAcceptor::from(config).accept(stream).await?;
                            shared.serve(stream).await
                        }
                        None => shared.serve(stream).await,
                    }
                });
            }
        });
        Self { shared, address, runtime: Some(runtime) }
    }

    pub fn port(&self) -> u16 {
        self.address.port()
    }

    pub fn update(&self, change: impl FnOnce(&mut ProxyOptions)) {
        change(&mut lock(&self.shared.options));
    }

    /// What was sent to a proxy for HTTP to say who is asking.
    pub fn logins(&self) -> Vec<String> {
        lock(&self.shared.logins).clone()
    }

    /// `CONNECT host:port`, `SOCKS host:port` or `GET http://…`, in their order.
    pub fn asked(&self) -> Vec<String> {
        lock(&self.shared.asked).clone()
    }
}

impl Drop for ProxyServer {
    fn drop(&mut self) {
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

impl Shared {
    async fn serve(&self, stream: impl AsyncRead + AsyncWrite + Unpin) -> io::Result<()> {
        let options = lock(&self.options).clone();
        match options.is_socks {
            true => self.serve_socks(stream, options).await,
            false => self.serve_http(stream, options).await,
        }
    }

    async fn serve_http(
        &self,
        mut stream: impl AsyncRead + AsyncWrite + Unpin,
        options: ProxyOptions,
    ) -> io::Result<()> {
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            head.push(stream.read_u8().await?);
        }
        let head = String::from_utf8_lossy(&head).into_owned();
        let mut lines = head.trim_end().split("\r\n");
        let start: Vec<&str> = lines.next().unwrap_or_default().split(' ').collect();
        let [method, target, _] = start[..] else { return Ok(()) };
        lock(&self.asked).push(format!("{method} {target}"));
        let headers: Vec<(&str, &str)> = lines.filter_map(|line| line.split_once(": ")).collect();
        let login = headers.iter().find(|(name, _)| name.eq_ignore_ascii_case("proxy-authorization"));
        lock(&self.logins).extend(login.map(|(_, value)| value.to_string()));
        if let Some(wanted) = &options.login
            && !login.is_some_and(|(_, value)| wanted.admits(value, method))
        {
            let answer = format!(
                "HTTP/1.1 407 Proxy Authentication Required\r\nProxy-Authenticate: {}\r\nContent-Length: 0\r\n\
                 Connection: close\r\n\r\n",
                wanted.challenge()
            );
            return stream.write_all(answer.as_bytes()).await;
        }
        if method == "CONNECT" {
            if options.refuses_connect {
                return stream.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n").await;
            }
            let Ok(mut server) = options.connect(target).await else {
                return stream.write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n").await;
            };
            stream.write_all(b"HTTP/1.1 200 Connection established\r\nX-Proxy: test\r\n\r\n").await?;
            return copy_bidirectional(&mut stream, &mut server).await.map(drop);
        }
        let Some((scheme, rest)) = target.split_once("://") else {
            return stream.write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n").await;
        };
        let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
        let port = if scheme == "ftp" { 21 } else { 80 };
        let host = if host.contains(':') { host.to_owned() } else { format!("{host}:{port}") };
        let Ok(mut server) = options.connect(&host).await else {
            return stream.write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n").await;
        };
        let mut request = format!("{method} {path} HTTP/1.1\r\nConnection: close\r\n");
        for (name, value) in headers.iter().filter(|(name, _)| {
            !name.eq_ignore_ascii_case("proxy-authorization") && !name.eq_ignore_ascii_case("connection")
        }) {
            request += &format!("{name}: {value}\r\n");
        }
        server.write_all(format!("{request}\r\n").as_bytes()).await?;
        copy_bidirectional(&mut stream, &mut server).await.map(drop)
    }

    async fn serve_socks(
        &self,
        mut stream: impl AsyncRead + AsyncWrite + Unpin,
        options: ProxyOptions,
    ) -> io::Result<()> {
        let mut start = [0; 2];
        stream.read_exact(&mut start).await?;
        let mut methods = vec![0; start[1].into()];
        stream.read_exact(&mut methods).await?;
        let wanted = u8::from(options.login.is_some()) * 2;
        if !methods.contains(&wanted) {
            return stream.write_all(&[5, 0xff]).await;
        }
        stream.write_all(&[5, wanted]).await?;
        if let Some(login) = &options.login {
            let _version = stream.read_u8().await?;
            let mut parts = [String::new(), String::new()];
            for part in &mut parts {
                let mut text = vec![0; stream.read_u8().await?.into()];
                stream.read_exact(&mut text).await?;
                *part = String::from_utf8_lossy(&text).into_owned();
            }
            let is_right = parts == [login.username.clone(), login.password.clone()];
            stream.write_all(&[1, u8::from(!is_right)]).await?;
            if !is_right {
                return Ok(());
            }
        }
        let mut request = [0; 4];
        stream.read_exact(&mut request).await?;
        let host = match request[3] {
            1 => {
                let mut ip = [0; 4];
                stream.read_exact(&mut ip).await?;
                Ipv4Addr::from(ip).to_string()
            }
            3 => {
                let mut name = vec![0; stream.read_u8().await?.into()];
                stream.read_exact(&mut name).await?;
                String::from_utf8_lossy(&name).into_owned()
            }
            _ => return stream.write_all(&[5, 8, 0, 1, 0, 0, 0, 0, 0, 0]).await,
        };
        let target = format!("{host}:{}", stream.read_u16().await?);
        lock(&self.asked).push(format!("SOCKS {target}"));
        match options.connect(&target).await {
            Ok(mut server) => {
                stream.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
                copy_bidirectional(&mut stream, &mut server).await.map(drop)
            }
            Err(_) => stream.write_all(&[5, 5, 0, 1, 0, 0, 0, 0, 0, 0]).await,
        }
    }
}

impl ProxyOptions {
    async fn connect(&self, target: &str) -> io::Result<TcpStream> {
        // The ports of data connections are not known before, so a host may stand for all of them.
        let (host, port) = target.rsplit_once(':').unwrap_or((target, "80"));
        let any =
            self.hosts.get(host).map(|address| SocketAddr::new(address.ip(), port.parse().unwrap_or(0)));
        match self.hosts.get(target).copied().or(any).or(target.parse().ok()) {
            Some(address) => TcpStream::connect(address).await,
            None => Err(io::ErrorKind::NotFound.into()),
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
