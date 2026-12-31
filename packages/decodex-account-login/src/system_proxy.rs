//! OAuth refresh transport with a single connection-failure fallback.
#[cfg(target_os = "macos")]
#[path = "system_proxy_macos.rs"]
mod macos;

use std::time::{Duration, Instant};

use reqwest::{
	Error, Proxy,
	blocking::Response,
	header::{HeaderMap, HeaderValue},
	redirect::Policy,
	retry,
};
use serde::Serialize;

use crate::{OAUTH_CLIENT_ID, OAUTH_ORIGINATOR};

// Native external-auth callbacks time out after 10 seconds (upstream c2f7fe89).
// Leave time for persistence and the reply; a proxy fallback shares this budget.
const REFRESH_TIMEOUT: Duration = Duration::from_secs(8);

/// Secret-free transport outcome. A request that might have reached the provider is not replayed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RefreshTransportError {
	/// No usable connection or route was established.
	Unavailable,
	/// The provider may have consumed the refresh token.
	Ambiguous,
}

enum Route {
	Direct,
	Proxy(Box<Proxy>),
}

#[cfg(target_os = "macos")]
enum RouteFailureClass {
	InvalidProxyConfig,
	ProxyResolutionUnavailable,
	UnsupportedProxyScheme,
	ConnectTimeout,
}

#[cfg(target_os = "macos")]
enum SystemProxyDecision {
	Direct,
	Proxy { url: String },
	Unavailable { failure: RouteFailureClass },
}

/// Blocking OAuth transport for the account service's blocking worker.
pub struct RefreshTransport {
	client: reqwest::blocking::Client,
}
impl RefreshTransport {
	/// Construct the transport without reading account credentials.
	pub fn new() -> Result<Self, RefreshTransportError> {
		Ok(Self { client: Self::client(None)? })
	}

	fn client(route: Option<Route>) -> Result<reqwest::blocking::Client, RefreshTransportError> {
		let mut headers = HeaderMap::new();

		headers.insert("originator", HeaderValue::from_static(OAUTH_ORIGINATOR));

		let mut builder = reqwest::blocking::Client::builder()
			.redirect(Policy::none())
			.retry(retry::never())
			.connect_timeout(Duration::from_secs(2))
			.timeout(REFRESH_TIMEOUT)
			.user_agent(concat!("decodex/", env!("CARGO_PKG_VERSION")))
			.default_headers(headers);

		if let Some(route) = route {
			builder = builder.no_proxy();

			if let Route::Proxy(proxy) = route {
				builder = builder.proxy(*proxy);
			}
		}

		builder.build().map_err(|_| RefreshTransportError::Unavailable)
	}

	/// Exchange a refresh token once; retry only a connection failure using the system route.
	pub fn refresh(
		&self,
		endpoint: &str,
		refresh_token: &str,
	) -> Result<Response, RefreshTransportError> {
		self.refresh_with_route(endpoint, refresh_token, resolve_blocking)
	}

	fn refresh_with_route(
		&self,
		endpoint: &str,
		refresh_token: &str,
		resolve_route: impl FnOnce(&str) -> Result<Route, RefreshTransportError>,
	) -> Result<Response, RefreshTransportError> {
		#[derive(Serialize)]
		struct Grant<'a> {
			client_id: &'static str,
			grant_type: &'static str,
			refresh_token: &'a str,
		}

		let grant =
			Grant { client_id: OAUTH_CLIENT_ID, grant_type: "refresh_token", refresh_token };
		let started = Instant::now();
		let send = |client: &reqwest::blocking::Client, timeout| {
			client.post(endpoint).json(&grant).timeout(timeout).send()
		};

		match send(&self.client, REFRESH_TIMEOUT) {
			Ok(response) => Ok(response),
			Err(error) if error.is_connect() => {
				let route = resolve_route(endpoint)?;
				let remaining = REFRESH_TIMEOUT
					.checked_sub(started.elapsed())
					.filter(|duration| !duration.is_zero())
					.ok_or(RefreshTransportError::Unavailable)?;

				send(&Self::client(Some(route))?, remaining).map_err(classify_refresh_transport)
			},
			Err(error) => Err(classify_refresh_transport(error)),
		}
	}
}

fn classify_refresh_transport(error: Error) -> RefreshTransportError {
	if error.is_builder() || error.is_connect() {
		RefreshTransportError::Unavailable
	} else {
		RefreshTransportError::Ambiguous
	}
}

fn resolve_blocking(url: &str) -> Result<Route, RefreshTransportError> {
	#[cfg(target_os = "macos")]
	{
		match macos::resolve(url) {
			SystemProxyDecision::Proxy { url } => Proxy::all(url)
				.map(Box::new)
				.map(Route::Proxy)
				.map_err(|_| RefreshTransportError::Unavailable),
			SystemProxyDecision::Direct => Ok(Route::Direct),
			SystemProxyDecision::Unavailable { failure } => {
				let _ = failure;

				Err(RefreshTransportError::Unavailable)
			},
		}
	}
	#[cfg(not(target_os = "macos"))]
	{
		let _ = url;

		Err(RefreshTransportError::Unavailable)
	}
}

#[cfg(test)]
#[path = "system_proxy_tests.rs"]
mod tests;
