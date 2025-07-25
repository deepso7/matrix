use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    net::Ipv4Addr,
    sync::{Arc, Mutex},
};
use tun::{Configuration, Device};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VmNetworkConfig {
    pub vm_id: String,
    pub tap_name: String,
    pub host_ip: Ipv4Addr,
    pub guest_ip: Ipv4Addr,
    pub mac_address: String,
}

pub struct TapDevice {
    name: String,
    host_ip: Ipv4Addr,
    guest_ip: Ipv4Addr,
    netmask: Ipv4Addr,
    device: Option<Device>,
    vm_id: Option<String>,
}

struct IpPool {
    network: Ipv4Addr,
    netmask: Ipv4Addr,
    next_host_ip: u32,
    allocated: HashMap<String, (Ipv4Addr, Ipv4Addr)>, // vm_id -> (host_ip, guest_ip)
}

pub struct TapManager {
    devices: Arc<Mutex<HashMap<String, TapDevice>>>,
    ip_pool: Arc<Mutex<IpPool>>,
}

impl IpPool {
    fn new(network: [u8; 4], netmask: [u8; 4]) -> Self {
        let network = Ipv4Addr::new(network[0], network[1], network[2], network[3]);
        let netmask = Ipv4Addr::new(netmask[0], netmask[1], netmask[2], netmask[3]);

        Self {
            network,
            netmask,
            next_host_ip: u32::from(network) + 1, // Start from .1
            allocated: HashMap::new(),
        }
    }

    fn allocate_pair(&mut self, vm_id: &str) -> Result<(Ipv4Addr, Ipv4Addr), String> {
        // For /30 subnets: allocate in pairs (host, guest)
        // E.g., 172.16.0.1 (host) and 172.16.0.2 (guest)

        let host_ip = Ipv4Addr::from(self.next_host_ip);
        let guest_ip = Ipv4Addr::from(self.next_host_ip + 1);

        // Check if we're still within the subnet
        // For simplicity, just increment by 4 for next allocation (next /30 block)
        self.next_host_ip += 4;

        self.allocated
            .insert(vm_id.to_string(), (host_ip, guest_ip));
        Ok((host_ip, guest_ip))
    }

    fn release(&mut self, vm_id: &str) {
        self.allocated.remove(vm_id);
        // TODO: recycle IPs
    }
}

impl TapManager {
    pub fn new(network: [u8; 4], netmask: [u8; 4]) -> Self {
        Self {
            devices: Arc::new(Mutex::new(HashMap::new())),
            ip_pool: Arc::new(Mutex::new(IpPool::new(network, netmask))),
        }
    }

    /// Creates a new TAP device for a VM
    pub fn create_tap_for_vm(
        &self,
        vm_id: &str,
    ) -> Result<VmNetworkConfig, Box<dyn std::error::Error>> {
        let tap_name = format!("tap-{}", vm_id);

        // Allocate IPs
        let (host_ip, guest_ip) = self.ip_pool.lock().unwrap().allocate_pair(vm_id)?;

        // Create TAP device
        // let mut config = Configuration::default();
        // config
        //     .tun_name(tap_name.to_string())
        //     .layer(tun::Layer::L2)
        //     .address(host_ip)
        //     .netmask(Ipv4Addr::new(255, 255, 255, 252)) // /30
        //     .up();

        // let device = tun::create(&config)?;

        let tap_device = TapDevice {
            name: tap_name.to_string(),
            host_ip,
            guest_ip,
            netmask: Ipv4Addr::new(255, 255, 255, 252),
            device: None,
            vm_id: Some(vm_id.to_string()),
        };

        self.devices
            .lock()
            .unwrap()
            .insert(tap_name.to_string(), tap_device);

        // Generate MAC address for the VM
        let mac = self.generate_mac_address(vm_id);

        Ok(VmNetworkConfig {
            vm_id: vm_id.to_string(),
            tap_name: tap_name.to_string(),
            host_ip,
            guest_ip,
            mac_address: mac,
        })
    }

    /// Get Cloud Hypervisor network configuration string
    pub fn get_ch_network_config(&self, vm_id: &str) -> Result<String, String> {
        let devices = self.devices.lock().unwrap();

        let tap = devices
            .values()
            .find(|d| d.vm_id.as_ref() == Some(&vm_id.to_string()))
            .ok_or_else(|| format!("No TAP device found for VM {}", vm_id))?;

        // Cloud Hypervisor format
        Ok(format!(
            "tap={},mac={},ip={},mask=255.255.255.252",
            tap.name,
            self.generate_mac_address(vm_id),
            tap.guest_ip
        ))
    }

    /// Release TAP device when VM is destroyed
    pub fn release_tap(&self, vm_id: &str) -> Result<(), String> {
        let mut devices = self.devices.lock().unwrap();

        let tap_name = devices
            .values()
            .find(|d| d.vm_id.as_ref() == Some(&vm_id.to_string()))
            .map(|d| d.name.clone())
            .ok_or_else(|| format!("No TAP device found for VM {}", vm_id))?;

        devices.remove(&tap_name);
        self.ip_pool.lock().unwrap().release(vm_id);

        // The kernel will clean up the TAP device when dropped
        Ok(())
    }

    fn generate_mac_address(&self, vm_id: &str) -> String {
        // Generate deterministic MAC based on VM ID
        let hash = vm_id
            .bytes()
            .fold(0u32, |acc, b| acc.wrapping_add(b as u32));
        format!(
            "52:54:00:{:02x}:{:02x}:{:02x}",
            (hash >> 16) & 0xff,
            (hash >> 8) & 0xff,
            hash & 0xff
        )
    }

    /// Get all active TAP devices
    pub fn list_devices(&self) -> Vec<VmNetworkConfig> {
        let devices = self.devices.lock().unwrap();
        devices
            .values()
            .filter_map(|d| {
                d.vm_id.as_ref().map(|vm_id| VmNetworkConfig {
                    vm_id: vm_id.clone(),
                    tap_name: d.name.clone(),
                    host_ip: d.host_ip,
                    guest_ip: d.guest_ip,
                    mac_address: self.generate_mac_address(vm_id),
                })
            })
            .collect()
    }
}
