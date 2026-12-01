//! Accès JSON-RPC en LECTURE SEULE, cadencé et poli envers les nœuds publics.
//!
//! - une seule requête HTTP à la fois, espacées d'au moins `pause` ;
//! - reprises avec attente croissante sur les refus 429, les erreurs 5xx et les coupures réseau ;
//! - seules des méthodes de LECTURE sont acceptées (`METHODES_PERMISES`) : ce module ne sait pas envoyer de
//!   transaction, et il refuse toute autre méthode avant même de contacter le nœud.

use std::time::{Duration, Instant};

use alloy_primitives::{Address, hex};
use serde_json::{Value, json};
use tokio::sync::Mutex;

use crate::erreur::{Erreur, Resultat};

/// Méthodes JSON-RPC autorisées. Toutes lisent ; aucune n'écrit sur la chaîne.
pub const METHODES_PERMISES: [&str; 6] =
    ["eth_chainId", "eth_blockNumber", "eth_getBlockByNumber", "eth_call", "eth_getLogs", "eth_getCode"];

/// Essais HTTP pour une même requête (refus 429, erreurs 5xx, coupures réseau).
const ESSAIS_HTTP: u32 = 5;
/// Essais pour une demande refusée pour une raison passagère (« request timed out »…).
const ESSAIS_PASSAGERS: u32 = 3;
/// Nombre maximal de demandes dans un même lot HTTP.
pub const TAILLE_LOT_MAX: usize = 20;
/// Attente maximale entre deux essais.
const ATTENTE_MAX: Duration = Duration::from_secs(30);

