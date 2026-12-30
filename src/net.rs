//! The browser's own requests (filter lists, weather, extensions). Pages never come
//! through here. Certificates are checked by Windows.

use std::io::Read;
use std::time::Duration;

pub fn agent(timeout: Duration) -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::NativeTls)
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build();
    ureq::Agent::new_with_config(
        ureq::Agent::config_builder()
            .timeout_global(Some(timeout))
            .user_agent(concat!("brave-rust/", env!("CARGO_PKG_VERSION")))
            .tls_config(tls)
            .build(),
    )
}

/// Download at most `max` bytes.
pub fn get(url: &str, max: u64, timeout: Duration) -> Result<Vec<u8>, String> {
    let mut response = agent(timeout).get(url).call().map_err(|e| match e {
        ureq::Error::StatusCode(code) => format!("The server answered with error {code}"),
        ureq::Error::Timeout(_) => "The server took too long to answer".to_string(),
        _ => "No connection to the server".to_string(),
    })?;
    let mut body = Vec::new();
    response
        .body_mut()
        .as_reader()
        .take(max + 1)
        .read_to_end(&mut body)
        .map_err(|_| "The connection was interrupted".to_string())?;
    if body.len() as u64 > max {
        return Err("The answer was larger than expected".to_string());
    }
    Ok(body)
}
