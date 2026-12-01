//! Lecture de la ligne de commande (écrite à la main : aucune dépendance de plus).
//! Aucune option ne lance de commande du système : les valeurs sont des adresses, des nombres ou des URL vérifiées.

use std::str::FromStr;

use alloy_primitives::{Address, B256, U256};

use crate::adresses::{RPC_OFFICIEL, RPC_SECOURS_JOURNAUX};
use crate::erreur::{Erreur, Resultat};
use crate::ftso::OptionsFtso;
use crate::rpc::verifier_url;
use crate::sante::{OptionsSante, Seuil};

pub const AIDE: &str = "\
atelier — L'atelier de code ouvert pour Flare (Claude & Doc Gyver). Outils en LECTURE SEULE.

UTILISATION
  atelier sante <ADRESSE> [options]   Santé de VOS positions Morpho Blue sur Flare
  atelier ftso <SYMBOLE>...           Prix FTSOv2 (exemple : atelier ftso FLR/USD XRP/USD BTC/USD)
  atelier ftso --liste                Liste des flux FTSOv2 actifs
  atelier aide                        Cette aide
  atelier version                     Version

OPTIONS DE « sante »
  --marche <ID>          Lire seulement ce marché (option répétable). Sans elle, les marchés sont
                         découverts dans les journaux de Morpho (gardés dans une cache locale).
  --surveiller           Relire en boucle : une ligne par relevé, une ligne ALERTE sous le seuil.
  --seuil <NOMBRE>       Seuil d'alerte du facteur de santé (défaut : 1.10).
  --intervalle <SEC>     Secondes entre deux relevés en surveillance (défaut : 60, minimum : 10).
  --alerte-http <URL>    VOTRE adresse web (webhook) : elle reçoit un court JSON quand la santé
                         passe sous le seuil.
  --rpc <URL>            Nœud Flare pour les lectures (défaut : le nœud public officiel).
  --rpc-journaux <URL>   Nœud pour relire les journaux de Morpho (défaut : celui de --rpc). Si vous
                         n'indiquez aucun nœud et que le nœud officiel refuse les grandes plages, l'outil
                         passe au second nœud public listé par la documentation de Flare (QuickNode).

OPTIONS DE « ftso »
  --liste                Afficher les flux actifs.
  --rpc <URL>            Nœud Flare (défaut : le nœud public officiel).

Aucune clé, aucune signature, aucune transaction. Ce n'est pas un conseil financier.";

pub const AIDE_COURTE: &str = "Aide : atelier aide";

const SEUIL_PAR_DEFAUT: &str = "1.10";
const INTERVALLE_PAR_DEFAUT: u64 = 60;
const INTERVALLE_MIN: u64 = 10;
const INTERVALLE_MAX: u64 = 86_400;

pub enum Commande {
    Sante(Box<OptionsSante>),
    Ftso(OptionsFtso),
    Aide,
    Version,
}

/// Une option lue : son nom (sans les tirets) et sa valeur écrite « --nom=valeur », s'il y en a une.
struct Jeton {
    nom: String,
    valeur_jointe: Option<String>,
}

fn decouper(arg: &str) -> Option<Jeton> {
    let reste = arg.strip_prefix("--")?;
    Some(match reste.split_once('=') {
        Some((n, v)) => Jeton { nom: n.to_string(), valeur_jointe: Some(v.to_string()) },
        None => Jeton { nom: reste.to_string(), valeur_jointe: None },
    })
}

/// Valeur d'une option : jointe (« --seuil=1.2 ») ou argument suivant (« --seuil 1.2 »).
fn valeur(j: Jeton, suite: &mut impl Iterator<Item = String>) -> Resultat<String> {
    match j.valeur_jointe {
        Some(v) => Ok(v),
        None => suite.next().ok_or_else(|| Erreur::Options(format!("--{} attend une valeur", j.nom))),
    }
}

fn sans_valeur(j: &Jeton) -> Resultat<()> {
    match j.valeur_jointe {
        Some(_) => Err(Erreur::Options(format!("--{} ne prend pas de valeur", j.nom))),
        None => Ok(()),
    }
}

