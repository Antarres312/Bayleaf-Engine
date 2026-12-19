//! The network, as a plugin reaches it (`docs/plugins.md`, "The network"): HTTP requests the engine
//! makes for the plugin, only to the hosts the project lists for it, and only once the person
//! granted it the network. Built in or isolated, a request goes through [`crate::Ctx::fetch`], so
//! both ways are checked the same.
//!
//! What the engine checks here, before a request leaves: the address is `http://` or `https://`
//! with a host the grant lists (`api.example.com`, `api.example.com:8443` for one port, or
//! `*.example.com` for its subdomains), no user name or password in it, a known method, and headers
//! the client does not set itself. Redirects are not followed (a redirect's answer comes back as it
//! is, with its `location` header), so a request never ends at a host the project did not list.

use serde::{Deserialize, Serialize};

/// Most hosts a grant lists.
pub const MAX_HOSTS: usize = 64;
/// Most headers a request sends.
pub const MAX_HEADERS: usize = 64;
/// Largest body a request sends.
pub const MAX_SEND: usize = 16 << 20;
/// Largest body an answer brings back.
pub const MAX_ANSWER: usize = 32 << 20;
/// Longest address.
pub const MAX_URL: usize = 4096;
/// The methods a request may use.
pub const METHODS: [&str; 6] = ["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE"];
/// Headers the client sets itself, which a request may not.
const OWN_HEADERS: [&str; 6] = ["host", "content-length", "transfer-encoding", "connection", "upgrade", "te"];

/// An HTTP request a plugin asks the engine to make.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Request {
    pub method: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub headers: Vec<(String, String)>,
    #[serde(skip)]
    pub body: Vec<u8>,
}

impl Request {
    /// A `GET` of `url`.
    pub fn get(url: &str) -> Self {
        Self { method: "GET".to_owned(), url: url.to_owned(), ..Self::default() }
    }

    /// A `POST` of `body` to `url`.
    pub fn post(url: &str, body: impl Into<Vec<u8>>) -> Self {
        Self { method: "POST".to_owned(), url: url.to_owned(), body: body.into(), ..Self::default() }
    }

    /// The same request with the method `method` (`PUT`, `PATCH`, `DELETE`, `HEAD`).
    pub fn method(mut self, method: &str) -> Self {
        method.clone_into(&mut self.method);
        self
    }

    /// The same request with the header `name: value` too.
    pub fn header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.to_owned(), value.to_owned()));
        self
    }

    /// The same request with `body`.
    pub fn body(mut self, body: impl Into<Vec<u8>>) -> Self {
        self.body = body.into();
        self
    }

    /// Checks what the request says, apart from its host: a known method, an address that reads,
    /// headers the client does not set itself, and sizes within the limits. Answers where it goes.
    pub fn check(&self) -> Result<Target, String> {
        if !METHODS.contains(&self.method.as_str()) {
            return Err(format!("{:?} is not a method a plugin's request may use ({})", self.method, METHODS.join(", ")));
        }
        let target = Target::parse(&self.url)?;
        if self.headers.len() > MAX_HEADERS {
            return Err(format!("a request sends at most {MAX_HEADERS} headers"));
        }
        for (name, value) in &self.headers {
            let token = !name.is_empty() && name.len() <= 256 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b));
            if !token {
                return Err(format!("{name:?} is not a header name"));
            }
            if OWN_HEADERS.contains(&name.to_ascii_lowercase().as_str()) {
                return Err(format!("the engine sets the {name} header itself"));
            }
            if value.len() > 8192 || value.chars().any(|c| c.is_control() && c != '\t') {
                return Err(format!("the {name} header's value is too long or holds control characters"));
            }
        }
        if self.body.len() > MAX_SEND {
            return Err(format!("a request sends at most {} MB", MAX_SEND >> 20));
        }
        Ok(target)
    }

    /// What the engine says of the request in its log: the method and the address without its
    /// query, so what a query carries (a key, say) never goes in a log.
    pub fn logged(&self) -> String {
        let shown = self.url.split(['?', '#']).next().unwrap_or_default();
        format!("{} {shown}", self.method)
    }
}

/// What came back.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Response {
    /// The HTTP status (200, 404, a redirect's 302).
    pub status: u16,
    /// The headers, names in lower case.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub headers: Vec<(String, String)>,
    #[serde(skip)]
    pub body: Vec<u8>,
}

impl Response {
    /// Whether the status is a success (200 to 299).
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// The first header `name` (any case).
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }

    /// The body as text, when it is UTF-8.
    pub fn text(&self) -> Result<&str, String> {
        std::str::from_utf8(&self.body).map_err(|_| "the answer is not text (UTF-8)".to_owned())
    }
}

