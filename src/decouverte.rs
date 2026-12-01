//! Découverte des marchés Morpho Blue sur Flare, SUR LA CHAÎNE : lecture des événements `CreateMarket` émis par
//! Morpho depuis son déploiement, par tranches de blocs bornées, avec une cache locale. Aux lancements suivants,
//! seuls les nouveaux blocs sont relus.
//!
//! Chaque marché trouvé est vérifié : l'empreinte keccak256 de ses paramètres (les données de l'événement) doit
//! redonner son identifiant (le sujet indexé de l'événement).

use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::{Duration, Instant};

use alloy_primitives::{Address, B256};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::abi;
use crate::adresses::{CHAINE_FLARE, MORPHO, MORPHO_BLOC_DEPLOIEMENT};
use crate::erreur::{Erreur, Resultat};
use crate::morpho::{self, MarketParams};
use crate::rpc::{Rpc, hex_u64, lecture, octets};
use crate::texte::{duree, nombre};

/// Version du format du fichier de cache.
const VERSION_CACHE: u32 = 1;
/// Taille de départ d'une tranche, en blocs ; elle s'adapte à la limite annoncée par le nœud.
const TRANCHE_DEPART: u64 = 100_000;
/// Taille maximale d'une tranche quand le nœud n'annonce aucune limite.
const TRANCHE_MAX: u64 = 1_000_000;
/// Au-delà de ce nombre de requêtes restantes, la lecture serait déraisonnable pour un nœud public : on s'arrête.
const REQUETES_MAX: u64 = 10_000;
/// Refus « plage trop grande » de suite avant d'accepter la limite annoncée. Un nœud public peut répartir les
/// requêtes entre des serveurs réglés différemment : le 01/12/2026, le nœud officiel a refusé plus de 30 blocs à
/// 16 h 20, puis accepté 1 000 000 de blocs à 16 h 50.
const REFUS_AVANT_LIMITE: u32 = 3;
/// En dessous de ce nombre de requêtes restantes, une limite annoncée est acceptée tout de suite.
const PETIT_RESTE: u64 = 200;
/// Pause entre deux requêtes vers un nœud de journaux distinct du nœud principal (au plus 5 requêtes par seconde).
#[cfg(not(test))]
pub const PAUSE_JOURNAUX: Duration = Duration::from_millis(200);
#[cfg(test)]
pub const PAUSE_JOURNAUX: Duration = Duration::ZERO;
/// Pause avant de réessayer une plage refusée (multipliée par le nombre de refus de suite).
#[cfg(not(test))]
const PAUSE_REFUS: Duration = Duration::from_secs(1);
#[cfg(test)]
const PAUSE_REFUS: Duration = Duration::from_millis(5);
/// Pendant une longue lecture, la cache est écrite au moins toutes les 20 secondes (une coupure ne perd presque rien).
const ECRITURE_PERIODE: Duration = Duration::from_secs(20);
/// Un point d'étape est affiché toutes les 5 secondes.
const PROGRES_PERIODE: Duration = Duration::from_secs(5);
/// Échecs de suite tolérés avant d'abandonner (chaque échec a déjà eu ses propres reprises).
const ECHECS_MAX: u32 = 8;

/// Un marché Morpho connu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MarcheConnu {
    pub id: B256,
    /// Bloc de l'événement `CreateMarket` (0 si le marché a été donné à la main avec `--marche`).
    pub bloc: u64,
    pub params: MarketParams,
}

/// Contenu du fichier de cache.
#[derive(Debug, Serialize, Deserialize)]
struct Cache {
    version: u32,
    chaine: u64,
    morpho: Address,
    bloc_deploiement: u64,
    /// Dernier bloc dont les journaux ont été lus : tout ce qui précède est connu.
    dernier_bloc_lu: u64,
    marches: Vec<MarcheConnu>,
}