/// Adresse Ethereum : 0x + 40 chiffres hexadécimaux. Si elle mélange majuscules et minuscules, sa somme de contrôle
/// (EIP-55) est vérifiée : une faute de frappe est alors repérée.
pub fn lire_adresse(texte: &str) -> Resultat<Address> {
    let t = texte.trim();
    let hexa = t.strip_prefix("0x").unwrap_or("");
    if hexa.len() != 40 || !hexa.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(Erreur::Options(format!("« {t} » n'est pas une adresse (0x suivi de 40 caractères hexadécimaux)")));
    }
    let melange = hexa.chars().any(|c| c.is_ascii_uppercase()) && hexa.chars().any(|c| c.is_ascii_lowercase());
    if melange {
        return Address::parse_checksummed(t, None)
            .map_err(|_| Erreur::Options(format!("« {t} » : somme de contrôle invalide (faute de frappe ?)")));
    }
    Address::from_str(t).map_err(|e| Erreur::Options(format!("« {t} » : {e}")))
}

/// Identifiant de marché Morpho : 0x + 64 chiffres hexadécimaux.
pub fn lire_id_marche(texte: &str) -> Resultat<B256> {
    let t = texte.trim();
    let hexa = t.strip_prefix("0x").unwrap_or("");
    if hexa.len() != 64 || !hexa.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(Erreur::Options(format!(
            "« {t} » n'est pas un identifiant de marché (0x suivi de 64 caractères hexadécimaux)"
        )));
    }
    B256::from_str(t).map_err(|e| Erreur::Options(format!("« {t} » : {e}")))
}

/// Seuil décimal (« 1.10 » ou « 1,10 ») converti EXACTEMENT en valeur × 1e18, sans nombre à virgule flottante.
pub fn lire_seuil(texte: &str) -> Resultat<Seuil> {
    let t = texte.trim().replace(',', ".");
    let erreur = || Erreur::Options(format!("seuil « {texte} » invalide (exemple : 1.10)"));
    let (entier, fraction) = t.split_once('.').unwrap_or((t.as_str(), ""));
    if (entier.is_empty() && fraction.is_empty())
        || !entier.chars().all(|c| c.is_ascii_digit())
        || !fraction.chars().all(|c| c.is_ascii_digit())
        || entier.len() > 3
        || fraction.len() > 18
    {
        return Err(erreur());
    }
    let e = if entier.is_empty() { U256::ZERO } else { U256::from_str(entier).map_err(|_| erreur())? };
    let f = if fraction.is_empty() { U256::ZERO } else { U256::from_str(fraction).map_err(|_| erreur())? };
    let echelle = |n: usize| U256::from(10u8).pow(U256::from(n));
    let wad = e * echelle(18) + f * echelle(18 - fraction.len());
    if wad.is_zero() || wad > U256::from(100u8) * echelle(18) {
        return Err(Erreur::Options(format!("seuil « {texte} » hors bornes (entre 0 et 100 ; exemple : 1.10)")));
    }
    Ok(Seuil { wad, texte: texte.trim().replace('.', ",") })
}

fn lire_intervalle(texte: &str) -> Resultat<u64> {
    let s: u64 = texte.trim().parse().map_err(|_| Erreur::Options(format!("intervalle « {texte} » invalide (en secondes)")))?;
    if !(INTERVALLE_MIN..=INTERVALLE_MAX).contains(&s) {
        return Err(Erreur::Options(format!(
            "intervalle de {s} s refusé : entre {INTERVALLE_MIN} s (pour ménager le nœud public) et {INTERVALLE_MAX} s"
        )));
    }
    Ok(s)
}

pub fn analyser<I: IntoIterator<Item = String>>(args: I) -> Resultat<Commande> {
    let mut args = args.into_iter();
    let Some(commande) = args.next() else {
        return Ok(Commande::Aide);
    };
    match commande.as_str() {
        "aide" | "help" | "--aide" | "--help" | "-h" => Ok(Commande::Aide),
        "version" | "--version" | "-V" => Ok(Commande::Version),
        "sante" | "santé" => analyser_sante(args),
        "ftso" => analyser_ftso(args),
        autre => Err(Erreur::Options(format!("commande inconnue « {autre} » (commandes : sante, ftso, aide)"))),
    }
}

