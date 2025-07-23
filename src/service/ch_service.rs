use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use crate::{
    error::Result,
    service::{ContainerConfig, ContainerInstance},
};

struct ChService {
    containers: Arc<Mutex<HashMap<String, ContainerInstance>>>,
}

impl ChService {
    pub fn new() -> Self {
        Self {
            containers: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn create_container(&self, config: ContainerConfig) -> Result<String> {
        todo!()
    }
}