impl Cache {
    fn neuve() -> Self {
        Cache {
            version: VERSION_CACHE,
            chaine: CHAINE_FLARE,
            morpho: MORPHO,
            bloc_deploiement: MORPHO_BLOC_DEPLOIEMENT,
            dernier_bloc_lu: MORPHO_BLOC_DEPLOIEMENT - 1,
            marches: Vec::new(),
        }
    }

    /// Une cache n'est reprise que si elle parle du même Morpho sur la même chaîne, et si chaque marché est cohérent.
    fn valide(&self) -> Result<(), String> {
        if self.version != VERSION_CACHE {
            return Err(format!("format {} (attendu {VERSION_CACHE})", self.version));
        }
        if self.chaine != CHAINE_FLARE || self.morpho != MORPHO || self.bloc_deploiement != MORPHO_BLOC_DEPLOIEMENT {
            return Err("elle décrit une autre chaîne ou un autre contrat".into());
        }
        if self.dernier_bloc_lu < MORPHO_BLOC_DEPLOIEMENT - 1 {
            return Err("dernier bloc lu incohérent".into());
        }
        if let Some(m) = self.marches.iter().find(|m| m.params.id() != m.id) {
            return Err(format!("le marché {} ne correspond pas à ses paramètres", m.id));
        }
        Ok(())
    }
}

/// Résultat d'une découverte.
pub struct Decouverte {
    pub marches: Vec<MarcheConnu>,
    /// Journaux lus jusqu'à ce bloc inclus.
    pub lu_jusqu_a: u64,
    pub cache: PathBuf,
}

/// Emplacement de la cache : `$XDG_CACHE_HOME/atelier-flare/`, sinon `~/.cache/atelier-flare/`
/// (sous Windows : `%LOCALAPPDATA%\atelier-flare\`).
pub fn chemin_cache() -> Resultat<PathBuf> {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
        .or_else(|| std::env::var_os("LOCALAPPDATA").map(PathBuf::from))
        .ok_or_else(|| {
            Erreur::Fichier(std::io::Error::other("aucun dossier de cache trouvé (ni XDG_CACHE_HOME, ni HOME, ni LOCALAPPDATA)"))
        })?;
    Ok(base.join("atelier-flare").join("marches-morpho-flare.json"))
}

fn lire_cache(chemin: &Path) -> Option<Cache> {
    let texte = std::fs::read_to_string(chemin).ok()?;
    match serde_json::from_str::<Cache>(&texte) {
        Ok(c) => match c.valide() {
            Ok(()) => Some(c),
            Err(raison) => {
                eprintln!("Cache {} ignorée ({raison}) : relecture depuis le déploiement de Morpho.", chemin.display());
                None
            }
        },
        Err(e) => {
            eprintln!("Cache {} illisible ({e}) : relecture depuis le déploiement de Morpho.", chemin.display());
            None
        }
    }
}

/// Écrit la cache en entier dans un fichier provisoire, puis le renomme : jamais de fichier à moitié écrit.
fn ecrire_cache(chemin: &Path, cache: &Cache) -> Resultat<()> {
    if let Some(dossier) = chemin.parent() {
        std::fs::create_dir_all(dossier)?;
    }
    let texte = serde_json::to_string_pretty(cache).map_err(|e| Erreur::Decodage(format!("écriture de la cache : {e}")))?;
    let provisoire = chemin.with_extension("json.tmp");
    std::fs::write(&provisoire, texte)?;
    std::fs::rename(&provisoire, chemin)?;
    Ok(())
}

/// Limite de plage annoncée par un nœud dans son message d'erreur, en nombre de blocs.
/// Messages relevés le 01/12/2026 : « requested too many blocks from … to …, maximum is set to 30 » (nœud officiel)
/// et « eth_getLogs is limited to a 10,000 range » (nœud QuickNode).
pub fn limite_annoncee(message: &str) -> Option<u64> {
    let m = message.to_ascii_lowercase();
    ["maximum is set to ", "limited to a ", "maximum block range: ", "max block range: ", "max range: "].iter().find_map(
        |motif| {
            let reste = &m[m.find(motif)? + motif.len()..];
            let chiffres: String =
                reste.chars().take_while(|c| c.is_ascii_digit() || *c == ',' || *c == '_').filter(char::is_ascii_digit).collect();
            chiffres.parse::<u64>().ok().filter(|&n| n >= 1)
        },
    )
}

