use std::{
    collections::HashMap,
    fs,
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

use uuid::Uuid;

use crate::service::{ContainerConfig, ContainerInstance, Error, Result, tap_manager::TapManager};

struct ChService {
    containers: Arc<Mutex<HashMap<String, ContainerInstance>>>,
    tap_manager: TapManager,
}

impl ChService {
    pub fn new() -> Self {
        Self {
            containers: Arc::new(Mutex::new(HashMap::new())),
            tap_manager: TapManager::new([172, 16, 0, 0], [255, 255, 255, 0]),
        }
    }

    pub fn create_container(&self, config: ContainerConfig) -> Result<String> {
        let container_name = format!("ch-{}", Uuid::new_v4().to_string());
        let socket_path = format!("/tmp/{}.socket", container_name);

        // Check if container already exists
        {
            let containers = self.containers.lock().unwrap();
            if containers.contains_key(&container_name) {
                return Err(Error::ContainerAlreadyExists { id: container_name });
            }
        }

        let process = self.start_ch_process(&socket_path);

        todo!()
    }

    fn start_ch_process(&self, socket_path: &str) -> Result<Child> {
        let _ = fs::remove_file(&socket_path);

        let mut child = Command::new("./cloud-hypervisor")
            .arg("--api-socket")
            .arg(format!("path={}", &socket_path))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| Error::ProcessError(format!("Failed to start firecracker: {}", e)))?;

        let stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();

        // Spawn thread for stdout
        thread::spawn(move || {
            let reader = BufReader::new(stdout);
            for line in reader.lines() {
                if let Ok(line) = line {
                    info!("CH STDOUT: {}", line);
                }
            }
        });

        // Spawn thread for stderr
        thread::spawn(move || {
            let reader = BufReader::new(stderr);
            for line in reader.lines() {
                if let Ok(line) = line {
                    error!("CH STDERR: {}", line);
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

        Err(Error::ProcessError(
            "Socket not created in time".to_string(),
        ))
    }
}
