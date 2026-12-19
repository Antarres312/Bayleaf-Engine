//! The network for plugins (`docs/plugins.md`, "The network"): the HTTP requests a plugin makes
//! through `Ctx::fetch`, built in or isolated, go through [`Net::fetch`], which lets one go only
//! when the person granted the plugin the network, the project lists the request's host for it,
//! and the call may wait for an answer (a command or an importer; not a system or geometry, where a
//! frame would wait). Redirects are not followed, so a request never ends at a host the project
//! does not list.
//!
//! The requests themselves are made by the engine's `network` feature (the editor and the command
//! line have it); a program built without it, and a game in a browser, refuse them, saying so.

use bayleaf_plugin_api::net::{self, Request, Response};

/// Why a system or geometry cannot reach the network.
pub(crate) const CLOSED_IN_FRAMES: &str =
    "systems and geometry do not reach the network, as a frame would wait for its answer; fetch from one of the plugin's commands";

/// How a plugin may reach the network for one call.
#[derive(Clone, Debug, Default)]
pub(crate) struct Net {
    /// Whether the person granted it the network.
    pub granted: bool,
    /// The hosts the project lists for it.
    pub hosts: Vec<String>,
    /// Why this call cannot wait for the network, when it cannot.
    pub closed: Option<&'static str>,
}

impl Net {
    /// Makes `request` when it may go, and answers what came back; else why not.
    pub fn fetch(&self, request: &Request) -> Result<Response, String> {
        let target = request.check()?;
        if let Some(why) = net::refused(self.granted, &self.hosts, &target) {
            return Err(why);
        }
        if let Some(why) = self.closed {
            return Err(why.to_owned());
        }
        send(request)
    }
}

/// Whether this program can make requests at all, and why not.
pub(crate) fn available() -> Result<(), &'static str> {
    if cfg!(target_arch = "wasm32") {
        Err("a game in a browser does not give plugins the network yet")
    } else if cfg!(feature = "network") {
        Ok(())
    } else {
        Err("this program was built without the network (the engine's network feature)")
    }
}

#[cfg(not(all(feature = "network", not(target_arch = "wasm32"))))]
fn send(_: &Request) -> Result<Response, String> {
    Err(available().err().unwrap_or("this program cannot reach the network").to_owned())
}

/// Seconds a request may take, from connecting to its last byte.
#[cfg(all(feature = "network", not(target_arch = "wasm32")))]
const TIMEOUT: u64 = 30;

#[cfg(all(feature = "network", not(target_arch = "wasm32")))]
fn send(request: &Request) -> Result<Response, String> {
    use std::sync::OnceLock;
    use std::time::Duration;
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    let agent = AGENT.get_or_init(|| {
        ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(TIMEOUT)))
            .max_redirects(0)
            .http_status_as_error(false)
            .user_agent(concat!("bayleaf-engine/", env!("CARGO_PKG_VERSION")))
            .build()
            .into()
    });
    let mut built = ureq::http::Request::builder().method(request.method.as_str()).uri(request.url.as_str());
    for (name, value) in &request.headers {
        built = built.header(name.as_str(), value.as_str());
    }
    let built = built.body(request.body.clone()).map_err(|e| format!("{}: the request does not read: {e}", request.logged()))?;
    let mut answer = agent.run(built).map_err(|e| format!("{}: {e}", request.logged()))?;
    let status = answer.status().as_u16();
    let headers = answer.headers().iter().filter_map(|(name, value)| Some((name.as_str().to_ascii_lowercase(), value.to_str().ok()?.to_owned()))).collect();
    let body = if request.method == "HEAD" {
        Vec::new()
    } else {
        answer
            .body_mut()
            .with_config()
            .limit(net::MAX_ANSWER as u64)
            .read_to_vec()
            .map_err(|e| format!("{}: its answer could not be read (at most {} MB): {e}", request.logged(), net::MAX_ANSWER >> 20))?
    };
    Ok(Response { status, headers, body })
}

#[cfg(test)]
mod tests {
    use bayleaf_plugin_api::net::Request;

    use super::{CLOSED_IN_FRAMES, Net};

    #[test]
    fn a_request_goes_only_when_granted_to_a_listed_host_from_a_call_that_may_wait() {
        let request = Request::get("https://api.example.com/speeds?key=never-logged");
        let refused = |net: Net| net.fetch(&request).unwrap_err();
        assert!(refused(Net::default()).contains("not granted"));
        assert!(refused(Net { granted: true, ..Net::default() }).contains("no hosts"));
        assert!(refused(Net { granted: true, hosts: vec!["other.example.com".to_owned()], closed: None }).contains("not one of the hosts"));
        let listed = || Net { granted: true, hosts: vec!["api.example.com".to_owned()], closed: None };
        assert_eq!(refused(Net { closed: Some(CLOSED_IN_FRAMES), ..listed() }), CLOSED_IN_FRAMES);
        // A request that may go leaves only when this program can make it; without the network
        // feature it is refused saying so (with it, the engine's tests make one to a local server).
        if super::available().is_err() {
            assert!(refused(listed()).contains("without the network"));
        }
    }
}