/// Lit et vérifie un journal `CreateMarket`.
pub fn lire_journal(j: &Value) -> Resultat<MarcheConnu> {
    let texte =
        |champ: &str| j.get(champ).and_then(Value::as_str).ok_or_else(|| Erreur::Decodage(format!("journal sans « {champ} »")));
    let emetteur = Address::from_str(texte("address")?).map_err(|e| Erreur::Decodage(format!("journal : adresse ({e})")))?;
    if emetteur != MORPHO {
        return Err(Erreur::Verification(format!("journal émis par {emetteur}, pas par Morpho")));
    }
    let sujets = j.get("topics").and_then(Value::as_array).ok_or_else(|| Erreur::Decodage("journal sans sujets".into()))?;
    let sujet = |i: usize| -> Resultat<B256> {
        let s = sujets.get(i).and_then(Value::as_str).ok_or_else(|| Erreur::Decodage(format!("journal : sujet {i} absent")))?;
        B256::from_str(s).map_err(|e| Erreur::Decodage(format!("journal : sujet {i} ({e})")))
    };
    if sujet(0)? != abi::sujet(abi::SIG_CREATE_MARKET) {
        return Err(Erreur::Verification("journal qui n'est pas un CreateMarket".into()));
    }
    let id = sujet(1)?;
    let donnees = octets(j.get("data").unwrap_or(&Value::Null))?;
    if donnees.len() != 5 * 32 {
        return Err(Erreur::Decodage(format!("CreateMarket : {} octets de données, 160 attendus", donnees.len())));
    }
    let params = MarketParams::lire(&donnees, 0)?;
    if params.id() != id {
        return Err(Erreur::Verification(format!("CreateMarket : l'identifiant {id} ne correspond pas aux paramètres")));
    }
    let bloc = hex_u64(j.get("blockNumber").unwrap_or(&Value::Null), "bloc du journal")?;
    Ok(MarcheConnu { id, bloc, params })
}

