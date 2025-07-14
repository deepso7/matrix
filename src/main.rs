#![allow(dead_code)]

mod container_manager;
mod error;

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
        rouille::router!(request,
            (GET) (/) => {
                rouille::Response::text("hello world")
            },

            // (POST) (/) => {
            //     let body: HWResponse = try_or_400!(rouille::input::json_input(request));

            //     println!("body {:#?}", body);

            //     rouille::Response::json(&HWResponse { msg: String::from("hello world") })
            // },

            _ => rouille::Response::empty_404()
        )
    });
}
