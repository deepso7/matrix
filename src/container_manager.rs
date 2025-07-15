use std::{
    collections::HashMap,
    fs,
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

#[derive(Error, Debug)]
pub enum ManagerError {
    #[error("Container not found: {id}")]
    ContainerNotFound { id: String },
    #[error("Container already exists: {id}")]
    ContainerAlreadyExists { id: String },
    #[error("Firecracker process error: {0}")]
    ProcessError(String),
    #[error("API request failed: {0}")]
    ApiError(String),
}

type Result<T> = std::result::Result<T, ManagerError>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContainerConfig {
    pub vcpu_count: u32,
    pub mem_size_mib: u32,
    pub kernel_image_path: String,
    pub rootfs_path: String,
    pub boot_args: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub enum ContainerStatus {
    Starting,
    Running,
    Stopping,
    Stopped,
    Error(String),
}

#[derive(Debug, Clone, Serialize)]
pub struct ContainerInfo {
    pub id: String,
    pub status: ContainerStatus,
    pub socket_path: String,
    pub config: ContainerConfig,
    pub guest_ip: Option<String>,
}

#[derive(Debug)]
pub struct ContainerInstance {
    pub info: ContainerInfo,
    pub process: Option<Child>,
}

#[derive(Debug)]
pub struct ContainerManager {
    containers: Arc<Mutex<HashMap<String, ContainerInstance>>>,
    next_ip_octet: Arc<Mutex<u8>>,
}

impl Clone for ContainerManager {
    fn clone(&self) -> Self {
        Self {
            containers: Arc::clone(&self.containers),
            next_ip_octet: Arc::clone(&self.next_ip_octet),
        }
    }
}

impl ContainerManager {
    pub fn new() -> Self {
        Self {
            containers: Arc::new(Mutex::new(HashMap::new())),
            next_ip_octet: Arc::new(Mutex::new(2)), // Start from 172.16.0.2
        }
    }

    pub fn create_container(&self, config: ContainerConfig) -> Result<String> {
        let container_id = Uuid::new_v4().to_string();
        let socket_path = format!("/tmp/firecracker-{}.socket", container_id);

        // Check if container already exists
        {
            let containers = self.containers.lock().unwrap();
            if containers.contains_key(&container_id) {
                return Err(ManagerError::ContainerAlreadyExists { id: container_id });
            }
        }

        // Allocate IP address
        let guest_ip = {
            let mut octet = self.next_ip_octet.lock().unwrap();
            let ip = format!("172.16.0.{}", *octet);

            *octet += 1;

            if *octet > 254 {
                *octet = 2; // Wrap around
            }

            ip
        };

        info!("container ip: {}", guest_ip);

        let container_info = ContainerInfo {
            id: container_id.clone(),
            status: ContainerStatus::Starting,
            socket_path: socket_path.clone(),
            config,
            guest_ip: Some(guest_ip),
        };

        // Start Firecracker process
        let process = self.start_firecracker_process(&socket_path)?;

        info!("firecracker process started");

        let container_instance = ContainerInstance {
            info: container_info,
            process: Some(process),
        };

        // Store container instance
        {
            let mut containers = self.containers.lock().unwrap();
            containers.insert(container_id.clone(), container_instance);
        }

        // Configure container in background
        let manager = self.clone();
        let container_id_clone = container_id.clone();

        thread::spawn(move || {
            if let Err(e) = manager.configure_container(&container_id_clone) {
                error!(
                    "Failed to configure container {}: {}",
                    container_id_clone, e
                );
                manager.set_container_status(
                    &container_id_clone,
                    ContainerStatus::Error(e.to_string()),
                );
            }
        });

        Ok(container_id)
    }

    fn start_firecracker_process(&self, socket_path: &str) -> Result<Child> {
        // Remove existing socket
        let _ = fs::remove_file(socket_path);

        let mut child = Command::new("./firecracker")
            .arg("--api-sock")
            .arg(socket_path)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| {
                ManagerError::ProcessError(format!("Failed to start firecracker: {}", e))
            })?;

        let stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();

        // Spawn thread for stdout
        thread::spawn(move || {
            let reader = BufReader::new(stdout);
            for line in reader.lines() {
                if let Ok(line) = line {
                    info!("FIRECRACKER STDOUT: {}", line);
                }
            }
        });

        // Spawn thread for stderr
        thread::spawn(move || {
            let reader = BufReader::new(stderr);
            for line in reader.lines() {
                if let Ok(line) = line {
                    error!("FIRECRACKER STDERR: {}", line);
                }
            }
        });

        // Wait for socket to be created
        for _ in 0..50 {
            if std::path::Path::new(socket_path).exists() {
                thread::sleep(Duration::from_millis(100));
                return Ok(child);
            }
            thread::sleep(Duration::from_millis(100));
        }

        Err(ManagerError::ProcessError(
            "Socket not created in time".to_string(),
        ))
    }

    fn configure_container(&self, container_id: &str) -> Result<()> {
        let (socket_path, config, guest_ip) = {
            let containers = self.containers.lock().unwrap();
            let container =
                containers
                    .get(container_id)
                    .ok_or_else(|| ManagerError::ContainerNotFound {
                        id: container_id.to_string(),
                    })?;

            (
                container.info.socket_path.clone(),
                container.info.config.clone(),
                container.info.guest_ip.clone().unwrap_or_default(),
            )
        };

        // Configure machine
        let machine_config = serde_json::json!({
            "vcpu_count": config.vcpu_count,
            "mem_size_mib": config.mem_size_mib
        });

        info!("creating machine config.....");

        self.make_api_request(&socket_path, "PUT", "/machine-config", Some(machine_config))?;

        info!("added machine config.....");

        // Configure boot source
        let boot_args = config
            .boot_args
            .unwrap_or_else(|| "console=ttyS0 reboot=k panic=1 pci=off".to_string());
        let boot_source = serde_json::json!({
            "kernel_image_path": config.kernel_image_path,
            "boot_args": boot_args
        });

        self.make_api_request(&socket_path, "PUT", "/boot-source", Some(boot_source))?;

        info!("added boot source.....");

        // Configure root drive
        let drive_config = serde_json::json!({
            "drive_id": "rootfs",
            "path_on_host": config.rootfs_path,
            "is_root_device": true,
            "is_read_only": false
        });

        self.make_api_request(&socket_path, "PUT", "/drives/rootfs", Some(drive_config))?;

        info!("added rootfs.....");

        // Setup network interface
        self.setup_network(&guest_ip)?;

        info!("setupped network.....");

        // Configure network interface
        let network_config = serde_json::json!({
            "iface_id": "net1",
            "guest_mac": self.generate_mac_from_ip(&guest_ip),
            "host_dev_name": format!("tap-{}", &container_id[..8])
        });

        self.make_api_request(
            &socket_path,
            "PUT",
            "/network-interfaces/net1",
            Some(network_config),
        )?;

        info!("added network interface configured.....");

        // Start the container
        let start_action = serde_json::json!({
            "action_type": "InstanceStart"
        });

        self.make_api_request(&socket_path, "PUT", "/actions", Some(start_action))?;

        info!("started instance.....");

        // Update status
        self.set_container_status(container_id, ContainerStatus::Running);

        Ok(())
    }

    fn setup_network(&self, guest_ip: &str) -> Result<()> {
        let tap_name = format!("tap-{}", &guest_ip.replace(".", ""));
        let tap_ip = "172.16.0.1";

        // Create TAP interface
        Command::new("sudo")
            .args(&["ip", "tuntap", "add", "dev", &tap_name, "mode", "tap"])
            .output()
            .map_err(|e| {
                ManagerError::ProcessError(format!("Failed to create TAP interface: {}", e))
            })?;

        // Configure TAP interface
        Command::new("sudo")
            .args(&[
                "ip",
                "addr",
                "add",
                &format!("{}/30", tap_ip),
                "dev",
                &tap_name,
            ])
            .output()
            .map_err(|e| {
                ManagerError::ProcessError(format!("Failed to configure TAP IP: {}", e))
            })?;

        // Bring up interface
        Command::new("sudo")
            .args(&["ip", "link", "set", "dev", &tap_name, "up"])
            .output()
            .map_err(|e| {
                ManagerError::ProcessError(format!("Failed to bring up TAP interface: {}", e))
            })?;

        Ok(())
    }

    fn generate_mac_from_ip(&self, ip: &str) -> String {
        let octets: Vec<&str> = ip.split('.').collect();
        if octets.len() == 4 {
            format!(
                "06:00:AC:10:00:{:02X}",
                octets[3].parse::<u8>().unwrap_or(2)
            )
        } else {
            "06:00:AC:10:00:02".to_string()
        }
    }

    fn make_api_request(
        &self,
        socket_path: &str,
        method: &str,
        path: &str,
        body: Option<serde_json::Value>,
    ) -> Result<()> {
        use std::io::{Read, Write};
        use std::os::unix::net::UnixStream;

        info!(
            "making api call to {}, method: {}, path: {}, body: {:#?}",
            socket_path, method, path, body
        );

        let mut stream = UnixStream::connect(socket_path).map_err(|e| {
            ManagerError::ProcessError(format!("Failed to connect to socket: {}", e))
        })?;

        // Build HTTP request manually
        let body_str = if let Some(json_body) = body {
            serde_json::to_string(&json_body)
                .map_err(|e| ManagerError::ProcessError(format!("Failed to parse body: {}", e)))?
        } else {
            String::new()
        };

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

        info!("request: {}", request);

        stream
            .write_all(request.as_bytes())
            .map_err(|e| ManagerError::ProcessError(format!("Failed to write request: {}", e)))?;

        info!("lol1");

        stream
            .flush()
            .map_err(|e| ManagerError::ProcessError(format!("Failed to flush request: {}", e)))?;

        info!("lol2");

        // Read response
        let mut response = String::new();

        stream
            .read_to_string(&mut response)
            .map_err(|e| ManagerError::ProcessError(format!("Failed to read response: {}", e)))?;

        info!("response: {}", response);

        // Simple status code check
        if !response.contains("HTTP/1.1 2") {
            return Err(ManagerError::ApiError(format!(
                "API request failed: {}",
                response.lines().next().unwrap_or("Unknown error")
            )));
        }

        Ok(())
    }

    fn set_container_status(&self, container_id: &str, status: ContainerStatus) {
        let mut containers = self.containers.lock().unwrap();
        if let Some(container) = containers.get_mut(container_id) {
            container.info.status = status;
        }
    }

    pub fn get_container(&self, container_id: &str) -> Result<ContainerInfo> {
        let containers = self.containers.lock().unwrap();
        let container =
            containers
                .get(container_id)
                .ok_or_else(|| ManagerError::ContainerNotFound {
                    id: container_id.to_string(),
                })?;
        Ok(container.info.clone())
    }

    pub fn list_containers(&self) -> Vec<ContainerInfo> {
        let containers = self.containers.lock().unwrap();
        containers
            .values()
            .map(|container| container.info.clone())
            .collect()
    }

    pub fn stop_container(&self, container_id: &str) -> Result<()> {
        let mut containers = self.containers.lock().unwrap();
        if let Some(mut container) = containers.remove(container_id) {
            container.info.status = ContainerStatus::Stopping;

            // Kill the process
            if let Some(mut process) = container.process.take() {
                let _ = process.kill();
                let _ = process.wait();
            }

            // Clean up socket
            let _ = fs::remove_file(&container.info.socket_path);

            container.info.status = ContainerStatus::Stopped;
            Ok(())
        } else {
            Err(ManagerError::ContainerNotFound {
                id: container_id.to_string(),
            })
        }
    }

    pub fn restart_container(&self, container_id: &str) -> Result<()> {
        // Get container config before stopping
        let config = {
            let containers = self.containers.lock().unwrap();
            let container =
                containers
                    .get(container_id)
                    .ok_or_else(|| ManagerError::ContainerNotFound {
                        id: container_id.to_string(),
                    })?;
            container.info.config.clone()
        };

        // Stop the container
        self.stop_container(container_id)?;

        // Wait a bit
        thread::sleep(Duration::from_millis(500));

        // Start a new container with the same config
        self.create_container(config)?;

        Ok(())
    }
}
