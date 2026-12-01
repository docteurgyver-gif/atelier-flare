//! `atelier ftso` : lit des prix FTSOv2 sur Flare, en lecture seule.
//!
//! L'adresse de FtsoV2 n'est pas écrite en dur : elle est demandée à chaque lancement au registre officiel des
//! contrats de Flare (`getContractAddressByName("FtsoV2")`). Format des identifiants de flux (dev.flare.network,
//! « Block-Latency Feeds », relu le 01/12/2026) : 21 octets = 1 octet de catégorie (01 crypto, 02 devise,
//! 03 matière première, 04 action, 21 personnalisé) puis le nom en ASCII (« FLR/USD »), complété par des zéros.

use std::time::Duration;

use alloy_primitives::{Address, hex};
use serde_json::json;

use crate::abi;
use crate::adresses::{CHAINE_FLARE, NOM_FTSO_V2, REGISTRE_FLARE};
use crate::erreur::{Erreur, Resultat};
use crate::rpc::{Rpc, lecture, octets};
use crate::texte::{a_la_francaise, date_paris, decimal_brut, duree, maintenant, nombre};

/// Pause entre deux requêtes vers le nœud public (au plus 4 requêtes par seconde).
const PAUSE: Duration = Duration::from_millis(250);

pub struct OptionsFtso {
    pub symboles: Vec<String>,
    pub liste: bool,
    pub rpc: String,
}

/// Nom de la catégorie d'un flux (premier octet de l'identifiant).
pub fn nom_categorie(categorie: u8) -> &'static str {
    match categorie {
        0x01 => "crypto",
        0x02 => "devise",
        0x03 => "matière première",
        0x04 => "action",
        0x21 => "personnalisé",
        _ => "autre",
    }
}

/// Identifiant d'un flux à partir de sa catégorie et de son nom ASCII (20 octets au plus).
pub fn identifiant(categorie: u8, nom: &str) -> Option<[u8; 21]> {
    let octets = nom.as_bytes();
    if octets.is_empty() || octets.len() > 20 || !octets.iter().all(|o| o.is_ascii_graphic()) {
        return None;
    }
    let mut id = [0u8; 21];
    id[0] = categorie;
    id[1..=octets.len()].copy_from_slice(octets);
    Some(id)
}

/// Nom lisible d'un flux : les octets ASCII après la catégorie, jusqu'au premier zéro.
pub fn nom_du_flux(id: &[u8; 21]) -> String {
    id[1..].iter().take_while(|&&o| o != 0).map(|&o| if o.is_ascii_graphic() { char::from(o) } else { '?' }).collect()
}

/// Identifiant donné en hexadécimal (« 0x01464c52… », 21 octets).
pub fn lire_id_hex(texte: &str) -> Option<[u8; 21]> {
    let brut = texte.strip_prefix("0x")?;
    if brut.len() != 42 {
        return None;
    }
    hex::decode(brut).ok().and_then(|v| <[u8; 21]>::try_from(v.as_slice()).ok())
}

/// Flux correspondant à un symbole parmi les flux actifs (sans tenir compte des majuscules) ; un identifiant
/// hexadécimal est pris tel quel.
fn resoudre(symbole: &str, actifs: &[[u8; 21]]) -> Vec<[u8; 21]> {
    if let Some(id) = lire_id_hex(symbole) {
        return vec![id];
    }
    let voulu = symbole.trim().to_ascii_uppercase();
    actifs.iter().filter(|id| nom_du_flux(id).to_ascii_uppercase() == voulu).copied().collect()
}

/// Adresse de FtsoV2, demandée au registre des contrats de Flare, puis vérifiée (du code doit y être déployé).
async fn adresse_ftso_v2(rpc: &Rpc, bloc: u64) -> Resultat<Address> {
    let d = rpc.lire(REGISTRE_FLARE, &abi::appel_chaine(abi::SIG_GET_CONTRACT_ADDRESS_BY_NAME, NOM_FTSO_V2), bloc).await?;
    let ftso = abi::lire_adresse(&d, 0)?;
    if ftso == Address::ZERO {
        return Err(Erreur::Verification(format!("le registre {REGISTRE_FLARE} ne connaît pas « {NOM_FTSO_V2} »")));
    }
    let code = rpc.appel("eth_getCode", json!([ftso.to_string(), format!("0x{bloc:x}")])).await?;
    if octets(&code)?.is_empty() {
        return Err(Erreur::Verification(format!("aucun code à l'adresse de FtsoV2 donnée par le registre ({ftso})")));
    }
    Ok(ftso)
}

