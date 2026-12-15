//! The `reqwest`-backed HTTP transport.
//!
//! POST a [`RunAgentInput`] as JSON or GET an existing conversation using
//! [`HttpTransportBuilder::connect_url`]. Both return a `text/event-stream` response
//! decoded by [`crate::client::transport::sse`]. This module is the only place in the
//! crate that pulls in an HTTP client, and it sits behind the `http` feature so
//! that a wasm or custom-transport build never sees it.

use futures_util::{StreamExt, TryStreamExt};
use std::time::Duration;

use crate::{RunAgentInput, SSE_MEDIA_TYPE, ThreadId};
use reqwest::header::{ACCEPT, CONTENT_TYPE, HeaderMap, HeaderName, HeaderValue};
use reqwest::{Client, RequestBuilder, Url};

use crate::client::error::{Error, Result};
use crate::client::transport::sse::decode_raw_events_with_cursors;
use crate::client::transport::{Transport, TransportFuture, TransportStream};

/// Maximum number of response bytes retained before decoding an HTTP error body.
const MAX_ERROR_BODY: usize = 2048;
/// Total budget for reading a non-success response body, not an SSE run.
const ERROR_BODY_TIMEOUT: Duration = Duration::from_secs(1);

/// POSTs a run to an HTTP endpoint and streams the response.
#[derive(Clone)]
pub struct HttpTransport {
    client: Client,
    url: Url,
    connect_url: Option<Url>,
    headers: HeaderMap,
    timeout: Option<Duration>,
}

impl std::fmt::Debug for HttpTransport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HttpTransport")
            .field("timeout", &self.timeout)
            .field("headers", &"<redacted>")
            .finish_non_exhaustive()
    }
}

impl HttpTransport {
    /// A transport pointed at an agent's run endpoint, with default settings.
    /// The default client does not follow redirects.
    ///
    /// # Errors
    ///
    /// [`Error::Config`] when the URL does not parse, or the HTTP client cannot
    /// be built, or remote HTTP credentials require explicit opt-in.
    pub fn new(url: impl AsRef<str>) -> Result<Self> {
        Self::builder(url).build()
    }

    /// A builder, for headers, timeouts, or a pre-configured client.
    pub fn builder(url: impl AsRef<str>) -> HttpTransportBuilder {
        HttpTransportBuilder::new(url)
    }

    /// The endpoint this transport posts to.
    pub fn url(&self) -> &Url {
        &self.url
    }

    /// The optional endpoint for joining an existing conversation.
    pub fn connect_url(&self) -> Option<&Url> {
        self.connect_url.as_ref()
    }

    /// The headers sent with every request.
    pub fn headers(&self) -> &HeaderMap {
        &self.headers
    }
}

impl Transport for HttpTransport {
    fn run(&self, input: RunAgentInput) -> TransportFuture {
        // Cloned rather than borrowed so the future outlives this call; see the
        // note on [`Transport`]. A `reqwest::Client` is an `Arc` inside.
        let client = self.client.clone();
        let url = self.url.clone();
        let headers = self.headers.clone();
        let timeout = self.timeout;

        Box::pin(async move {
            let input = crate::client::agent::outgoing_json(input, &mut Vec::new())?;
            send(client.post(url).headers(headers).json(&input), timeout).await
        })
    }

    fn connect(&self, thread_id: ThreadId, after: Option<String>) -> TransportFuture {
        let Some(mut url) = self.connect_url.clone() else {
            return Box::pin(async {
                Err(Error::Unsupported(
                    "joining requires a configured connect_url".into(),
                ))
            });
        };
        url.query_pairs_mut()
            .append_pair("threadId", thread_id.as_str());
        let client = self.client.clone();
        let mut headers = self.headers.clone();
        let timeout = self.timeout;
        Box::pin(async move {
            // An initial join must not inherit a static position from another thread.
            headers.remove("last-event-id");
            if let Some(cursor) = after.filter(|id| !id.is_empty()) {
                let mut value = HeaderValue::from_bytes(cursor.as_bytes())
                    .map_err(|_| Error::Config("invalid Last-Event-ID header value".into()))?;
                value.set_sensitive(true);
                headers.insert("last-event-id", value);
            }
            send(client.get(url).headers(headers), timeout).await
        })
    }
}

