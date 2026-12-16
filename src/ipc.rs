//! Single-instance support: a second launch forwards its files to the running
//! window through a local socket (named pipe on Windows) and exits.

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};

use interprocess::local_socket::{GenericNamespaced, ListenerOptions, Stream, ToNsName, prelude::*};

fn socket_name() -> String {
    let user = std::env::var("USERNAME").or_else(|_| std::env::var("USER")).unwrap_or_else(|_| "user".into());
    let user: String = user.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    format!("bmplayer-{user}.sock")
}

/// Try to hand `paths` to an already running instance. Returns true on success.
pub fn send_to_running(paths: &[PathBuf]) -> bool {
    let Ok(name) = socket_name().to_ns_name::<GenericNamespaced>() else { return false };
    let Ok(mut stream) = Stream::connect(name) else { return false };
    let mut msg = String::from("BMPLAYER1\n");
    for p in paths {
        msg.push_str(&p.to_string_lossy());
        msg.push('\n');
    }
    msg.push_str("END\n");
    if stream.write_all(msg.as_bytes()).is_err() {
        return false;
    }
    let _ = stream.flush();
    // Wait for acknowledgement so we know the receiver handled it.
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).is_ok() && line.trim() == "OK"
}

/// Start listening for other instances. Each message is a list of paths
/// (possibly empty, meaning "just focus the window").
pub fn listen(on_message: impl Fn() + Send + 'static) -> Option<Receiver<Vec<PathBuf>>> {
    let name = socket_name().to_ns_name::<GenericNamespaced>().ok()?;
    let listener = ListenerOptions::new().name(name).create_sync().ok()?;
    let (tx, rx) = channel();
    std::thread::Builder::new()
        .name("ipc".into())
        .spawn(move || {
            for conn in listener.incoming() {
                let Ok(conn) = conn else { continue };
                let mut reader = BufReader::new(conn);
                let mut header = String::new();
                if reader.read_line(&mut header).is_err() || header.trim() != "BMPLAYER1" {
                    continue;
                }
                let mut paths = Vec::new();
                loop {
                    let mut line = String::new();
                    match reader.read_line(&mut line) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {
                            let l = line.trim_end_matches(['\r', '\n']);
                            if l == "END" {
                                break;
                            }
                            if !l.is_empty() {
                                paths.push(PathBuf::from(l));
                            }
                        }
                    }
                }
                let _ = reader.get_mut().write_all(b"OK\n");
                if tx.send(paths).is_err() {
                    return;
                }
                on_message();
            }
        })
        .ok()?;
    Some(rx)
}