pub async fn lancer(o: OptionsFtso) -> Resultat<()> {
    let rpc = Rpc::nouveau(&o.rpc, PAUSE)?;
    rpc.verifier_chaine(CHAINE_FLARE).await?;
    let (bloc, heure_bloc) = rpc.dernier_bloc().await?;
    let ftso = adresse_ftso_v2(&rpc, bloc).await?;
    let actifs = abi::lire_tableau_bytes21(&rpc.lire(ftso, &abi::appel(abi::SIG_GET_SUPPORTED_FEED_IDS, &[]), bloc).await?)?;

    dire!("Prix FTSOv2 sur Flare — bloc {} du {} (heure de Paris)", nombre(bloc as f64, 0), date_paris(heure_bloc));
    dire!("FtsoV2 : {ftso} (adresse donnée par le registre des contrats de Flare {REGISTRE_FLARE})");
    let retard = maintenant().abs_diff(heure_bloc);
    if retard > 60 {
        dire!("Attention : {} d'écart entre l'heure du dernier bloc et l'horloge de ce PC (nœud en retard ?).", duree(retard));
    }
    dire!();

    if o.liste {
        let mut tries = actifs.clone();
        tries.sort_by_key(|id| (id[0], nom_du_flux(id)));
        dire!("{} flux actifs (ordre alphabétique) :", tries.len());
        for id in &tries {
            dire!("  {:<14} {:<17} {}", nom_du_flux(id), nom_categorie(id[0]), hex::encode_prefixed(id));
        }
        return Ok(());
    }

    // Symboles → identifiants, dans l'ordre demandé. Un symbole inconnu est signalé sans arrêter les autres.
    let mut ordre: Vec<Result<[u8; 21], &str>> = Vec::new();
    let mut demandes: Vec<[u8; 21]> = Vec::new();
    for s in &o.symboles {
        let trouves = resoudre(s, &actifs);
        if trouves.is_empty() {
            ordre.push(Err(s.as_str()));
        }
        for id in trouves {
            if !demandes.contains(&id) {
                demandes.push(id);
                ordre.push(Ok(id));
            }
        }
    }

    // Frais éventuels (les fonctions de lecture de FtsoV2 sont « payable ») : 0 le 01/12/2026.
    if !demandes.is_empty() {
        let frais = rpc
            .lire(ftso, &abi::appel_tableau_bytes21(abi::SIG_CALCULATE_FEE_BY_IDS, &demandes), bloc)
            .await
            .and_then(|d| abi::lire_u256(&d, 0));
        if let Ok(f) = frais
            && !f.is_zero()
        {
            dire!("Note : FtsoV2 annonce des frais de {f} wei pour ces flux ; une lecture gratuite peut être refusée.");
        }
    }
    let appels: Vec<_> =
        demandes.iter().map(|id| lecture(ftso, &abi::appel(abi::SIG_GET_FEED_BY_ID, &[abi::mot_bytes21(id)]), bloc)).collect();
    let mut reponses = rpc.lot_souple(&appels).await?.into_iter();
    let horloge = maintenant();
    for element in ordre {
        let id = match element {
            Ok(id) => id,
            Err(s) => {
                let attendu = identifiant(0x01, &s.trim().to_ascii_uppercase())
                    .map(|id| format!(" ; identifiant crypto correspondant : {}", hex::encode_prefixed(id)))
                    .unwrap_or_default();
                dire!("{s} : flux absent de la liste des flux actifs de FtsoV2{attendu} (voir : atelier ftso --liste)");
                continue;
            }
        };
        let nom = nom_du_flux(&id);
        let lu = reponses
            .next()
            .unwrap_or_else(|| Err(Erreur::Acces("pas de réponse".into())))
            .and_then(|v| octets(&v))
            .and_then(|d| Ok((abi::lire_u256(&d, 0)?, abi::lire_i8(&d, 1)?, abi::lire_u64(&d, 2)?)));
        match lu {
            Ok((valeur, decimales, horodatage)) => {
                let prix = a_la_francaise(&decimal_brut(valeur, i32::from(decimales)));
                let phrase = match nom.split_once('/') {
                    Some((base, cote)) => format!("1 {base} = {prix} {cote}"),
                    None => format!("valeur = {prix}"),
                };
                let age = match horloge.checked_sub(horodatage) {
                    Some(s) => format!("il y a {}", duree(s)),
                    None => "horodatage en avance sur l'horloge de ce PC".to_string(),
                };
                dire!("{nom:<10} {phrase}");
                dire!(
                    "{:<10} valeur brute {} · {decimales} décimales · horodatage {} ({age}) · id {}",
                    "",
                    a_la_francaise(&valeur.to_string()),
                    date_paris(horodatage),
                    hex::encode_prefixed(id)
                );
            }
            Err(e) => dire!("{nom:<10} lecture impossible : {e}"),
        }
    }
    dire!();
    dire!("Lecture seule : rien n'a été signé ni envoyé. Ce n'est pas un conseil financier.");
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// Identifiants publiés par dev.flare.network (« Block-Latency Feeds ») et relus dans getSupportedFeedIds() le
    /// 01/12/2026.
    #[test]
    fn identifiants_des_flux() {
        assert_eq!(identifiant(0x01, "FLR/USD").unwrap(), hex!("01464c522f55534400000000000000000000000000"));
        assert_eq!(identifiant(0x01, "XRP/USD").unwrap(), hex!("015852502f55534400000000000000000000000000"));
        assert_eq!(identifiant(0x01, "BTC/USD").unwrap(), hex!("014254432f55534400000000000000000000000000"));
        assert_eq!(identifiant(0x01, "USDT/USD").unwrap(), hex!("01555344542f555344000000000000000000000000"));
        assert!(identifiant(0x01, "").is_none());
        assert!(identifiant(0x01, "UN-NOM-BEAUCOUP-TROP-LONG/USD").is_none());
        assert!(identifiant(0x01, "FLR USD").is_none());
    }

    #[test]
    fn noms_et_resolution() {
        let flr = hex!("01464c522f55534400000000000000000000000000");
        let sflr = hex!("2173464c522f555344000000000000000000000000"); // flux personnalisé « sFLR/USD »
        assert_eq!(nom_du_flux(&flr), "FLR/USD");
        assert_eq!(nom_du_flux(&sflr), "sFLR/USD");
        assert_eq!(nom_categorie(sflr[0]), "personnalisé");
        let actifs = [flr, sflr];
        assert_eq!(resoudre("flr/usd", &actifs), vec![flr]);
        assert_eq!(resoudre("SFLR/USD", &actifs), vec![sflr]);
        assert!(resoudre("DOGE/EUR", &actifs).is_empty());
        assert_eq!(resoudre("0x01464c522f55534400000000000000000000000000", &[]), vec![flr]);
        assert!(lire_id_hex("0x01464c52").is_none());
    }
}
