//! Opt-in networking primitives.
//!
//! No network service is started unless the application explicitly uses
//! this crate. Connections carry a timeout so cancellation is bounded.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum NetworkError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid address: {0}")]
    Address(String),
}

pub type Result<T> = std::result::Result<T, NetworkError>;

/// Configuration for a single TCP request.
#[derive(Debug, Clone, Copy)]
pub struct RequestOptions {
    pub connect_timeout: Duration,
    pub read_timeout: Duration,
    pub write_timeout: Duration,
}

impl Default for RequestOptions {
    fn default() -> Self {
        Self {
            connect_timeout: Duration::from_secs(5),
            read_timeout: Duration::from_secs(30),
            write_timeout: Duration::from_secs(30),
        }
    }
}

/// Connect to a TCP endpoint using the supplied options.
pub fn connect<A: ToSocketAddrs>(addr: A, options: &RequestOptions) -> Result<TcpStream> {
    let address = addr
        .to_socket_addrs()?
        .next()
        .ok_or_else(|| NetworkError::Address("no address resolved".into()))?;
    let stream = TcpStream::connect_timeout(&address, options.connect_timeout)?;
    stream.set_read_timeout(Some(options.read_timeout))?;
    stream.set_write_timeout(Some(options.write_timeout))?;
    Ok(stream)
}

/// Send bytes and read a single response.
pub fn request<A: ToSocketAddrs>(
    addr: A,
    payload: &[u8],
    options: &RequestOptions,
) -> Result<Vec<u8>> {
    let mut stream = connect(addr, options)?;
    stream.write_all(payload)?;
    stream.flush()?;
    let mut response = Vec::new();
    stream.read_to_end(&mut response)?;
    Ok(response)
}
