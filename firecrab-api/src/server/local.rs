use std::collections::HashSet;
use std::net::{Ipv4Addr, Ipv6Addr};

use axum::extract::Request;
use axum::http::{HeaderValue, Method, Uri, header, uri::Authority};

use crate::error::AppError;

/// Set only by the loopback listener. TLS peers have their own identity.
#[derive(Clone, Copy)]
pub(crate) struct PlainListener;

#[derive(Clone)]
pub(super) struct Hosts(HashSet<String>);

pub(super) fn origin_host(origin: &str) -> Option<String> {
    let uri = origin.parse::<Uri>().ok()?;
    if !matches!(uri.scheme_str(), Some("http" | "https"))
        || uri.path() != "/"
        || uri.query().is_some()
    {
        return None;
    }
    Some(host(uri.authority()?)?.to_ascii_lowercase())
}

/// The form in which a browser sends `origin` in its `Origin` header: the
/// scheme, the host in small letters, the port only if it is not the usual
/// one of the scheme, and no `/` at the end. `None` when `origin_host`
/// does not accept it.
pub(super) fn browser_origin(origin: &str) -> Option<String> {
    origin_host(origin)?;
    let uri = origin.parse::<Uri>().ok()?;
    let scheme = uri.scheme_str()?;
    let host = uri.host()?.to_ascii_lowercase();
    let usual = if scheme == "https" { 443 } else { 80 };
    Some(match uri.port_u16() {
        Some(port) if port != usual => format!("{scheme}://{host}:{port}"),
        _ => format!("{scheme}://{host}"),
    })
}

impl Hosts {
    pub(super) fn new(origins: &[HeaderValue]) -> Self {
        Self(
            origins
                .iter()
                .filter_map(|origin| origin_host(origin.to_str().ok()?))
                .collect(),
        )
    }

    fn allows(&self, authority: &Authority) -> bool {
        let Some(name) = host(authority) else {
            return false;
        };
        if name.parse::<Ipv4Addr>().is_ok() {
            return true;
        }
        if name.starts_with('[') {
            return true;
        }
        let name = name.to_ascii_lowercase();
        name == "localhost" || name.ends_with(".localhost") || self.0.contains(&name)
    }

    pub(super) fn check(&self, request: &Request) -> Result<(), AppError> {
        let headers = request.headers();
        let mut hosts = headers.get_all(header::HOST).iter();
        let header = hosts.next();
        let allowed = match request.uri().authority() {
            Some(authority) => {
                self.allows(authority)
                    && header.is_none_or(|value| {
                        value
                            .as_bytes()
                            .eq_ignore_ascii_case(authority.as_str().as_bytes())
                    })
            }
            None => header
                .and_then(|h| Authority::try_from(h.as_bytes()).ok())
                .is_some_and(|authority| self.allows(&authority)),
        };
        if hosts.next().is_some() || !allowed {
            return Err(AppError::new(
                axum::http::StatusCode::FORBIDDEN,
                "forbidden_host",
                "Request host is not allowed. Add your proxy origin to FIRECRAB_ALLOWED_ORIGINS.",
                super::request_id(request),
            ));
        }

        // Allow top-level links and sign-in redirects, but never cross-site embeds.
        let navigation = matches!(*request.method(), Method::GET | Method::HEAD)
            && headers
                .get("sec-fetch-mode")
                .is_some_and(|v| v == "navigate")
            && headers
                .get("sec-fetch-dest")
                .is_some_and(|v| v == "document");
        if headers.get_all(header::ORIGIN).iter().nth(1).is_some()
            || (!headers.contains_key(header::ORIGIN)
                && !navigation
                && headers
                    .get_all("sec-fetch-site")
                    .iter()
                    .any(|v| v.as_bytes().eq_ignore_ascii_case(b"cross-site")))
        {
            return Err(AppError::forbidden_origin(super::request_id(request)));
        }
        Ok(())
    }
}

fn host(authority: &Authority) -> Option<&str> {
    let raw = authority.as_str();
    if raw.contains('@') {
        return None;
    }
    let host = authority.host();
    if raw.len() != host.len() {
        let port = raw[host.len()..].strip_prefix(':')?;
        if !port.bytes().all(|b| b.is_ascii_digit()) || port.parse::<u16>().is_err() {
            return None;
        }
    }
    let name = host.strip_suffix('.').unwrap_or(host);
    if let Some(ip) = name.strip_prefix('[') {
        ip.strip_suffix(']')?.parse::<Ipv6Addr>().ok()?;
        return Some(name);
    }
    if name.len() > 253
        || name.split('.').any(|label| {
            label.is_empty()
                || label.len() > 63
                || label.starts_with('-')
                || label.ends_with('-')
                || !label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        })
    {
        return None;
    }
    Some(name)
}
