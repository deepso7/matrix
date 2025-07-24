use once_cell::sync::Lazy;
use rouille::Response;

use crate::service::{ContainerConfig, ch_service::ChService};

static SERVICE: Lazy<ChService> = Lazy::new(|| ChService::new());

pub fn create_container() -> Response {
    match SERVICE.create_container(ContainerConfig {
        vcpu_count: 1,
        mem_size_mib: 1024,
        kernel_image_path: String::from("./hypervisor-fw"),
        rootfs_path: String::from("./focal-server-cloudimg-amd64.raw"),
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
    let containers = SERVICE.list_containers();

    Response::json(&serde_json::json!({
        "containers": containers
    }))
}

pub fn get_container(container_id: &str) -> Response {
    match SERVICE.get_container(container_id) {
        Ok(container) => Response::json(&container),
        Err(e) => Response::json(&serde_json::json!({
            "error": e.to_string()
        }))
        .with_status_code(404),
    }
}

pub fn stop_container(container_id: &str) -> Response {
    match SERVICE.stop_container(container_id) {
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
    match SERVICE.restart_container(container_id) {
        Ok(()) => Response::json(&serde_json::json!({
            "message": "Container restarted successfully"
        })),
        Err(e) => Response::json(&serde_json::json!({
            "error": e.to_string()
        }))
        .with_status_code(404),
    }
}
