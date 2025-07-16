use once_cell::sync::Lazy;
use rouille::Response;

use crate::container_manager::{ContainerConfig, ContainerManager};

static MANAGER: Lazy<ContainerManager> = Lazy::new(|| ContainerManager::new());

pub fn create_container() -> Response {
    match MANAGER.create_container(ContainerConfig {
        vcpu_count: 1,
        mem_size_mib: 512,
        kernel_image_path: String::from("./vmlinux-6.1.128"),
        rootfs_path: String::from("./ubuntu-24.04.ext4"),
        boot_args: Some(String::from("console=ttyS0 reboot=k panic=1 pci=off")),
    }) {
        Ok(container_id) => Response::json(&serde_json::json!({
            "container_id": container_id,
            "message": "Container creation started"
        }))
        .with_status_code(201),
        Err(e) => Response::json(&serde_json::json!({
            "error": e.to_string()
        }))
        .with_status_code(500),
    }
}

pub fn list_containers() -> Response {
    let containers = MANAGER.list_containers();

    Response::json(&serde_json::json!({
        "containers": containers
    }))
}

pub fn get_container(container_id: &str) -> Response {
    match MANAGER.get_container(container_id) {
        Ok(container) => Response::json(&container),
        Err(e) => Response::json(&serde_json::json!({
            "error": e.to_string()
        }))
        .with_status_code(404),
    }
}

pub fn stop_container(container_id: &str) -> Response {
    match MANAGER.stop_container(container_id) {
        Ok(()) => Response::json(&serde_json::json!({
            "message": "Container stopped successfully"
        })),
        Err(e) => Response::json(&serde_json::json!({
            "error": e.to_string()
        }))
        .with_status_code(404),
    }
}

pub fn restart_container(container_id: &str) -> Response {
    match MANAGER.restart_container(container_id) {
        Ok(()) => Response::json(&serde_json::json!({
            "message": "Container restarted successfully"
        })),
        Err(e) => Response::json(&serde_json::json!({
            "error": e.to_string()
        }))
        .with_status_code(404),
    }
}