fn analyser_sante(mut args: impl Iterator<Item = String>) -> Resultat<Commande> {
    let mut adresse: Option<Address> = None;
    let mut marches: Vec<B256> = Vec::new();
    let mut surveiller = false;
    let mut seuil: Option<Seuil> = None;
    let mut intervalle: Option<u64> = None;
    let mut alerte_http: Option<reqwest::Url> = None;
    let mut rpc: Option<String> = None;
    let mut rpc_journaux: Option<String> = None;
    while let Some(arg) = args.next() {
        let Some(j) = decouper(&arg) else {
            if adresse.is_some() {
                return Err(Erreur::Options(format!("argument en trop : « {arg} » (une seule adresse)")));
            }
            adresse = Some(lire_adresse(&arg)?);
            continue;
        };
        match j.nom.as_str() {
            "aide" | "help" => return Ok(Commande::Aide),
            "marche" | "marché" => {
                let id = lire_id_marche(&valeur(j, &mut args)?)?;
                if !marches.contains(&id) {
                    marches.push(id);
                }
            }
            "surveiller" => {
                sans_valeur(&j)?;
                surveiller = true;
            }
            "seuil" => seuil = Some(lire_seuil(&valeur(j, &mut args)?)?),
            "intervalle" => intervalle = Some(lire_intervalle(&valeur(j, &mut args)?)?),
            "alerte-http" => alerte_http = Some(verifier_url(&valeur(j, &mut args)?)?),
            "rpc" => {
                let v = valeur(j, &mut args)?;
                verifier_url(&v)?;
                rpc = Some(v);
            }
            "rpc-journaux" => {
                let v = valeur(j, &mut args)?;
                verifier_url(&v)?;
                rpc_journaux = Some(v);
            }
            autre => return Err(Erreur::Options(format!("option inconnue pour « sante » : --{autre}"))),
        }
    }
    let adresse = adresse.ok_or_else(|| Erreur::Options("il manque l'adresse à lire (exemple : atelier sante 0x…)".into()))?;
    // Secours automatique pour les journaux seulement si l'utilisateur n'a choisi aucun nœud lui-même.
    let secours_journaux = (rpc.is_none() && rpc_journaux.is_none()).then(|| RPC_SECOURS_JOURNAUX.to_string());
    let rpc = rpc.unwrap_or_else(|| RPC_OFFICIEL.to_string());
    let rpc_journaux = rpc_journaux.unwrap_or_else(|| rpc.clone());
    Ok(Commande::Sante(Box::new(OptionsSante {
        adresse,
        marches,
        surveiller,
        seuil: match seuil {
            Some(s) => s,
            None => lire_seuil(SEUIL_PAR_DEFAUT)?,
        },
        intervalle_s: intervalle.unwrap_or(INTERVALLE_PAR_DEFAUT),
        alerte_http,
        rpc,
        rpc_journaux,
        secours_journaux,
    })))
}

