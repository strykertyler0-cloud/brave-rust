//! The browser's own requests (filter lists, weather, extensions). Pages never come
//! through here. Certificates are checked by Windows.

use std::io::Read;
use std::time::Duration;

/// Certificates are checked by Windows.
pub fn tls() -> ureq::tls::TlsConfig {
    ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::NativeTls)
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build()
}

pub fn agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::new_with_config(
        ureq::Agent::config_builder()
            .timeout_global(Some(timeout))
            .user_agent(concat!("brave-rust/", env!("CARGO_PKG_VERSION")))
            .tls_config(tls())
            .build(),
    )
}

/// Download at most `max` bytes.
pub fn get(url: &str, max: u64, timeout: Duration) -> Result<Vec<u8>, String> {
    get_with(url, max, timeout, &|_| {})
}

/// The same, telling `on_progress` how many bytes have arrived.
pub fn get_with(
    url: &str,
    max: u64,
    timeout: Duration,
    on_progress: &dyn Fn(u64),
) -> Result<Vec<u8>, String> {
    let mut response = agent(timeout).get(url).call().map_err(|e| match e {
        ureq::Error::StatusCode(code) => format!("The server answered with error {code}"),
        ureq::Error::Timeout(_) => "The server took too long to answer".to_string(),
        _ => "No connection to the server".to_string(),
    })?;
    let mut body = Vec::new();
    let mut reader = response.body_mut().as_reader().take(max + 1);
    let mut chunk = vec![0; 64 * 1024];
    loop {
        let read = reader
            .read(&mut chunk)
            .map_err(|_| "The connection was interrupted".to_string())?;
        if read == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..read]);
        on_progress(body.len() as u64);
    }
    if body.len() as u64 > max {
        return Err("The answer was larger than expected".to_string());
    }
    Ok(body)
}
