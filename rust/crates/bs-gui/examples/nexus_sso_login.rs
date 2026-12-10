//! One-shot NexusMods SSO login: prints the authorisation URL, waits for the
//! key, and writes it to stdout as JSON. Run from a terminal so the URL can be
//! opened in any browser:
//!
//! ```text
//! cargo run --release --example nexus_sso_login
//! ```
//!
//! The `connection_token` is reusable — store it to skip re-pairing next time.

use std::time::Duration;

fn main() {
    println!("Connecting to NexusMods SSO…");
    let started = std::time::Instant::now();
    let result = bs_gui::nexusmods_sso::request_api_key(
        &|url| {
            println!();
            println!("Open this URL in your browser and authorise the app:");
            println!();
            println!("  {url}");
            println!();
            println!("Waiting for the key (up to 10 minutes)…");
        },
        bs_gui::nexusmods_sso::DEFAULT_SLUG,
        None,
        Duration::from_secs(600),
        None,
    );
    match result {
        Ok(sso) => {
            println!(
                "Authorised in {}s.",
                started.elapsed().as_secs()
            );
            println!();
            println!("api_key           = {}", sso.api_key);
            println!("connection_token  = {}", sso.connection_token);
            println!();
            println!("Paste the api key into Settings → NexusMods (or set it in the");
            println!("app config); keep the connection_token to re-authorise faster.");
        }
        Err(e) => {
            eprintln!("SSO failed: {e:?}");
            std::process::exit(1);
        }
    }
}