/// Une demande JSON-RPC : méthode et paramètres.
pub type Demande = (&'static str, Value);

pub struct Rpc {
    client: reqwest::Client,
    url: String,
    pause: Duration,
    /// Instant avant lequel aucune requête ne part. Tenir ce verrou, c'est être la seule requête en vol.
    prochain: Mutex<Option<Instant>>,
}

/// Refuse tout ce qui n'est pas une adresse http(s) complète.
pub fn verifier_url(url: &str) -> Resultat<reqwest::Url> {
    let lue = reqwest::Url::parse(url).map_err(|e| Erreur::Options(format!("adresse « {url} » invalide ({e})")))?;
    if !matches!(lue.scheme(), "http" | "https") || lue.host_str().is_none() {
        return Err(Erreur::Options(format!("adresse « {url} » : seules les adresses http:// ou https:// sont acceptées")));
    }
    Ok(lue)
}

/// Garde-fou de la lecture seule : une méthode hors liste n'est jamais envoyée.
pub fn verifier_methode(methode: &str) -> Resultat<()> {
    if METHODES_PERMISES.contains(&methode) {
        Ok(())
    } else {
        Err(Erreur::Verification(format!("méthode « {methode} » refusée : l'atelier ne fait que des lectures")))
    }
}

impl Rpc {
    pub fn nouveau(url: &str, pause: Duration) -> Resultat<Self> {
        verifier_url(url)?;
        let client = reqwest::Client::builder()
            .user_agent(concat!("atelier-flare/", env!("CARGO_PKG_VERSION"), " (lecture seule)"))
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(40))
            .build()
            .map_err(|e| Erreur::Acces(format!("client HTTP : {e}")))?;
        Ok(Self { client, url: url.to_string(), pause, prochain: Mutex::new(None) })
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    /// Envoie un corps JSON en respectant la cadence, avec reprises sur les incidents passagers.
    async fn poster(&self, corps: &Value) -> Resultat<Value> {
        let mut prochain = self.prochain.lock().await;
        let mut derniere = String::new();
        for essai in 0..ESSAIS_HTTP {
            if let Some(t) = *prochain {
                let attente = t.saturating_duration_since(Instant::now());
                if !attente.is_zero() {
                    tokio::time::sleep(attente).await;
                }
            }
            *prochain = Some(Instant::now() + self.pause);
            match self.client.post(&self.url).json(corps).send().await {
                Ok(rep) => {
                    let statut = rep.status();
                    if statut.is_success() {
                        return rep.json::<Value>().await.map_err(|e| Erreur::Decodage(format!("{} : {e}", self.url)));
                    }
                    if statut.as_u16() == 429 || statut.is_server_error() {
                        derniere = format!("HTTP {statut}");
                        let base = if statut.as_u16() == 429 { 2_000 } else { 1_000 };
                        let attente = attente_annoncee(&rep).unwrap_or(Duration::from_millis(base << essai));
                        tokio::time::sleep(attente.min(ATTENTE_MAX)).await;
                        continue;
                    }
                    // Autre code HTTP (400, 413…) : certains nœuds y mettent une erreur JSON-RPC lisible (relevé le
                    // 01/12/2026 : « eth_getLogs is limited to a 10,000 range » avec le code 413). On la rend telle
                    // quelle, sans reprise : c'est une réponse, pas une panne.
                    let texte = rep.text().await.unwrap_or_default();
                    return match serde_json::from_str::<Value>(&texte) {
                        Ok(v) if v.get("error").is_some() || v.is_array() => Ok(v),
                        _ => Err(Erreur::Acces(format!("{} : HTTP {statut} {}", self.url, extrait(&texte)))),
                    };
                }
                Err(e) => {
                    derniere = if e.is_timeout() { "délai dépassé".to_string() } else { e.to_string() };
                    tokio::time::sleep(Duration::from_millis(1_000 << essai).min(ATTENTE_MAX)).await;
                }
            }
        }
        Err(Erreur::Acces(format!("{} : abandon après {ESSAIS_HTTP} essais ({derniere})", self.url)))
    }

    /// Un appel JSON-RPC. Une erreur passagère du nœud (« request timed out ») est redemandée deux fois.
    pub async fn appel(&self, methode: &'static str, params: Value) -> Resultat<Value> {
        verifier_methode(methode)?;
        let corps = json!({"jsonrpc": "2.0", "id": 1, "method": methode, "params": params});
        let mut essai = 0;
        loop {
            let reponse = self.poster(&corps).await?;
            let resultat = extraire(&reponse, methode);
            match &resultat {
                Err(e @ Erreur::Refus { .. }) if e.est_passagere() && essai + 1 < ESSAIS_PASSAGERS => {
                    tokio::time::sleep(Duration::from_millis(1_000 << essai)).await;
                    essai += 1;
                }
                _ => return resultat,
            }
        }
    }

    /// Lot JSON-RPC (découpé en paquets de `TAILLE_LOT_MAX`) : chaque demande réussit ou échoue pour elle-même, et
    /// les résultats sont rendus dans l'ordre des demandes. Les demandes refusées pour une raison passagère sont
    /// redemandées, seules, deux fois au plus.
    pub async fn lot_souple(&self, demandes: &[Demande]) -> Resultat<Vec<Resultat<Value>>> {
        for (methode, _) in demandes {
            verifier_methode(methode)?;
        }
        let mut sortie: Vec<Option<Resultat<Value>>> = demandes.iter().map(|_| None).collect();
        let mut a_faire: Vec<usize> = (0..demandes.len()).collect();
        let mut essai = 0u32;
        while !a_faire.is_empty() {
            let dernier_essai = essai + 1 >= ESSAIS_PASSAGERS;
            let mut a_refaire = Vec::new();
            for paquet in a_faire.chunks(TAILLE_LOT_MAX) {
                let corps = Value::Array(
                    paquet
                        .iter()
                        .filter_map(|&i| {
                            demandes.get(i).map(|(m, p)| json!({"jsonrpc": "2.0", "id": i, "method": m, "params": p}))
                        })
                        .collect(),
                );
                let reponse = self.poster(&corps).await?;
                let mut recues = repartir(&reponse, paquet, demandes);
                for &i in paquet {
                    let methode = demandes.get(i).map_or("?", |(m, _)| *m);
                    match recues.iter().position(|(j, _)| *j == i).map(|p| recues.swap_remove(p).1) {
                        Some(Err(e)) if e.est_passagere() && !dernier_essai => a_refaire.push(i),
                        None if !dernier_essai => a_refaire.push(i),
                        Some(r) => ranger(&mut sortie, i, r),
                        None => ranger(&mut sortie, i, Err(Erreur::Acces(format!("{methode} : pas de réponse dans le lot")))),
                    }
                }
            }
            if a_refaire.is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(1_000 << essai)).await;
            essai += 1;
            a_faire = a_refaire;
        }
        Ok(sortie
            .into_iter()
            .enumerate()
            .map(|(i, r)| r.unwrap_or_else(|| Err(Erreur::Acces(format!("demande n° {i} : pas de réponse")))))
            .collect())
    }

    /// Lot JSON-RPC où TOUTES les demandes doivent réussir (la première erreur fait échouer le lot).
    pub async fn lot(&self, demandes: &[Demande]) -> Resultat<Vec<Value>> {
        self.lot_souple(demandes).await?.into_iter().collect()
    }

    /// Identifiant de la chaîne servie par ce nœud.
    pub async fn chaine(&self) -> Resultat<u64> {
        hex_u64(&self.appel("eth_chainId", json!([])).await?, "eth_chainId")
    }

    /// Refuse de continuer si le nœud ne sert pas la chaîne attendue.
    pub async fn verifier_chaine(&self, attendue: u64) -> Resultat<()> {
        let lue = self.chaine().await?;
        if lue != attendue {
            return Err(Erreur::Verification(format!(
                "le nœud {} sert la chaîne {lue}, l'atelier attend Flare ({attendue})",
                self.url
            )));
        }
        Ok(())
    }

    /// Numéro et heure (secondes Unix) du dernier bloc.
    pub async fn dernier_bloc(&self) -> Resultat<(u64, u64)> {
        let b = self.appel("eth_getBlockByNumber", json!(["latest", false])).await?;
        let numero = b.get("number").ok_or_else(|| Erreur::Decodage("bloc sans numéro".into()))?;
        let heure = b.get("timestamp").ok_or_else(|| Erreur::Decodage("bloc sans heure".into()))?;
        Ok((hex_u64(numero, "numéro du bloc")?, hex_u64(heure, "heure du bloc")?))
    }

    /// Numéro du dernier bloc (plus léger que `dernier_bloc`).
    pub async fn numero_dernier_bloc(&self) -> Resultat<u64> {
        hex_u64(&self.appel("eth_blockNumber", json!([])).await?, "eth_blockNumber")
    }

    /// Un `eth_call` au bloc donné ; renvoie les octets du résultat.
    pub async fn lire(&self, cible: Address, donnees: &[u8], bloc: u64) -> Resultat<Vec<u8>> {
        let (methode, params) = lecture(cible, donnees, bloc);
        octets(&self.appel(methode, params).await?)
    }
}

