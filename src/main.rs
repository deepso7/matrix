#![allow(dead_code)]

use std::time::Instant;

use crate::handlers::{ch, fc};

mod ch_manager;
mod error;
mod fc_manager;
mod handlers;
mod service;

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

            /* #region firecracker apis */
            (POST) (/fc/containers) => {
                fc::create_container()
            },
            (GET) (/fc/containers) => {
                fc::list_containers()
            },
            (GET) (/fc/containers/{container_id: String}) => {
                fc::get_container(&container_id)
            },
            (DELETE) (/fc/containers/{container_id: String}) => {
                fc::stop_container(&container_id)
            },
            (POST) (/fc/containers/{container_id: String}/restart) => {
                fc::restart_container(&container_id)
            },
            (POST) (/fc/containers/{container_id: String}/stop) => {
                fc::stop_container(&container_id)
            },
            /* #endregion */

            /* #region cloud hypervisor apis */
            (POST) (/ch/containers) => {
                ch::create_container()
            },
            (GET) (/ch/containers) => {
                ch::list_containers()
            },
            (GET) (/ch/containers/{container_id: String}) => {
                ch::get_container(&container_id)
            },
            (DELETE) (/ch/containers/{container_id: String}) => {
                ch::stop_container(&container_id)
            },
            (POST) (/ch/containers/{container_id: String}/restart) => {
                ch::restart_container(&container_id)
            },
            (POST) (/ch/containers/{container_id: String}/stop) => {
                ch::stop_container(&container_id)
            },
            /* #endregion */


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
