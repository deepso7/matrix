#![allow(dead_code)]

use std::time::Instant;

use crate::handlers::containers::{
    create_container, get_container, list_containers, restart_container, stop_container,
};

mod container_manager;
mod error;
mod handlers;

#[macro_use]
extern crate tracing;

fn init_log() {
    use tracing_subscriber::{EnvFilter, fmt, prelude::*};

    let env_filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));

    tracing_subscriber::registry()
        .with(fmt::layer())
        .with(env_filter)
        .init();
}

fn main() {
    init_log();

    info!("listening on localhost:8000");

    // The `start_server` starts listening forever on the given address.
    rouille::start_server("localhost:8000", move |request| {
        let start_time = Instant::now();
        let method = request.method().to_string();
        let url = request.url().to_string();
        let remote_addr = request.remote_addr();

        info!("→ {} {} from {}", method, url, remote_addr);

        let response = rouille::router!(request,
            (GET) (/) => {
                rouille::Response::text("hello world")
            },

            (POST) (/containers) => {
                create_container()
            },

            (GET) (/containers) => {
                list_containers()
            },

            (GET) (/containers/{container_id: String}) => {
                get_container(&container_id)
            },

            (DELETE) (/containers/{container_id: String}) => {
                stop_container(&container_id)
            },

            (POST) (/containers/{container_id: String}/restart) => {
                restart_container(&container_id)
            },

            (POST) (/containers/{container_id: String}/stop) => {
                stop_container(&container_id)
            },

            _ => rouille::Response::empty_404()
        );

        let duration = start_time.elapsed();
        let status_code = response.status_code;

        info!(
            "← {} {} {} - {}ms",
            method,
            url,
            status_code,
            duration.as_millis()
        );

        response
    });
}