/// Where a request goes: its scheme, host and port.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub https: bool,
    /// In lower case.
    pub host: String,
    pub port: u16,
}

impl Target {
    /// Reads where `url` goes: `http://` or `https://`, a host (a name or an IPv4 address), an
    /// optional port, then the path; no user name or password.
    pub fn parse(url: &str) -> Result<Self, String> {
        if url.len() > MAX_URL || url.chars().any(|c| c.is_control() || c == ' ') {
            return Err(format!("an address is at most {MAX_URL} characters, without spaces or control characters"));
        }
        let (https, rest) = if let Some(rest) = url.strip_prefix("https://") {
            (true, rest)
        } else if let Some(rest) = url.strip_prefix("http://") {
            (false, rest)
        } else {
            return Err(format!("{url:?} is not an http:// or https:// address"));
        };
        let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
        if authority.contains('@') {
            return Err("an address may not hold a user name or password; send them in a header".to_owned());
        }
        if authority.starts_with('[') {
            return Err("IPv6 addresses are not taken yet; use the host's name".to_owned());
        }
        let (host, port) = match authority.rsplit_once(':') {
            Some((host, port)) => (host, port.parse::<u16>().map_err(|_| format!("{port:?} is not a port"))?),
            None => (authority, if https { 443 } else { 80 }),
        };
        let host = host.to_ascii_lowercase();
        check_host_name(&host)?;
        Ok(Self { https, host, port })
    }

    /// Whether the host pattern `pattern` (as a grant lists it) takes this target.
    pub fn matches(&self, pattern: &str) -> bool {
        let pattern = pattern.to_ascii_lowercase();
        let (name, port) = match pattern.rsplit_once(':') {
            Some((name, port)) => (name, port.parse::<u16>().ok()),
            None => (pattern.as_str(), None),
        };
        let port_ok = port.map_or(self.port == if self.https { 443 } else { 80 }, |p| p == self.port);
        let name_ok = match name.strip_prefix("*.") {
            Some(domain) => self.host.len() > domain.len() + 1 && self.host.ends_with(domain) && self.host[..self.host.len() - domain.len()].ends_with('.'),
            None => self.host == name,
        };
        name_ok && port_ok
    }
}

/// Checks a host's name: letters, digits, `-` and `.`, in labels of 1 to 63.
fn check_host_name(host: &str) -> Result<(), String> {
    let ok = !host.is_empty()
        && host.len() <= 253
        && host.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        });
    if ok { Ok(()) } else { Err(format!("{host:?} is not a host's name")) }
}

/// Checks a host pattern as a manifest or a grant lists it: a host's name, `*.` and a domain for
/// its subdomains, and an optional `:port`.
pub fn check_pattern(pattern: &str) -> Result<(), String> {
    let (name, port) = match pattern.rsplit_once(':') {
        Some((name, port)) => (name, Some(port)),
        None => (pattern, None),
    };
    if let Some(port) = port
        && port.parse::<u16>().map_or(true, |p| p == 0)
    {
        return Err(format!("{pattern:?}: {port:?} is not a port"));
    }
    let name = name.strip_prefix("*.").unwrap_or(name);
    check_host_name(&name.to_ascii_lowercase())
        .map_err(|e| format!("{pattern:?}: {e} (a host is listed as api.example.com, api.example.com:8443 or *.example.com)"))?;
    if pattern.starts_with("*.") && !name.contains('.') {
        return Err(format!("{pattern:?}: * stands for subdomains of a domain with a dot (*.example.com)"));
    }
    Ok(())
}

/// Checks a list of host patterns.
pub fn check_hosts(hosts: &[String]) -> Result<(), String> {
    if hosts.len() > MAX_HOSTS {
        return Err(format!("at most {MAX_HOSTS} hosts are listed"));
    }
    hosts.iter().try_for_each(|h| check_pattern(h))
}

/// Why a request to `target` may not go, under a grant of `granted` (whether the person granted
/// the network) and `hosts`; `None` when it may.
pub fn refused(granted: bool, hosts: &[String], target: &Target) -> Option<String> {
    if !granted {
        return Some("the plugin was not granted the network (Project Settings > Modules)".to_owned());
    }
    if hosts.is_empty() {
        return Some("the project lists no hosts the plugin may reach (Project Settings > Modules > Plugins)".to_owned());
    }
    if !hosts.iter().any(|h| target.matches(h)) {
        let port = if target.port == if target.https { 443 } else { 80 } { String::new() } else { format!(":{}", target.port) };
        return Some(format!("{}{port} is not one of the hosts the project lists for the plugin ({})", target.host, hosts.join(", ")));
    }
    None
}