async fn send(mut request: RequestBuilder, timeout: Option<Duration>) -> Result<TransportStream> {
    if let Some(timeout) = timeout {
        request = request.timeout(timeout);
    }

    let response = request
        .send()
        .await
        .map_err(|error| Error::transport(error.without_url()))?;
    let status = response.status();
    if !status.is_success() {
        let mut stream = response.bytes_stream();
        let mut body = Vec::with_capacity(MAX_ERROR_BODY);
        let _ = tokio::time::timeout(ERROR_BODY_TIMEOUT, async {
            while body.len() < MAX_ERROR_BODY {
                let Some(Ok(chunk)) = stream.next().await else {
                    break;
                };
                let remaining = MAX_ERROR_BODY - body.len();
                body.extend_from_slice(&chunk[..chunk.len().min(remaining)]);
            }
        })
        .await;
        return Err(Error::Http {
            status: status.as_u16(),
            body: String::from_utf8_lossy(&body).into_owned(),
        });
    }

    let content_type = response.headers().get(CONTENT_TYPE);
    let is_sse = content_type
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .is_some_and(|value| value.trim().eq_ignore_ascii_case(SSE_MEDIA_TYPE));
    if !is_sse {
        let actual = match content_type {
            Some(value) => value
                .to_str()
                .map(str::to_owned)
                .unwrap_or_else(|_| "<non-UTF-8>".to_owned()),
            None => "<missing>".to_owned(),
        };
        return Err(Error::UnexpectedContentType(actual));
    }

    let chunks = response.bytes_stream().map_err(|error| error.without_url());
    Ok(TransportStream::json_with_cursors(
        decode_raw_events_with_cursors(chunks),
    ))
}

/// Builds an [`HttpTransport`].
///
/// Header values are validated when [`HttpTransportBuilder::build`] is called,
/// so a chain of setters stays a chain and does not thread a `Result` through
/// every step.
#[derive(Clone)]
pub struct HttpTransportBuilder {
    url: String,
    connect_url: Option<String>,
    headers: Vec<(String, String)>,
    timeout: Option<Duration>,
    connect_timeout: Option<Duration>,
    client: Option<Client>,
    allow_insecure_http: bool,
}

impl std::fmt::Debug for HttpTransportBuilder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HttpTransportBuilder")
            .field("timeout", &self.timeout)
            .field("connect_timeout", &self.connect_timeout)
            .field("headers", &"<redacted>")
            .finish_non_exhaustive()
    }
}

impl HttpTransportBuilder {
    /// A builder for an agent at `url`.
    pub fn new(url: impl AsRef<str>) -> Self {
        Self {
            url: url.as_ref().to_owned(),
            connect_url: None,
            headers: Vec::new(),
            timeout: None,
            connect_timeout: None,
            client: None,
            allow_insecure_http: false,
        }
    }

    /// Configures the GET endpoint used by [`Transport::connect`]. Each
    /// request appends a URL-encoded `threadId` query parameter and supplies
    /// `Last-Event-ID` when resuming. The endpoint receives the same headers
    /// and client settings as the run URL, so use a trusted destination.
    /// Remote HTTP requires [`Self::allow_insecure_http`] because the URL
    /// carries a conversation identifier.
    #[must_use]
    pub fn connect_url(mut self, url: impl AsRef<str>) -> Self {
        self.connect_url = Some(url.as_ref().to_owned());
        self
    }

