//! M0 experiment: does typing stay instant when the project is on a slow remote host?
//!
//!   agent <socket>            keeps documents and tasks alive between connections
//!   attach <socket>           run by ssh; joins its input and output to the agent
//!   client <scenario> ...     types into a local copy and measures delays
//!   delaynet <...>            slow network link between two network namespaces
mod agent;
mod client;
mod delaynet;
mod proto;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    match a.get(1).map(String::as_str) {
        Some("agent") => agent::serve(&a[2]),
        Some("attach") => agent::attach(&a[2]),
        Some("client") => client::run(&a[2..]),
        Some("delaynet") => delaynet::run(&a[2..]),
        _ => eprintln!("see the comments at the top of main.rs"),
    }
}