/// What crosses into an isolated plugin's sandbox for an answer: a 4-byte length, the status and
/// headers in the wire form, then the body.
pub fn pack(response: &Response) -> Vec<u8> {
    let head = crate::wire::encode(&serde_json::to_value(response).unwrap_or_default());
    let mut out = Vec::with_capacity(4 + head.len() + response.body.len());
    out.extend_from_slice(&u32::try_from(head.len()).unwrap_or(u32::MAX).to_le_bytes());
    out.extend_from_slice(&head);
    out.extend_from_slice(&response.body);
    out
}

/// An answer [`pack`] packed.
pub fn unpack(bytes: &[u8]) -> Result<Response, String> {
    let len = bytes.get(..4).and_then(|b| <[u8; 4]>::try_from(b).ok()).map(u32::from_le_bytes).ok_or("the answer is cut short")? as usize;
    let head = bytes.get(4..4 + len).ok_or("the answer is cut short")?;
    let mut response: Response = serde_json::from_value(crate::wire::decode(head)?).map_err(|e| format!("the answer does not read: {e}"))?;
    response.body = bytes[4 + len..].to_vec();
    Ok(response)
}

/// What crosses out of an isolated plugin's sandbox for a request: the method, address and headers
/// in the wire form (`body` goes on its own).
pub fn head(request: &Request) -> Vec<u8> {
    crate::wire::encode(&serde_json::to_value(request).unwrap_or_default())
}

/// A request from what [`head`] gave and its body.
pub fn request_from(head: &[u8], body: Vec<u8>) -> Result<Request, String> {
    let mut request: Request = serde_json::from_value(crate::wire::decode(head)?).map_err(|e| format!("the request does not read: {e}"))?;
    request.body = body;
    Ok(request)
}

#[cfg(test)]
mod tests {
    use super::{Request, Response, Target, check_pattern, pack, refused, unpack};

    #[test]
    fn requests_go_only_to_the_hosts_listed_and_never_with_what_the_client_sets() {
        let hosts = vec!["api.example.com".to_owned(), "*.tiles.example.org".to_owned(), "127.0.0.1:8080".to_owned()];
        for (url, allowed) in [
            ("https://api.example.com/v1/speeds?key=x", true),
            ("https://API.Example.com", true),
            ("http://api.example.com/", true),
            ("https://api.example.com:8443/", false),
            ("https://evil.com/?api.example.com", false),
            ("https://api.example.com.evil.com/", false),
            ("https://a.tiles.example.org/1/2.png", true),
            ("https://tiles.example.org/", false),
            ("https://xtiles.example.org/", false),
            ("http://127.0.0.1:8080/x", true),
            ("http://127.0.0.1/x", false),
        ] {
            let target = Target::parse(url).unwrap();
            assert_eq!(refused(true, &hosts, &target).is_none(), allowed, "{url}");
        }
        let target = Target::parse("https://api.example.com/").unwrap();
        assert!(refused(false, &hosts, &target).is_some_and(|why| why.contains("not granted")));
        assert!(refused(true, &[], &target).is_some_and(|why| why.contains("no hosts")));
        for bad in
            ["ftp://api.example.com", "https://user:secret@api.example.com/", "https://[::1]/", "api.example.com", "https://exa mple.com", "https://-a.com"]
        {
            assert!(Target::parse(bad).is_err(), "{bad}");
        }
        for bad in [
            Request::get("https://a.com").header("Host", "b.com"),
            Request::get("https://a.com").method("CONNECT"),
            Request::get("https://a.com").header("x", "a\nb"),
        ] {
            assert!(bad.check().is_err(), "{bad:?}");
        }
        assert_eq!(Request::get("https://a.com/p?key=secret").logged(), "GET https://a.com/p", "what a query carries stays out of logs");
        for bad in ["", "*", "*.com", "a..b", "a.com:0", "a.com:x", "https://a.com"] {
            assert!(check_pattern(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn an_answer_crosses_the_sandbox_whole() {
        let answer = Response { status: 302, headers: vec![("location".to_owned(), "https://b.com/".to_owned())], body: vec![0, 159, 255, 1] };
        assert_eq!(unpack(&pack(&answer)).unwrap(), answer);
        assert!(unpack(&[9, 0, 0]).is_err());
        let request = Request::post("https://a.com/x", vec![1, 2, 3]).header("content-type", "application/octet-stream");
        assert_eq!(super::request_from(&super::head(&request), request.body.clone()).unwrap(), request);
    }
}
