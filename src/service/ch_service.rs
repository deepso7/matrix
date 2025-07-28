use std::{
    collections::HashMap,
    fs::{self, File},
    io::{BufRead, BufReader, Write},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

use cloud_hypervisor_client::models;
use rand::distr::{Alphanumeric, SampleString};

use crate::service::{
    ContainerConfig, ContainerInfo, ContainerInstance, ContainerStatus, Error, Result,
    tap_manager::TapManager, unix_socket_api_request,
};

pub struct ChService {
    containers: Arc<Mutex<HashMap<String, ContainerInstance>>>,
    tap_manager: Arc<TapManager>,
}

impl Clone for ChService {
    fn clone(&self) -> Self {
        Self {
            containers: Arc::clone(&self.containers),
            tap_manager: Arc::clone(&self.tap_manager),
        }
    }
}

impl ChService {
    pub fn new() -> Self {
        Self {
            containers: Arc::new(Mutex::new(HashMap::new())),
            tap_manager: Arc::new(TapManager::new([172, 16, 0, 0], [255, 255, 255, 0])),
        }
    }

    pub fn create_container(&self, config: ContainerConfig) -> Result<String> {
        let container_name = format!("ch-{}", Alphanumeric.sample_string(&mut rand::rng(), 6));

        info!("container name: {}", container_name);

        let socket_path = format!("/tmp/{}.socket", container_name);

        // Check if container already exists
        {
            let containers = self.containers.lock().unwrap();
            if containers.contains_key(&container_name) {
                return Err(Error::ContainerAlreadyExists { id: container_name });
            }
        }

        let process = self.start_ch_process(&socket_path)?;

        let network_config = self
            .tap_manager
            .create_tap_for_vm(&container_name)
            .map_err(|e| Error::TapError(e.to_string()))?;

        let container_info = ContainerInfo {
            id: container_name.clone(),
            config: config.clone(),
            socket_path: socket_path.clone(),
            status: ContainerStatus::Creating,
            network_config: network_config.clone(),
        };

        let container_instance = ContainerInstance {
            info: container_info,
            process: Some(process),
        };

        {
            let mut containers = self.containers.lock().unwrap();
            containers.insert(container_name.clone(), container_instance);
        }

        let service = self.clone();
        let name = container_name.clone();

        thread::spawn(move || {
            let iso_path_res = service.create_cloud_init_iso(&container_name, "123");

            let iso_path = match iso_path_res {
                Ok(path) => path,
                Err(e) => {
                    return service.set_container_status(
                        &container_name,
                        ContainerStatus::Error(e.to_string()),
                    );
                }
            };

            let create_payload = models::VmConfig {
                cpus: Some(models::CpusConfig {
                    boot_vcpus: config.vcpu_count,
                    max_vcpus: config.vcpu_count,
                    ..Default::default()
                }),
                payload: models::PayloadConfig {
                    kernel: Some(config.kernel_image_path),
                    cmdline: Some(String::from("console=ttyS0 console=hvc0 root=/dev/vda1 rw")),
                    ..Default::default()
                },
                disks: Some(vec![
                    models::DiskConfig {
                        path: Some(config.rootfs_path),
                        ..Default::default()
                    },
                    models::DiskConfig {
                        path: Some(iso_path),
                        ..Default::default()
                    },
                ]),
                net: Some(vec![models::NetConfig {
                    ip: Some(network_config.guest_ip.to_string()),
                    mac: Some(network_config.mac_address),
                    tap: Some(network_config.tap_name),
                    mask: Some("255.255.255.252".to_string()),
                    ..Default::default()
                }]),
                memory: Some(models::MemoryConfig {
                    size: config.mem_size_mib * 1024 * 1024,
                    ..Default::default()
                }),
                serial: Some(models::ConsoleConfig {
                    file: Some(format!("/tmp/{}-serial.log", container_name)),
                    mode: models::console_config::Mode::File,
                    ..Default::default()
                }),
                console: Some(models::ConsoleConfig {
                    file: Some(format!("/tmp/{}-console.log", container_name)),
                    mode: models::console_config::Mode::File,
                    ..Default::default()
                }),
                ..Default::default()
            };

            let create_call = unix_socket_api_request(
                &socket_path,
                "PUT",
                "/api/v1/vm.create",
                Some(serde_json::to_value(create_payload).unwrap()),
            );

            match create_call {
                Ok(_) => service.set_container_status(&container_name, ContainerStatus::Booting),
                Err(e) => {
                    return service.set_container_status(
                        &container_name,
                        ContainerStatus::Error(e.to_string()),
                    );
                }
            }

            thread::sleep(Duration::from_millis(200));

            let boot_call = unix_socket_api_request(&socket_path, "PUT", "/api/v1/vm.boot", None);

            match boot_call {
                Ok(_) => service.set_container_status(&container_name, ContainerStatus::Running),
                Err(e) => service
                    .set_container_status(&container_name, ContainerStatus::Error(e.to_string())),
            }
        });

        Ok(name)
    }

    pub fn get_container(&self, container_id: &str) -> Result<ContainerInfo> {
        let containers = self.containers.lock().unwrap();
        let container = containers
            .get(container_id)
            .ok_or_else(|| Error::ContainerNotFound {
                id: container_id.to_string(),
            })?;

        let container_info =
            unix_socket_api_request(&container.info.socket_path, "GET", "/api/v1/vm.info", None);

        info!("info unix call, {:#?}", container_info);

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

            let cloud_init_iso = format!("/tmp/{}-cloud-init.iso", container_id);
            let _ = fs::remove_file(&cloud_init_iso);

            container.info.status = ContainerStatus::Stopped;
            Ok(())
        } else {
            Err(Error::ContainerNotFound {
                id: container_id.to_string(),
            })
        }
    }

    pub fn restart_container(&self, _: &str) -> Result<()> {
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
            .map_err(|e| Error::ProcessError(format!("Failed to start cloudhypervisor: {}", e)))?;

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

    fn set_container_status(&self, container_name: &str, status: ContainerStatus) {
        let mut containers = self.containers.lock().unwrap();

        if let Some(container) = containers.get_mut(container_name) {
            container.info.status = status;
        }
    }

    fn create_cloud_init_iso(&self, container_name: &str, root_password: &str) -> Result<String> {
        let cloud_init_dir = format!("/tmp/{}-cloud-init", container_name);

        fs::create_dir_all(&cloud_init_dir)
            .map_err(|e| Error::ProcessError(format!("Failed to create cloud-init dir: {}", e)))?;

        let meta_data_path = format!("{}/meta-data", cloud_init_dir);
        let mut meta_file = File::create(&meta_data_path)
            .map_err(|e| Error::ProcessError(format!("Failed to create meta-data: {}", e)))?;

        write!(
            meta_file,
            "instance-id: {}\nlocal-hostname: {}",
            container_name, container_name
        )
        .map_err(|e| Error::ProcessError(format!("Failed to write meta-data: {}", e)))?;

        let user_data_path = format!("{}/user-data", cloud_init_dir);
        let mut user_file = File::create(&user_data_path)
            .map_err(|e| Error::ProcessError(format!("Failed to create user-data: {}", e)))?;

        write!(
            user_file,
            r#"#cloud-config
users:
  - name: root
    lock_passwd: false
    plain_text_passwd: '{}'

# Enable password authentication for SSH
ssh_pwauth: true

# Configure SSH settings
write_files:
  - path: /etc/ssh/sshd_config.d/99-password-auth.conf
    content: |
      PasswordAuthentication yes
      PermitRootLogin yes
      PubkeyAuthentication yes
      PermitEmptyPasswords no
    permissions: '0644'

# Ensure SSH service is enabled and restarted
runcmd:
  - systemctl enable ssh
  - systemctl restart ssh
  - systemctl restart sshd

# Debug: Check SSH status
final_message: "SSH should be ready. Check with: systemctl status ssh"
"#,
            root_password
        )
        .map_err(|e| Error::ProcessError(format!("Failed to write user-data: {}", e)))?;

        let iso_path = format!("/tmp/{}-cloud-init.iso", container_name);

        let mkdosfs_output = Command::new("mkdosfs")
            .args(&["-n", "CIDATA", "-C", &iso_path, "8192"])
            .output()
            .map_err(|e| Error::ProcessError(format!("Failed to create cloud-init fs: {}", e)))?;

        if !mkdosfs_output.status.success() {
            return Err(Error::ProcessError(format!(
                "mkdosfs failed: {}",
                String::from_utf8_lossy(&mkdosfs_output.stderr)
            )));
        }

        let mcopy_output = Command::new("mcopy")
            .args(&[
                "-oi",
                &iso_path,
                "-s",
                &meta_data_path,
                &user_data_path,
                "::",
            ])
            .output()
            .map_err(|e| Error::ProcessError(format!("Failed to run mcopy cmd: {}", e)))?;

        if !mcopy_output.status.success() {
            return Err(Error::ProcessError(format!(
                "mcopy failed: {}",
                String::from_utf8_lossy(&mcopy_output.stderr)
            )));
        }

        // Clean up temporary files
        let _ = fs::remove_dir_all(&cloud_init_dir);

        Ok(iso_path)
    }
}
