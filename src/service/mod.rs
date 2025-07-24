pub mod ch_service;
mod tap_manager;

use std::{
    io::{BufRead, BufReader},
    process::Child,
};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::service::tap_manager::VmNetworkConfig;

#[derive(Error, Debug)]
pub enum Error {
    #[error("Container not found: {id}")]
    ContainerNotFound { id: String },
    #[error("Container already exists: {id}")]
    ContainerAlreadyExists { id: String },
    #[error("Process error: {0}")]
    ProcessError(String),
    #[error("API request failed: {0}")]
    ApiError(String),
    #[error("cannont create tap device: {0}")]
    TapError(String),
}

type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContainerConfig {
    pub vcpu_count: i32,
    pub mem_size_mib: i64,
    pub kernel_image_path: String,
    pub rootfs_path: String,
    pub boot_args: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ContainerInfo {
    pub id: String,
    pub status: ContainerStatus,
    pub socket_path: String,
    pub config: ContainerConfig,
    pub network_config: VmNetworkConfig,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub enum ContainerStatus {
    Creating,
    Booting,
    Running,
    Resuming,
    Stopping,
    Paused,
    Stopped,
    Error(String),
}

#[derive(Debug)]
pub struct ContainerInstance {
    pub info: ContainerInfo,
    pub process: Option<Child>,
}

fn unix_socket_api_request(
    socket_path: &str,
    method: &str,
    path: &str,
    body: Option<serde_json::Value>,
) -> Result<Option<String>> {
    use std::io::Write;
    use std::os::unix::net::UnixStream;

    info!(
        "making api call to {}, method: {}, path: {}, body: {:#?}",
        socket_path, method, path, body
    );

    let mut stream = UnixStream::connect(socket_path)
        .map_err(|e| Error::ProcessError(format!("Failed to connect to socket: {}", e)))?;

    let body_str = body
        .map(|json_body| serde_json::to_string(&json_body))
        .unwrap_or(Ok(String::new()))
        .map_err(|e| Error::ProcessError(format!("Failed to parse body: {}", e)))?;

    let request = format!(
        "{} {} HTTP/1.1\r\n\
            Host: localhost\r\n\
            Content-Type: application/json\r\n\
            Content-Length: {}\r\n\
            Connection: close\r\n\
            \r\n\
            {}",
        method,
        path,
        body_str.len(),
        body_str
    );

    stream
        .write_all(request.as_bytes())
        .map_err(|e| Error::ProcessError(format!("Failed to write request: {}", e)))?;

    stream
        .flush()
        .map_err(|e| Error::ProcessError(format!("Failed to flush request: {}", e)))?;

    let mut reader = BufReader::new(&mut stream);

    // 1. Read the status line to check the response code.
    let mut status_line = String::new();
    reader
        .read_line(&mut status_line)
        .map_err(|e| Error::ApiError(format!("api reader failed: {}", e)))?;

    if status_line.contains("HTTP/1.1 204") {
        return Ok(None);
    }

    info!("STATUS LINE: {}", status_line);

    loop {
        let mut line = String::new();
        reader
            .read_line(&mut line)
            .map_err(|e| Error::ApiError(format!("Failed to read header: {}", e)))?;

        // Empty line indicates end of headers
        if line.trim().is_empty() {
            break;
        }

        info!("READ LINE RESP: {}", line);
    }

    if !status_line.contains("HTTP/1.1 2") {
        return Err(Error::ApiError(format!(
            "API request failed: {}",
            status_line
        )));
    }

    Ok(Some(String::from("hi")))
}