    /// Adds a header to every request — an API key, a tenant id, a trace
    /// header.
    #[must_use]
    pub fn header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }

    /// Adds several headers.
    #[must_use]
    pub fn headers<K, V>(mut self, headers: impl IntoIterator<Item = (K, V)>) -> Self
    where
        K: Into<String>,
        V: Into<String>,
    {
        self.headers
            .extend(headers.into_iter().map(|(k, v)| (k.into(), v.into())));
        self
    }

    /// Bounds the whole run: connecting, headers, *and* streaming the body.
    ///
    /// An agent that thinks for longer than this has its stream cut off, so a
    /// long-running agent wants [`HttpTransportBuilder::connect_timeout`]
    /// instead.
    #[must_use]
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }

    /// Bounds only connection setup, leaving the stream itself unbounded.
    #[must_use]
    pub fn connect_timeout(mut self, timeout: Duration) -> Self {
        self.connect_timeout = Some(timeout);
        self
    }

    /// Allows custom headers, URL user information, query strings, or a custom
    /// client on a remote HTTP connection. These can carry credentials. HTTPS
    /// and loopback HTTP endpoints can use them by default.
    #[must_use]
    pub fn allow_insecure_http(mut self, allow: bool) -> Self {
        self.allow_insecure_http = allow;
        self
    }

    /// Uses a caller-supplied client, for proxies, custom TLS roots, or a
    /// connection pool shared with the rest of an application.
    ///
    /// The supplied client retains its redirect policy. Choose that policy
    /// carefully: redirects can resend the request body and custom headers.
    #[must_use]
    pub fn client(mut self, client: Client) -> Self {
        self.client = Some(client);
        self
    }

    fn endpoint(&self, text: &str, joining: bool) -> Result<Url> {
        let url = Url::parse(text)
            .map_err(|error| Error::Config(format!("invalid endpoint URL: {error}")))?;

        if !matches!(url.scheme(), "http" | "https") {
            return Err(Error::Config("expected an HTTP or HTTPS endpoint".into()));
        }
        if url.scheme() == "http"
            && !self.allow_insecure_http
            && (!self.headers.is_empty()
                || self.client.is_some()
                || !url.username().is_empty()
                || url.password().is_some()
                || url.query().is_some()
                || joining)
            && !is_loopback(&url)
        {
            return Err(Error::Config(
                "remote HTTP endpoints with custom headers, a custom client, user information or a query require HTTPS or allow_insecure_http(true)".into()
            ));
        }

        if joining && url.query_pairs().any(|(key, _)| key == "threadId") {
            return Err(Error::Config(
                "connect_url must leave threadId to the transport".into(),
            ));
        }
        Ok(url)
    }

    /// Builds the transport.
    ///
    /// # Errors
    ///
    /// [`Error::Config`] when the URL, a header name, or a header value is not
    /// valid, when remote HTTP requires [explicit opt-in](Self::allow_insecure_http),
    /// or when the HTTP client cannot be built.
    pub fn build(self) -> Result<HttpTransport> {
        let url = self.endpoint(&self.url, false)?;
        let connect_url = self
            .connect_url
            .as_deref()
            .map(|text| self.endpoint(text, true))
            .transpose()?;

        let mut headers = HeaderMap::with_capacity(self.headers.len() + 1);
        headers.insert(ACCEPT, HeaderValue::from_static(SSE_MEDIA_TYPE));
        for (name, value) in self.headers {
            let name = HeaderName::try_from(name.as_str())
                .map_err(|error| Error::Config(format!("invalid header name {name:?}: {error}")))?;
            let mut value = HeaderValue::try_from(value.as_str()).map_err(|error| {
                Error::Config(format!("invalid value for header {name:?}: {error}"))
            })?;
            value.set_sensitive(true);
            headers.insert(name, value);
        }

        let client = match self.client {
            Some(client) => client,
            None => {
                let mut builder = Client::builder().redirect(reqwest::redirect::Policy::none());
                if let Some(timeout) = self.connect_timeout {
                    builder = builder.connect_timeout(timeout);
                }
                builder.build().map_err(|error| {
                    Error::Config(format!("could not build HTTP client: {error}"))
                })?
            }
        };

        Ok(HttpTransport {
            client,
            url,
            connect_url,
            headers,
            timeout: self.timeout,
        })
    }
}

/// The URL parser normalizes IPv4 spellings and brackets IPv6 literals.
fn is_loopback(url: &Url) -> bool {
    let Some(host) = url.host_str() else {
        return false;
    };
    host.trim_end_matches('.').eq_ignore_ascii_case("localhost")
        || host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .parse::<std::net::IpAddr>()
            .is_ok_and(|address| address.is_loopback())
}