fn ranger(sortie: &mut [Option<Resultat<Value>>], i: usize, r: Resultat<Value>) {
    if let Some(place) = sortie.get_mut(i) {
        *place = Some(r);
    }
}

/// Répartit la réponse d'un paquet : (rang de la demande, résultat). Si le nœud a répondu par UNE erreur pour tout le
/// paquet (lots refusés, surcharge…), chaque demande reçoit cette erreur.
fn repartir(reponse: &Value, paquet: &[usize], demandes: &[Demande]) -> Vec<(usize, Resultat<Value>)> {
    let methode = |i: usize| demandes.get(i).map_or("?", |(m, _)| *m);
    match reponse.as_array() {
        Some(liste) => liste
            .iter()
            .filter_map(|element| {
                let i = element.get("id").and_then(Value::as_u64).and_then(|i| usize::try_from(i).ok())?;
                paquet.contains(&i).then(|| (i, extraire(element, methode(i))))
            })
            .collect(),
        None => paquet
            .iter()
            .map(|&i| {
                let e = match extraire(reponse, methode(i)) {
                    Err(e) => e,
                    Ok(_) => Erreur::Decodage(format!("{} : réponse unique à un lot", methode(i))),
                };
                (i, Err(e))
            })
            .collect(),
    }
}

/// Délai demandé par le nœud dans l'en-tête `Retry-After` (en secondes), s'il y en a un.
fn attente_annoncee(rep: &reqwest::Response) -> Option<Duration> {
    let valeur = rep.headers().get(reqwest::header::RETRY_AFTER)?.to_str().ok()?;
    valeur.trim().parse::<u64>().ok().map(Duration::from_secs)
}