/// Rend les marchés connus, après avoir lu les journaux de Morpho jusqu'au bloc `jusqu_a` (au plus).
pub async fn decouvrir(journaux: &Rpc, jusqu_a: u64, chemin: &Path) -> Resultat<Decouverte> {
    let mut cache = lire_cache(chemin).unwrap_or_else(Cache::neuve);
    let fin = jusqu_a.min(journaux.numero_dernier_bloc().await?);
    let depart = cache.dernier_bloc_lu + 1;
    let sujet = abi::sujet(abi::SIG_CREATE_MARKET);
    let mut a = depart;
    let mut tranche = TRANCHE_DEPART;
    // Limite annoncée par le nœud et acceptée (après plusieurs refus de suite).
    let mut plafond: Option<u64> = None;
    let (mut succes, mut echecs, mut refus) = (0u32, 0u32, 0u32);
    let mut derniere_ecriture = Instant::now();
    let mut dernier_progres = Instant::now();
    let mut annonce_faite = false;
    let mut nouveaux = false;
    while a <= fin {
        let b = a.saturating_add(tranche - 1).min(fin);
        let filtre = json!([{
            "address": MORPHO.to_string(),
            "fromBlock": format!("0x{a:x}"),
            "toBlock": format!("0x{b:x}"),
            "topics": [sujet.to_string()],
        }]);
        match journaux.appel("eth_getLogs", filtre).await {
            Ok(v) => {
                let liste =
                    v.as_array().ok_or_else(|| Erreur::Decodage("eth_getLogs : la réponse n'est pas une liste".into()))?;
                for j in liste {
                    if j.get("removed").and_then(Value::as_bool) == Some(true) {
                        continue;
                    }
                    let m = lire_journal(j)?;
                    if !cache.marches.iter().any(|connu| connu.id == m.id) {
                        cache.marches.push(m);
                    }
                }
                cache.dernier_bloc_lu = b;
                nouveaux = true;
                a = b + 1;
                echecs = 0;
                refus = 0;
                succes += 1;
                if plafond.is_none() && succes >= 3 && tranche < TRANCHE_MAX {
                    tranche = (tranche * 2).min(TRANCHE_MAX);
                    succes = 0;
                }
                if derniere_ecriture.elapsed() >= ECRITURE_PERIODE {
                    ecrire_cache(chemin, &cache)?;
                    derniere_ecriture = Instant::now();
                }
                if dernier_progres.elapsed() >= PROGRES_PERIODE && a <= fin {
                    let fait = (b - depart + 1) as f64 / (fin - depart + 1) as f64 * 100.0;
                    eprintln!(
                        "  … journaux de Morpho lus jusqu'au bloc {} sur {} ({} %), {} marché(s) trouvé(s)",
                        nombre(b as f64, 0),
                        nombre(fin as f64, 0),
                        nombre(fait, 0),
                        cache.marches.len()
                    );
                    dernier_progres = Instant::now();
                }
            }
            Err(Erreur::Refus { message, .. }) if limite_annoncee(&message).is_some() => {
                let n = limite_annoncee(&message).unwrap_or(1);
                succes = 0;
                if plafond.is_some_and(|p| tranche <= p) {
                    // La limite est déjà appliquée et pourtant refusée : le nœud la compte autrement, on réduit encore.
                    echecs += 1;
                    if echecs >= ECHECS_MAX {
                        if nouveaux {
                            ecrire_cache(chemin, &cache)?;
                        }
                        return Err(Erreur::Verification(format!(
                            "le nœud {} refuse toutes les plages : {message}",
                            journaux.url()
                        )));
                    }
                    tranche = (tranche / 2).max(1);
                    continue;
                }
                refus += 1;
                let restantes = (fin - a + 1).div_ceil(n);
                if restantes > PETIT_RESTE && refus < REFUS_AVANT_LIMITE {
                    // Un autre serveur du même nœud acceptera peut-être cette plage : nouvel essai après une pause.
                    tokio::time::sleep(PAUSE_REFUS * refus).await;
                    continue;
                }
                if restantes > REQUETES_MAX {
                    if nouveaux {
                        ecrire_cache(chemin, &cache)?;
                    }
                    return Err(Erreur::PlageEtroite { noeud: journaux.url().to_string(), blocs: n, requetes: restantes });
                }
                plafond = Some(n);
                tranche = n;
                if !annonce_faite && restantes > PETIT_RESTE {
                    eprintln!(
                        "Lecture de l'historique de Morpho : environ {} requêtes de {} blocs (≈ {}). Une seule fois : \
                         la suite est gardée dans {}.",
                        nombre(restantes as f64, 0),
                        nombre(n as f64, 0),
                        duree(restantes * 3 / 10),
                        chemin.display()
                    );
                    annonce_faite = true;
                }
            }
            Err(e) => {
                echecs += 1;
                if echecs >= ECHECS_MAX {
                    if nouveaux {
                        ecrire_cache(chemin, &cache)?;
                    }
                    return Err(e);
                }
                // Une plage trop grande peut aussi se traduire par un délai dépassé : on la réduit.
                tranche = (tranche / 2).max(1);
                tokio::time::sleep(Duration::from_millis(500 * u64::from(echecs))).await;
            }
        }
    }
    if nouveaux {
        ecrire_cache(chemin, &cache)?;
    }
    let mut marches = cache.marches;
    marches.sort_by_key(|m| (m.bloc, m.id));
    Ok(Decouverte { marches, lu_jusqu_a: cache.dernier_bloc_lu, cache: chemin.to_path_buf() })
}

