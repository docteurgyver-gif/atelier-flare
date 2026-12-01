//! Outils communs aux essais automatiques (compilés seulement pour `cargo test`).
#![allow(clippy::unwrap_used)]

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex as Verrou};

use serde_json::Value;

/// Faux nœud JSON-RPC local (connexions gardées ouvertes). `repondre` reçoit chaque demande décodée et rend
/// (code HTTP, corps JSON).
pub fn faux_noeud(repondre: fn(usize, &Value) -> (u16, Value)) -> (String, Arc<Verrou<usize>>) {
    let ecoute = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", ecoute.local_addr().unwrap());
    let compteur = Arc::new(Verrou::new(0usize));
    let compte = Arc::clone(&compteur);
    std::thread::spawn(move || {
        for connexion in ecoute.incoming() {
            let Ok(mut c) = connexion else { return };
            let compte = Arc::clone(&compte);
            std::thread::spawn(move || {
                let mut tampon: Vec<u8> = Vec::new();
                let mut morceau = [0u8; 4096];
                loop {
                    let fin_entetes = loop {
                        if let Some(i) = tampon.windows(4).position(|w| w == b"\r\n\r\n") {
                            break i + 4;
                        }
                        match c.read(&mut morceau) {
                            Ok(n) if n > 0 => tampon.extend_from_slice(&morceau[..n]),
                            _ => return,
                        }
                    };
                    let entetes = String::from_utf8_lossy(&tampon[..fin_entetes]).to_ascii_lowercase();
                    let longueur: usize = entetes
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .and_then(|v| v.trim().parse().ok())
                        .unwrap_or(0);
                    while tampon.len() < fin_entetes + longueur {
                        match c.read(&mut morceau) {
                            Ok(n) if n > 0 => tampon.extend_from_slice(&morceau[..n]),
                            _ => return,
                        }
                    }
                    let demande: Value =
                        serde_json::from_slice(&tampon[fin_entetes..fin_entetes + longueur]).unwrap_or(Value::Null);
                    tampon.drain(..fin_entetes + longueur);
                    let rang = {
                        let mut n = compte.lock().unwrap();
                        *n += 1;
                        *n - 1
                    };
                    let (statut, corps) = repondre(rang, &demande);
                    let corps = corps.to_string();
                    let reponse = format!(
                        "HTTP/1.1 {statut} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{corps}",
                        corps.len()
                    );
                    if c.write_all(reponse.as_bytes()).is_err() {
                        return;
                    }
                }
            });
        }
    });
    (url, compteur)
}
