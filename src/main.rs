use serde::{Deserialize, Serialize};

#[macro_use]
extern crate rouille;

#[derive(Debug, Serialize, Deserialize)]
struct HWResponse {
    msg: String,
}

fn main() {
    println!("listening on localhost:8000");

    // The `start_server` starts listening forever on the given address.
    rouille::start_server("localhost:8000", move |request| {
        router!(request,
            (GET) (/) => {
                rouille::Response::json(&HWResponse { msg: String::from("hello world") })
            },

            (POST) (/) => {
                let body: HWResponse = try_or_400!(rouille::input::json_input(request));

                println!("body {:#?}", body);

                rouille::Response::json(&HWResponse { msg: String::from("hello world") })
            },

            _ => rouille::Response::empty_404()
        )
    });
}