fn analyser_ftso(mut args: impl Iterator<Item = String>) -> Resultat<Commande> {
    let mut symboles = Vec::new();
    let mut liste = false;
    let mut rpc: Option<String> = None;
    while let Some(arg) = args.next() {
        let Some(j) = decouper(&arg) else {
            symboles.push(arg);
            continue;
        };
        match j.nom.as_str() {
            "aide" | "help" => return Ok(Commande::Aide),
            "liste" => {
                sans_valeur(&j)?;
                liste = true;
            }
            "rpc" => {
                let v = valeur(j, &mut args)?;
                verifier_url(&v)?;
                rpc = Some(v);
            }
            autre => return Err(Erreur::Options(format!("option inconnue pour « ftso » : --{autre}"))),
        }
    }
    if symboles.is_empty() && !liste {
        return Err(Erreur::Options("indiquez au moins un flux (exemple : atelier ftso FLR/USD XRP/USD)".into()));
    }
    Ok(Commande::Ftso(OptionsFtso { symboles, liste, rpc: rpc.unwrap_or_else(|| RPC_OFFICIEL.to_string()) }))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use alloy_primitives::uint;

    use super::*;

    fn args(ligne: &str) -> Vec<String> {
        ligne.split_whitespace().map(str::to_string).collect()
    }

    /// Adresse de Morpho Blue sur Flare, écrite avec sa somme de contrôle EIP-55 (une adresse de contrat public :
    /// aucun particulier).
    const ADRESSE: &str = "0xF4346F5132e810f80a28487a79c7559d9797E8B0";

    #[test]
    fn sante_par_defaut() {
        let Commande::Sante(o) = analyser(args(&format!("sante {ADRESSE}"))).unwrap() else { panic!("attendu sante") };
        assert_eq!(o.adresse.to_string(), ADRESSE);
        assert!(o.marches.is_empty() && !o.surveiller && o.alerte_http.is_none());
        assert_eq!(o.seuil.wad, uint!(1_100_000_000_000_000_000_U256));
        assert_eq!(o.intervalle_s, 60);
        assert_eq!(o.rpc, RPC_OFFICIEL);
        assert_eq!(o.rpc_journaux, RPC_OFFICIEL);
        assert_eq!(o.secours_journaux.as_deref(), Some(RPC_SECOURS_JOURNAUX));
    }

    #[test]
    fn sante_avec_options() {
        let ligne = format!(
            "sante {ADRESSE} --surveiller --seuil=1,25 --intervalle 30 --alerte-http https://exemple.org/crochet \
             --marche 0x2f31ab3fc12d6d10d1de9e5c74053126f03ac1f80a2e6d69d36a411fef7d942f --rpc http://127.0.0.1:9650/ext/bc/C/rpc"
        );
        let Commande::Sante(o) = analyser(args(&ligne)).unwrap() else { panic!("attendu sante") };
        assert!(o.surveiller);
        assert_eq!(o.seuil.wad, uint!(1_250_000_000_000_000_000_U256));
        assert_eq!(o.seuil.texte, "1,25");
        assert_eq!(o.intervalle_s, 30);
        assert_eq!(o.alerte_http.unwrap().host_str(), Some("exemple.org"));
        assert_eq!(o.marches.len(), 1);
        // --rpc donné sans --rpc-journaux : les journaux passent par le même nœud, sans secours automatique.
        assert_eq!(o.rpc_journaux, "http://127.0.0.1:9650/ext/bc/C/rpc");
        assert_eq!(o.secours_journaux, None);
    }

    #[test]
    fn erreurs_de_saisie() {
        assert!(analyser(args("sante")).is_err());
        assert!(analyser(args("sante 0x1234")).is_err());
        assert!(analyser(args(&format!("sante {ADRESSE} {ADRESSE}"))).is_err());
        assert!(analyser(args(&format!("sante {ADRESSE} --seuil"))).is_err());
        assert!(analyser(args(&format!("sante {ADRESSE} --seuil 0"))).is_err());
        assert!(analyser(args(&format!("sante {ADRESSE} --seuil abc"))).is_err());
        assert!(analyser(args(&format!("sante {ADRESSE} --intervalle 2"))).is_err());
        assert!(analyser(args(&format!("sante {ADRESSE} --alerte-http file:///etc/passwd"))).is_err());
        assert!(analyser(args(&format!("sante {ADRESSE} --marche 0x12"))).is_err());
        assert!(analyser(args(&format!("sante {ADRESSE} --inconnue"))).is_err());
        assert!(analyser(args(&format!("sante {ADRESSE} --surveiller=oui"))).is_err());
        assert!(analyser(args("ftso")).is_err());
        assert!(analyser(args("commande-inconnue")).is_err());
    }

    #[test]
    fn somme_de_controle_des_adresses() {
        assert!(lire_adresse(ADRESSE).is_ok());
        assert!(lire_adresse("0xf4346f5132e810f80a28487a79c7559d9797e8b0").is_ok());
        // Une seule lettre changée de casse : la somme de contrôle ne correspond plus.
        assert!(lire_adresse("0xf4346F5132e810f80a28487a79c7559d9797E8B0").is_err());
    }

    #[test]
    fn seuils_exacts() {
        assert_eq!(lire_seuil("1.1").unwrap().wad, uint!(1_100_000_000_000_000_000_U256));
        assert_eq!(lire_seuil("2").unwrap().wad, uint!(2_000_000_000_000_000_000_U256));
        assert_eq!(lire_seuil("0,95").unwrap().wad, uint!(950_000_000_000_000_000_U256));
        assert!(lire_seuil("1.2.3").is_err());
        assert!(lire_seuil("-1").is_err());
        assert!(lire_seuil("101").is_err());
        assert!(lire_seuil(".").is_err());
    }

    #[test]
    fn ftso_et_aide() {
        let Commande::Ftso(o) = analyser(args("ftso FLR/USD xrp/usd")).unwrap() else { panic!("attendu ftso") };
        assert_eq!(o.symboles, vec!["FLR/USD", "xrp/usd"]);
        assert!(!o.liste);
        let Commande::Ftso(o) = analyser(args("ftso --liste")).unwrap() else { panic!("attendu ftso") };
        assert!(o.liste);
        assert!(matches!(analyser(Vec::new()).unwrap(), Commande::Aide));
        assert!(matches!(analyser(args("--help")).unwrap(), Commande::Aide));
        assert!(matches!(analyser(args("version")).unwrap(), Commande::Version));
    }
}
