//! A small HTTP seam, so pricing and quota code is tested against scripted responses.

use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub timeout: Duration,
    /// Sent as a POST when present.
    pub body: Option<Vec<u8>>,
}

impl Request {
    pub fn get(url: impl Into<String>, timeout: Duration) -> Self {
        Self { url: url.into(), headers: Vec::new(), timeout, body: None }
    }

    pub fn post(url: impl Into<String>, timeout: Duration, body: Vec<u8>) -> Self {
        Self { body: Some(body), ..Self::get(url, timeout) }
    }

    #[must_use]
    pub fn header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.to_owned(), value.to_owned()));
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    /// Header names in lower case.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Response {
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }

    #[must_use]
    pub fn is_ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    #[must_use]
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

/// A transport failure: no response arrived.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct HttpError(pub String);

pub trait HttpClient: Send + Sync {
    /// # Errors
    ///
    /// When the request cannot be sent or no response arrives in time.
    fn send(&self, request: &Request) -> Result<Response, HttpError>;
}

/// `ureq` over rustls, verifying with the platform's trust store.
pub struct UreqClient {
    agent: ureq::Agent,
}

impl Default for UreqClient {
    fn default() -> Self {
        let config = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .user_agent(format!("aitrack/{}", crate::VERSION))
            .tls_config(ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).build())
            .build();
        Self { agent: config.new_agent() }
    }
}

impl HttpClient for UreqClient {
    fn send(&self, request: &Request) -> Result<Response, HttpError> {
        let to_error = |error: ureq::Error| HttpError(error.to_string());
        let mut builder = if request.body.is_some() {
            ureq::http::Request::post(&request.url)
        } else {
            ureq::http::Request::get(&request.url)
        };
        for (name, value) in &request.headers {
            builder = builder.header(name, value);
        }
        let mut response = match &request.body {
            Some(body) => run(&self.agent, builder.body(body.clone()), request.timeout),
            None => run(&self.agent, builder.body(()), request.timeout),
        }?;
        let headers = response
            .headers()
            .iter()
            .map(|(name, value)| (name.as_str().to_ascii_lowercase(), value.to_str().unwrap_or_default().to_owned()))
            .collect();
        let status = response.status().as_u16();
        let body = response.body_mut().with_config().limit(256 * 1024 * 1024).read_to_vec().map_err(to_error)?;
        Ok(Response { status, headers, body })
    }
}

fn run<B: ureq::AsSendBody>(
    agent: &ureq::Agent,
    request: Result<ureq::http::Request<B>, ureq::http::Error>,
    timeout: Duration,
) -> Result<ureq::http::Response<ureq::Body>, HttpError> {
    let request = request.map_err(|e| HttpError(e.to_string()))?;
    let request = agent.configure_request(request).timeout_global(Some(timeout)).build();
    agent.run(request).map_err(|e| HttpError(e.to_string()))
}