/// Début d'un texte, pour un message d'erreur lisible.
fn extrait(texte: &str) -> String {
    texte.chars().filter(|c| !c.is_control()).take(160).collect()
}

/// Paramètres d'un `eth_call` au bloc donné (toute une lecture se fait au même bloc : état cohérent).
pub fn lecture(cible: Address, donnees: &[u8], bloc: u64) -> Demande {
    ("eth_call", json!([{"to": cible.to_string(), "data": hex::encode_prefixed(donnees)}, format!("0x{bloc:x}")]))
}

/// Convertit un résultat JSON hexadécimal en octets.
pub fn octets(v: &Value) -> Resultat<Vec<u8>> {
    let s = v.as_str().ok_or_else(|| Erreur::Decodage(format!("résultat non hexadécimal : {}", extrait(&v.to_string()))))?;
    hex::decode(s).map_err(|e| Erreur::Decodage(format!("hexadécimal invalide : {e}")))
}

/// Lit un nombre JSON-RPC (« 0x1a2b »).
pub fn hex_u64(v: &Value, quoi: &str) -> Resultat<u64> {
    let s = v.as_str().ok_or_else(|| Erreur::Decodage(format!("{quoi} : valeur absente")))?;
    u64::from_str_radix(s.trim_start_matches("0x"), 16).map_err(|e| Erreur::Decodage(format!("{quoi} : {e}")))
}