/// Découverte, avec passage au nœud de `secours` si le nœud des journaux n'accepte que de petites plages de blocs.
/// La cache écrite par le premier nœud n'est pas perdue : le secours reprend où il s'est arrêté.
pub async fn decouvrir_avec_secours(journaux: &Rpc, secours: Option<&str>, jusqu_a: u64, chemin: &Path) -> Resultat<Decouverte> {
    match (decouvrir(journaux, jusqu_a, chemin).await, secours) {
        (Err(Erreur::PlageEtroite { blocs, .. }), Some(url)) => {
            eprintln!(
                "Le nœud {} ne lit les journaux que par {blocs} blocs en ce moment : relecture par le second nœud public \
                 listé par la documentation de Flare ({url}).",
                journaux.url()
            );
            let noeud = Rpc::nouveau(url, PAUSE_JOURNAUX)?;
            noeud.verifier_chaine(CHAINE_FLARE).await?;
            decouvrir(&noeud, jusqu_a, chemin).await
        }
        (resultat, _) => resultat,
    }
}

/// Marchés indiqués à la main (`--marche`) : paramètres relus sur la chaîne avec `idToMarketParams`, puis vérifiés.
pub async fn marches_donnes(rpc: &Rpc, ids: &[B256], bloc: u64) -> Resultat<Vec<MarcheConnu>> {
    let demandes: Vec<_> = ids.iter().map(|id| lecture(MORPHO, &morpho::appel_id_to_market_params(*id), bloc)).collect();
    let reponses = rpc.lot(&demandes).await?;
    ids.iter()
        .zip(reponses)
        .map(|(id, v)| Ok(MarcheConnu { id: *id, bloc: 0, params: morpho::lire_params_verifies(&octets(&v)?, *id)? }))
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use alloy_primitives::{address, hex, uint};

    use super::*;

    #[test]
    fn limites_annoncees_par_les_noeuds() {
        assert_eq!(limite_annoncee("requested too many blocks from 75836970 to 75837000, maximum is set to 30"), Some(30));
        assert_eq!(limite_annoncee("eth_getLogs is limited to a 10,000 range"), Some(10_000));
        assert_eq!(limite_annoncee("exceed maximum block range: 5000"), Some(5_000));
        assert_eq!(limite_annoncee("query returned more than 10000 results"), None);
        assert_eq!(limite_annoncee("maximum is set to 0"), None);
    }

    /// Paramètres du marché FXRP/USD₮0, relus sur la chaîne le 01/12/2026 par `idToMarketParams`.
    fn params() -> MarketParams {
        MarketParams {
            loan_token: address!("e7cd86e13AC4309349F30B3435a9d337750fC82D"),
            collateral_token: address!("Ad552A648C74D49E10027AB8a618A3ad4901c5bE"),
            oracle: address!("183fe314130c9d4C1dcdC9695DAe6C92d913d29A"),
            irm: address!("E5B5627C5973AfAE1928a6b8e5c1D6AABFEC8a7a"),
            lltv: uint!(770_000_000_000_000_000_U256),
        }
    }

    /// Journal tel que le rend `eth_getLogs` (bloc de création de ce marché : 54 580 491, relu le 01/12/2026).
    fn journal(donnees: &[u8]) -> Value {
        json!({
            "address": "0xf4346f5132e810f80a28487a79c7559d9797e8b0",
            "topics": [
                "0xac4b2400f169220b0c0afdde7a0b32e775ba727ea1cb30b35f935cdaab8683ac",
                "0x2f31ab3fc12d6d10d1de9e5c74053126f03ac1f80a2e6d69d36a411fef7d942f"
            ],
            "data": hex::encode_prefixed(donnees),
            "blockNumber": "0x340d50b",
            "removed": false
        })
    }

    #[test]
    fn journal_create_market_verifie() {
        let m = lire_journal(&journal(&params().mots().concat())).unwrap();
        assert_eq!(m.id, params().id());
        assert_eq!(m.bloc, 54_580_491);
        assert_eq!(m.params, params());
        // Données altérées (LLTV changée) : l'empreinte ne correspond plus, le journal est refusé.
        let mut faux = params();
        faux.lltv = uint!(860_000_000_000_000_000_U256);
        assert!(lire_journal(&journal(&faux.mots().concat())).is_err());
        // Émetteur qui n'est pas Morpho : refusé.
        let mut autre = journal(&params().mots().concat());
        autre["address"] = json!("0x0000000000000000000000000000000000000001");
        assert!(lire_journal(&autre).is_err());
    }

    /// Bloc où le faux nœud place un CreateMarket.
    const BLOC_MARCHE: u64 = MORPHO_BLOC_DEPLOIEMENT + 150_000;

    /// Faux nœud de journaux : dernier bloc `tete`, plages limitées à `limite` blocs (message du nœud officiel).
    fn reponse_journaux(d: &Value, tete: u64, limite: u64) -> (u16, Value) {
        let id = d["id"].clone();
        match d["method"].as_str() {
            Some("eth_chainId") => (200, json!({"jsonrpc": "2.0", "id": id, "result": "0xe"})),
            Some("eth_blockNumber") => (200, json!({"jsonrpc": "2.0", "id": id, "result": format!("0x{tete:x}")})),
            Some("eth_getLogs") => {
                let lire = |champ: &str| {
                    u64::from_str_radix(d["params"][0][champ].as_str().unwrap().trim_start_matches("0x"), 16).unwrap()
                };
                let (de, a) = (lire("fromBlock"), lire("toBlock"));
                if a - de + 1 > limite {
                    let message = format!("requested too many blocks from {de} to {a}, maximum is set to {limite}");
                    return (200, json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32000, "message": message}}));
                }
                let mut journaux = Vec::new();
                if (de..=a).contains(&BLOC_MARCHE) {
                    let mut j = journal(&params().mots().concat());
                    j["blockNumber"] = json!(format!("0x{BLOC_MARCHE:x}"));
                    journaux.push(j);
                }
                (200, json!({"jsonrpc": "2.0", "id": id, "result": journaux}))
            }
            _ => (200, json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "method not found"}})),
        }
    }

    fn dossier_d_essai(nom: &str) -> PathBuf {
        std::env::temp_dir().join(format!("atelier-flare-{nom}-{}", std::process::id()))
    }

    /// Le nœud annonce une limite de 1 000 blocs : trois refus de suite (un autre serveur aurait pu accepter), puis
    /// la limite est appliquée et l'historique lu en entier. Au lancement suivant, la cache suffit.
    #[tokio::test]
    async fn decouverte_avec_une_limite_annoncee() {
        fn repondre(_: usize, d: &Value) -> (u16, Value) {
            reponse_journaux(d, MORPHO_BLOC_DEPLOIEMENT + 299_999, 1_000)
        }
        let (url, compteur) = crate::essais::faux_noeud(repondre);
        let rpc = Rpc::nouveau(&url, Duration::ZERO).unwrap();
        let dossier = dossier_d_essai("limite");
        let chemin = dossier.join("marches.json");
        let d = decouvrir(&rpc, u64::MAX, &chemin).await.unwrap();
        assert_eq!(d.marches.len(), 1);
        assert_eq!(d.marches[0].bloc, BLOC_MARCHE);
        assert_eq!(d.marches[0].id, params().id());
        assert_eq!(d.lu_jusqu_a, MORPHO_BLOC_DEPLOIEMENT + 299_999);
        // 1 eth_blockNumber + 3 refus + 300 tranches de 1 000 blocs.
        assert_eq!(*compteur.lock().unwrap(), 304);
        let encore = decouvrir(&rpc, u64::MAX, &chemin).await.unwrap();
        assert_eq!(encore.marches, d.marches);
        assert_eq!(*compteur.lock().unwrap(), 305, "seul eth_blockNumber est redemandé");
        std::fs::remove_dir_all(&dossier).unwrap();
    }

    /// Le nœud n'accepte que 30 blocs : relire 400 000 blocs demanderait 13 334 requêtes. L'outil refuse après trois
    /// essais, sans inonder le nœud.
    #[tokio::test]
    async fn noeud_trop_etroit_refuse_poliment() {
        fn repondre(_: usize, d: &Value) -> (u16, Value) {
            reponse_journaux(d, MORPHO_BLOC_DEPLOIEMENT + 399_999, 30)
        }
        let (url, compteur) = crate::essais::faux_noeud(repondre);
        let rpc = Rpc::nouveau(&url, Duration::ZERO).unwrap();
        let dossier = dossier_d_essai("etroit");
        match decouvrir(&rpc, u64::MAX, &dossier.join("marches.json")).await {
            Err(Erreur::PlageEtroite { blocs, requetes, .. }) => {
                assert_eq!(blocs, 30);
                assert_eq!(requetes, 13_334);
            }
            Err(e) => panic!("erreur inattendue : {e}"),
            Ok(_) => panic!("attendu un refus"),
        }
        assert_eq!(*compteur.lock().unwrap(), 4, "1 eth_blockNumber + 3 essais, rien de plus");
        let _ = std::fs::remove_dir_all(&dossier);
    }

    /// Le premier nœud n'accepte que 30 blocs : la découverte passe au nœud de secours (1 000 blocs), qui la mène
    /// à son terme.
    #[tokio::test]
    async fn passage_au_noeud_de_secours() {
        fn etroit(_: usize, d: &Value) -> (u16, Value) {
            reponse_journaux(d, MORPHO_BLOC_DEPLOIEMENT + 399_999, 30)
        }
        fn large(_: usize, d: &Value) -> (u16, Value) {
            reponse_journaux(d, MORPHO_BLOC_DEPLOIEMENT + 399_999, 1_000)
        }
        let (url_etroit, _) = crate::essais::faux_noeud(etroit);
        let (url_large, compteur_large) = crate::essais::faux_noeud(large);
        let principal = Rpc::nouveau(&url_etroit, Duration::ZERO).unwrap();
        let dossier = dossier_d_essai("secours");
        let chemin = dossier.join("marches.json");
        let d = decouvrir_avec_secours(&principal, Some(&url_large), u64::MAX, &chemin).await.unwrap();
        assert_eq!(d.marches.len(), 1);
        assert_eq!(d.lu_jusqu_a, MORPHO_BLOC_DEPLOIEMENT + 399_999);
        // Secours : eth_chainId + eth_blockNumber + 3 refus + 400 tranches de 1 000 blocs.
        assert_eq!(*compteur_large.lock().unwrap(), 405);
        // Sans secours, l'erreur remonte telle quelle.
        let _ = std::fs::remove_dir_all(&dossier);
        assert!(matches!(decouvrir_avec_secours(&principal, None, u64::MAX, &chemin).await, Err(Erreur::PlageEtroite { .. })));
        let _ = std::fs::remove_dir_all(&dossier);
    }

    #[test]
    fn cache_ecrite_puis_relue() {
        let dossier = std::env::temp_dir().join(format!("atelier-flare-essai-{}", std::process::id()));
        let chemin = dossier.join("marches.json");
        let mut c = Cache::neuve();
        c.dernier_bloc_lu = 60_000_000;
        c.marches.push(MarcheConnu { id: params().id(), bloc: 54_580_491, params: params() });
        ecrire_cache(&chemin, &c).unwrap();
        let relue = lire_cache(&chemin).unwrap();
        assert_eq!(relue.dernier_bloc_lu, 60_000_000);
        assert_eq!(relue.marches, c.marches);
        // Un marché incohérent rend la cache invalide : elle est ignorée.
        c.marches[0].id = B256::repeat_byte(1);
        ecrire_cache(&chemin, &c).unwrap();
        assert!(lire_cache(&chemin).is_none());
        std::fs::remove_dir_all(&dossier).unwrap();
    }
}
