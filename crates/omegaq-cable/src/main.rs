// SPDX-License-Identifier: GPL-3.0-or-later
//! `omegaq-cable [PORT] [SERVER]`: a cable from a port of this computer to a server, which Enter cuts and puts back.

use std::{net::SocketAddr, process::ExitCode};

use omegaq_cable::Cable;

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let port = args.next().unwrap_or_else(|| "7444".into());
    let server = args.next().unwrap_or_else(|| "127.0.0.1:7443".into());
    let (Ok(port), Ok(server)) = (port.parse::<u16>(), server.parse::<SocketAddr>()) else {
        eprintln!("omegaq-cable [PORT] [SERVER], such as: omegaq-cable 7444 127.0.0.1:7443");
        return ExitCode::FAILURE;
    };
    let cable = match Cable::lay(port, server) {
        Ok(cable) => cable,
        Err(e) => {
            eprintln!("The port {port} cannot be used: {e}");
            return ExitCode::FAILURE;
        }
    };
    println!(
        "Whoever connects to localhost:{} reaches the server at {server} through this cable.",
        cable.address().port()
    );
    println!("Enter cuts it, and Enter again puts it back. Ctrl+C ends it.\n");
    println!("The cable is whole.");
    let mut line = String::new();
    while std::io::stdin().read_line(&mut line).is_ok_and(|n| n > 0) {
        if cable.is_cut() {
            cable.put_back();
            println!("The cable is whole again.");
        } else {
            cable.cut();
            println!("The cable is CUT. Press Enter to put it back.");
        }
        line.clear();
    }
    ExitCode::SUCCESS
}