/// Résultat d'une réponse JSON-RPC, ou l'erreur annoncée par le nœud.
pub fn extraire(rep: &Value, methode: &str) -> Resultat<Value> {
    if let Some(e) = rep.get("error") {
        let code = e.get("code").and_then(Value::as_i64).unwrap_or(0);
        let message = e.get("message").and_then(Value::as_str).map_or_else(|| extrait(&e.to_string()), extrait);
        return Err(Erreur::Refus { methode: methode.to_string(), code, message });
    }
    rep.get("result").cloned().ok_or_else(|| Erreur::Decodage(format!("{methode} : réponse sans résultat")))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::essais::faux_noeud;

    #[test]
    fn seules_les_lectures_sont_permises() {
        for m in METHODES_PERMISES {
            assert!(verifier_methode(m).is_ok());
        }
        for m in ["eth_sendRawTransaction", "eth_sendTransaction", "eth_sign", "personal_sign", "eth_signTypedData_v4"] {
            assert!(verifier_methode(m).is_err(), "{m} doit être refusée");
        }
    }

    #[test]
    fn adresses_de_noeud() {
        assert!(verifier_url("https://flare-api.flare.network/ext/C/rpc").is_ok());
        assert!(verifier_url("http://127.0.0.1:9650/ext/bc/C/rpc").is_ok());
        assert!(verifier_url("file:///etc/passwd").is_err());
        assert!(verifier_url("pas une adresse").is_err());
    }

    #[test]
    fn erreur_json_rpc_lisible() {
        let rep =
            json!({"jsonrpc": "2.0", "id": 1, "error": {"code": -32614, "message": "eth_getLogs is limited to a 10,000 range"}});
        match extraire(&rep, "eth_getLogs") {
            Err(Erreur::Refus { code, message, .. }) => {
                assert_eq!(code, -32614);
                assert_eq!(message, "eth_getLogs is limited to a 10,000 range");
            }
            autre => panic!("attendu un refus, obtenu {autre:?}"),
        }
        assert_eq!(extraire(&json!({"id": 1, "result": "0x0e"}), "eth_chainId").unwrap(), json!("0x0e"));
        assert_eq!(hex_u64(&json!("0x0e"), "x").unwrap(), 14);
    }

    /// Les réponses d'un lot arrivent dans le désordre ; une demande refusée n'empêche pas les autres.
    #[tokio::test]
    async fn lot_souple_dans_l_ordre_avec_refus_isole() {
        fn repondre(_: usize, d: &Value) -> (u16, Value) {
            let mut liste: Vec<Value> = d
                .as_array()
                .unwrap()
                .iter()
                .map(|x| {
                    let id = x["id"].clone();
                    if id == json!(1) {
                        json!({"jsonrpc": "2.0", "id": id, "error": {"code": 3, "message": "execution reverted"}})
                    } else {
                        json!({"jsonrpc": "2.0", "id": id, "result": format!("0x{:02x}", id.as_u64().unwrap())})
                    }
                })
                .collect();
            liste.reverse();
            (200, Value::Array(liste))
        }
        let (url, _) = faux_noeud(repondre);
        let rpc = Rpc::nouveau(&url, Duration::from_millis(1)).unwrap();
        let demandes: Vec<Demande> = (0..3).map(|_| ("eth_blockNumber", json!([]))).collect();
        let r = rpc.lot_souple(&demandes).await.unwrap();
        assert_eq!(r[0].as_ref().unwrap(), &json!("0x00"));
        assert!(matches!(r[1], Err(Erreur::Refus { .. })));
        assert_eq!(r[2].as_ref().unwrap(), &json!("0x02"));
        assert!(rpc.lot(&demandes).await.is_err());
    }

    /// Une erreur JSON-RPC rendue avec un code HTTP 413 est une réponse (pas de reprise) ; une erreur 500 est reprise.
    #[tokio::test]
    async fn codes_http_413_et_500() {
        fn repondre(rang: usize, _: &Value) -> (u16, Value) {
            match rang {
                0 => (
                    413,
                    json!({"jsonrpc": "2.0", "id": 1, "error": {"code": -32614, "message": "eth_getLogs is limited to a 10,000 range"}}),
                ),
                1 => (500, json!({})),
                _ => (200, json!({"jsonrpc": "2.0", "id": 1, "result": []})),
            }
        }
        let (url, compteur) = faux_noeud(repondre);
        let rpc = Rpc::nouveau(&url, Duration::from_millis(1)).unwrap();
        let e = rpc.appel("eth_getLogs", json!([{}])).await.unwrap_err();
        assert!(e.to_string().contains("10,000 range"), "{e}");
        assert_eq!(*compteur.lock().unwrap(), 1, "pas de reprise sur un refus explicite");
        assert_eq!(rpc.appel("eth_getLogs", json!([{}])).await.unwrap(), json!([]));
        assert_eq!(*compteur.lock().unwrap(), 3, "une reprise après l'erreur 500");
    }

    #[tokio::test]
    async fn une_methode_d_ecriture_ne_part_jamais() {
        // Aucun nœud n'écoute à cette adresse : si la requête partait, l'erreur serait une erreur d'accès.
        let rpc = Rpc::nouveau("http://127.0.0.1:9", Duration::from_millis(1)).unwrap();
        let e = rpc.appel("eth_sendRawTransaction", json!(["0x00"])).await.unwrap_err();
        assert!(matches!(e, Erreur::Verification(_)), "{e}");
    }
}
