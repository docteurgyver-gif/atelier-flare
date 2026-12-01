//! `atelier sante` : santé de VOS positions Morpho Blue sur Flare, en lecture seule.
//!
//! Pour une adresse donnée : marchés où elle a une position, collatéral, dette, LTV, LLTV, facteur de santé, prix de
//! liquidation et marge avant liquidation. Les intérêts sont comptés jusqu'au bloc lu, comme Morpho le ferait :
//! le taux est demandé au modèle de taux du marché (`borrowRateView`, vérifié sur la chaîne le 01/12/2026), puis
//! appliqué localement avec la même formule que le contrat. Si ce taux est illisible, l'atelier le dit et affiche la
//! dette telle qu'enregistrée à la dernière mise à jour du marché.
//!
//! Mode surveillance : une ligne par relevé, une ligne ALERTE quand la santé passe sous le seuil, et, si
//! l'utilisateur le demande, un court JSON envoyé à SA propre adresse web (`--alerte-http`). Aucune commande du
//! système n'est jamais lancée.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use alloy_primitives::{Address, B256, U256};
use serde_json::{Value, json};

use crate::abi;
use crate::adresses::{CHAINE_FLARE, MORPHO};
use crate::decouverte::{self, MarcheConnu};
use crate::erreur::{Erreur, Resultat};
use crate::morpho::{self, Position};
use crate::morpho_math::{self, MarketState, Sante};
use crate::rpc::{Demande, Rpc, lecture, octets};
use crate::texte::{
    date_paris, duree, en_f64, facteur, id_court, maintenant, montant, nettoyer, nombre, pourcentage_coupe, pourcentage_wad,
    significatif,
};

/// Pause entre deux requêtes vers le nœud des lectures (au plus 4 requêtes par seconde).
const PAUSE_RPC: Duration = Duration::from_millis(250);
/// En surveillance, une alerte HTTP qui dure est rappelée au plus toutes les 30 minutes.
const RAPPEL_ALERTE: Duration = Duration::from_secs(30 * 60);
/// Décimales gardées à l'affichage des montants.
const DECIMALES_AFFICHEES: usize = 6;

/// Seuil d'alerte du facteur de santé : valeur exacte × 1e18 et texte tel que saisi.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seuil {
    pub wad: U256,
    pub texte: String,
}

pub struct OptionsSante {
    pub adresse: Address,
    pub marches: Vec<B256>,
    pub surveiller: bool,
    pub seuil: Seuil,
    pub intervalle_s: u64,
    pub alerte_http: Option<reqwest::Url>,
    pub rpc: String,
    pub rpc_journaux: String,
    /// Nœud de secours pour les journaux (seulement si l'utilisateur n'a choisi aucun nœud).
    pub secours_journaux: Option<String>,
}

/// Symbole et décimales d'un jeton, lus sur la chaîne (`symbol()`, `decimals()`).
#[derive(Debug, Clone)]
struct Jeton {
    symbole: String,
    decimales: Option<u8>,
}

/// Les intérêts ont-ils été comptés jusqu'au bloc lu ?
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Interets {
    /// Oui (taux lu sur le modèle de taux, ou marché mis à jour dans ce bloc même).
    Courus,
    /// Non : la dette est celle enregistrée à la dernière mise à jour du marché, il y a `depuis_s` secondes.
    NonCourus { depuis_s: u64 },
}

/// Une position lue.
struct Ligne {
    marche: MarcheConnu,
    collateral: Jeton,
    pret: Jeton,
    position: Position,
    /// Dette en actifs (parts → actifs arrondi haut, intérêts comptés si possible).
    dette: U256,
    /// Dépôt côté prêteur, en actifs.
    depot: Option<U256>,
    /// Prix de l'oracle (échelle 1e36 ajustée aux décimales), s'il a pu être lu.
    prix: Option<U256>,
    sante: Option<Sante>,
    interets: Interets,
}

impl Ligne {
    fn nom(&self) -> String {
        format!("{}/{}", self.collateral.symbole, self.pret.symbole)
    }

    /// Décimales du prix de l'oracle, si les deux jetons sont connus.
    fn decimales_prix(&self) -> Option<i32> {
        Some(morpho_math::oracle_price_decimals(self.pret.decimales?, self.collateral.decimales?))
    }

    /// Prix lisible : jetons prêtés pour UN jeton de collatéral.
    fn prix_lisible(&self, prix: U256) -> String {
        match self.decimales_prix() {
            Some(d) => format!("1 {} = {} {}", self.collateral.symbole, significatif(en_f64(prix, d), 6), self.pret.symbole),
            None => format!("{prix} (échelle de l'oracle ; décimales des jetons inconnues)"),
        }
    }

    fn sous_le_seuil(&self, seuil: &Seuil) -> bool {
        matches!(self.sante.and_then(|s| s.facteur_wad), Some(f) if f < seuil.wad)
    }
}

/// Un relevé complet, lu à un même bloc.
struct Releve {
    bloc: u64,
    heure: u64,
    lignes: Vec<Ligne>,
}

fn montant_jeton(valeur: U256, jeton: &Jeton) -> String {
    match jeton.decimales {
        Some(d) => {
            let garder = DECIMALES_AFFICHEES.min(usize::from(d));
            let texte = montant(valeur, d, garder);
            // Un montant non nul trop petit pour l'affichage n'est pas présenté comme nul.
            let plus_petit = U256::from(10u8).pow(U256::from(usize::from(d) - garder));
            if !valeur.is_zero() && valeur < plus_petit {
                format!("moins de {} {}", montant(plus_petit, d, garder), jeton.symbole)
            } else {
                format!("{texte} {}", jeton.symbole)
            }
        }
        None => format!("{valeur} unités de base de {}", jeton.symbole),
    }
}

/// Lit symbole et décimales des jetons encore inconnus, au bloc donné.
async fn lire_jetons(rpc: &Rpc, adresses: &[Address], bloc: u64, jetons: &mut HashMap<Address, Jeton>) -> Resultat<()> {
    let inconnus: Vec<Address> = adresses.iter().copied().filter(|a| !jetons.contains_key(a)).collect();
    let mut demandes: Vec<Demande> = Vec::new();
    for a in inconnus.iter().filter(|a| !a.is_zero()) {
        demandes.push(lecture(*a, &abi::appel(abi::SIG_DECIMALS, &[]), bloc));
        demandes.push(lecture(*a, &abi::appel(abi::SIG_SYMBOL, &[]), bloc));
    }
    let mut reponses = rpc.lot_souple(&demandes).await?.into_iter();
    for a in inconnus {
        if a.is_zero() {
            jetons.insert(a, Jeton { symbole: "?".into(), decimales: None });
            continue;
        }
        let decimales = reponses.next().and_then(|r| r.ok()).and_then(|v| octets(&v).ok()).and_then(|d| abi::lire_u8(&d, 0).ok());
        let symbole = reponses
            .next()
            .and_then(|r| r.ok())
            .and_then(|v| octets(&v).ok())
            .and_then(|d| abi::lire_symbole(&d))
            .map(|s| nettoyer(&s, 32))
            .unwrap_or_else(|| crate::texte::adresse_courte(a));
        jetons.insert(a, Jeton { symbole, decimales: decimales.filter(|&d| d <= 36) });
    }
    Ok(())
}

/// Lit, au dernier bloc, les positions de `adresse` dans `marches` et calcule leur santé.
async fn lire_releve(
    rpc: &Rpc,
    adresse: Address,
    marches: &[MarcheConnu],
    jetons: &mut HashMap<Address, Jeton>,
) -> Resultat<Releve> {
    let (bloc, heure) = rpc.dernier_bloc().await?;

    // 1. Positions dans tous les marchés connus.
    let demandes: Vec<Demande> = marches.iter().map(|m| lecture(MORPHO, &morpho::appel_position(m.id, adresse), bloc)).collect();
    let mut avec_position: Vec<(MarcheConnu, Position)> = Vec::new();
    for (m, v) in marches.iter().zip(rpc.lot(&demandes).await?) {
        let p = morpho::lire_position(&octets(&v)?)?;
        if !p.est_vide() {
            avec_position.push((*m, p));
        }
    }
    if avec_position.is_empty() {
        return Ok(Releve { bloc, heure, lignes: Vec::new() });
    }

    // 2. Totaux des marchés et prix des oracles, au même bloc ; symboles et décimales des jetons.
    let mut demandes: Vec<Demande> =
        avec_position.iter().map(|(m, _)| lecture(MORPHO, &morpho::appel_market(m.id), bloc)).collect();
    demandes.extend(avec_position.iter().map(|(m, _)| lecture(m.params.oracle, &morpho::appel_price(), bloc)));
    let reponses = rpc.lot_souple(&demandes).await?;
    let n = avec_position.len();
    let mut totaux: Vec<MarketState> = Vec::with_capacity(n);
    let mut prix: Vec<Option<U256>> = Vec::with_capacity(n);
    for (k, r) in reponses.into_iter().enumerate() {
        if k < n {
            totaux.push(morpho::lire_market(&octets(&r?)?)?);
        } else {
            // Un oracle qui refuse l'appel (ou une adresse sans code) : prix inconnu, signalé à l'affichage.
            prix.push(r.ok().and_then(|v| octets(&v).ok()).and_then(|d| abi::lire_u256(&d, 0).ok()).filter(|p| !p.is_zero()));
        }
    }
    let adresses: Vec<Address> =
        avec_position.iter().flat_map(|(m, _)| [m.params.collateral_token, m.params.loan_token]).collect();
    lire_jetons(rpc, &adresses, bloc, jetons).await?;

    // 3. Taux d'emprunt du modèle de taux, pour compter les intérêts depuis la dernière mise à jour du marché.
    let mut taux: Vec<Option<U256>> = vec![None; n];
    let a_lire: Vec<usize> = (0..n)
        .filter(|&k| {
            let (m, _) = &avec_position[k];
            !m.params.irm.is_zero() && totaux[k].total_borrow_assets > 0 && totaux[k].last_update < u128::from(heure)
        })
        .collect();
    let demandes: Vec<Demande> = a_lire
        .iter()
        .map(|&k| {
            lecture(avec_position[k].0.params.irm, &morpho::appel_borrow_rate_view(&avec_position[k].0.params, &totaux[k]), bloc)
        })
        .collect();
    for (&k, r) in a_lire.iter().zip(rpc.lot_souple(&demandes).await?) {
        taux[k] = r.ok().and_then(|v| octets(&v).ok()).and_then(|d| abi::lire_u256(&d, 0).ok());
    }

    // 4. Calculs, avec les arrondis de Morpho.
    let mut lignes = Vec::with_capacity(n);
    for (k, (m, p)) in avec_position.into_iter().enumerate() {
        let enregistre = totaux[k];
        let ecoule = u64::try_from(u128::from(heure).saturating_sub(enregistre.last_update)).unwrap_or(u64::MAX);
        let (etat, interets) = if ecoule == 0 || enregistre.total_borrow_assets == 0 {
            (enregistre, Interets::Courus)
        } else {
            match taux[k].map(|t| morpho_math::accrue_interest(&enregistre, t, heure)) {
                Some(Ok(e)) => (e, Interets::Courus),
                _ => (enregistre, Interets::NonCourus { depuis_s: ecoule }),
            }
        };
        let dette = morpho_math::borrowed_assets(p.borrow_shares, &etat)?;
        let depot = if p.supply_shares.is_zero() { None } else { Some(morpho_math::supplied_assets(p.supply_shares, &etat)?) };
        let sante = match prix[k] {
            Some(px) if p.borrow_shares > 0 || p.collateral > 0 => {
                Some(morpho_math::health(p.collateral, p.borrow_shares, &etat, px, m.params.lltv)?)
            }
            _ => None,
        };
        let (collateral, pret) = (jeton(jetons, m.params.collateral_token), jeton(jetons, m.params.loan_token));
        lignes.push(Ligne { marche: m, collateral, pret, position: p, dette, depot, prix: prix[k], sante, interets });
    }
    Ok(Releve { bloc, heure, lignes })
}

fn jeton(jetons: &HashMap<Address, Jeton>, a: Address) -> Jeton {
    jetons.get(&a).cloned().unwrap_or_else(|| Jeton { symbole: crate::texte::adresse_courte(a), decimales: None })
}

/// Rapport complet d'un relevé (mode « une fois »).
fn afficher_releve(o: &OptionsSante, r: &Releve, nb_marches: usize, origine: &str) {
    dire!("Santé de vos positions Morpho Blue sur Flare — lecture seule");
    dire!("Adresse : {}", o.adresse);
    dire!("Bloc {} du {} (heure de Paris)", nombre(r.bloc as f64, 0), date_paris(r.heure));
    dire!("{nb_marches} marché(s) lu(s) — {origine}");
    if r.lignes.is_empty() {
        dire!();
        dire!("Aucune position (ni collatéral, ni dette, ni dépôt) pour cette adresse dans ces marchés.");
    }
    for l in &r.lignes {
        dire!();
        dire!("Marché {} — id {}", l.nom(), l.marche.id);
        let champ = |nom: &str, valeur: String| dire!("  {nom:<22} : {valeur}");
        if l.position.collateral > 0 {
            champ("Collatéral déposé", montant_jeton(U256::from(l.position.collateral), &l.collateral));
        }
        if !l.dette.is_zero() {
            let note = match l.interets {
                Interets::Courus => "intérêts comptés jusqu'à ce bloc".to_string(),
                Interets::NonCourus { depuis_s } => {
                    format!("état de la dernière mise à jour du marché, il y a {} ; intérêts depuis NON comptés", duree(depuis_s))
                }
            };
            champ("Dette", format!("{} ({note})", montant_jeton(l.dette, &l.pret)));
        } else if l.position.collateral > 0 {
            champ("Dette", "aucune : pas de risque de liquidation".to_string());
        }
        // Le prix ne compte que pour un emprunteur (collatéral ou dette), pas pour un simple dépôt.
        if l.position.borrow_shares > 0 || l.position.collateral > 0 {
            match l.prix {
                Some(p) => champ("Prix de l'oracle", l.prix_lisible(p)),
                None => champ("Prix de l'oracle", "illisible (l'oracle a refusé l'appel) : santé non calculée".to_string()),
            }
        }
        if let Some(s) = &l.sante {
            if l.position.collateral > 0 {
                champ("Valeur du collatéral", format!("{} (au prix de l'oracle)", montant_jeton(s.valeur_collateral, &l.pret)));
            }
            if let Some(ltv) = s.ltv_wad {
                champ("LTV", format!("{} (dette ÷ valeur du collatéral)", pourcentage_wad(ltv)));
            }
            if s.facteur_wad.is_some() {
                champ(
                    "LLTV",
                    format!("{} (LTV à partir de laquelle la position est liquidable)", pourcentage_wad(l.marche.params.lltv)),
                );
            }
            if let Some(f) = s.facteur_wad {
                let etat = if f < morpho_math::WAD {
                    "SOUS 1 : la position est liquidable"
                } else {
                    "sous 1, la position serait liquidable"
                };
                champ("Facteur de santé", format!("{} ({etat})", facteur(f)));
            }
            match s.prix_liquidation {
                Some(pl) if pl == U256::MAX => champ("Prix de liquidation", "aucun : dette sans collatéral".to_string()),
                Some(pl) => champ("Prix de liquidation", format!("{} (en dessous : liquidable)", l.prix_lisible(pl))),
                None => {}
            }
            if let Some(m) = s.marge {
                let pct = pourcentage_coupe(m.wad);
                let phrase = if m.au_dessus {
                    format!("le prix du {} peut baisser de {pct} avant la liquidation", l.collateral.symbole)
                } else {
                    format!("le prix est déjà {pct} sous le prix de liquidation")
                };
                champ("Marge", phrase);
            }
        }
        if let Some(d) = l.depot {
            champ("Dépôt (côté prêteur)", montant_jeton(d, &l.pret));
        }
    }
    dire!();
    dire!("Lecture seule : rien n'a été signé ni envoyé. Ces chiffres décrivent l'état de la chaîne à ce bloc ;");
    dire!("ce n'est pas un conseil financier.");
}

/// Verdict d'un relevé pour une position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    /// Santé au-dessus du seuil (ou pas de dette).
    Ok,
    /// Santé sous le seuil.
    Alerte,
    /// Santé inconnue (prix illisible) : l'état d'alerte précédent est gardé tel quel.
    Inconnu,
}

/// Texte d'une ligne de surveillance et son verdict.
fn ligne_surveillance(l: &Ligne, r: &Releve, seuil: &Seuil) -> (String, Verdict) {
    let debut = format!("{} · bloc {} · {} ({})", date_paris(r.heure), nombre(r.bloc as f64, 0), l.nom(), id_court(l.marche.id));
    let Some(s) = &l.sante else {
        return if l.dette.is_zero() {
            (format!("{debut} · pas de dette"), Verdict::Ok)
        } else {
            (format!("{debut} · prix de l'oracle illisible : santé inconnue"), Verdict::Inconnu)
        };
    };
    let Some(f) = s.facteur_wad else {
        return (format!("{debut} · pas de dette"), Verdict::Ok);
    };
    let marge = match s.marge {
        Some(m) if m.au_dessus => format!("marge {}", pourcentage_coupe(m.wad)),
        Some(m) => format!("{} SOUS le prix de liquidation", pourcentage_coupe(m.wad)),
        None => "marge inconnue".to_string(),
    };
    let interets = match l.interets {
        Interets::Courus => String::new(),
        Interets::NonCourus { .. } => " · intérêts récents non comptés".to_string(),
    };
    if f < seuil.wad {
        let etat = if f < morpho_math::WAD { "LIQUIDABLE" } else { "sous le seuil" };
        (format!("ALERTE {debut} · santé {} {etat} {} · {marge}{interets}", facteur(f), seuil.texte), Verdict::Alerte)
    } else {
        (format!("{debut} · santé {} · {marge} · OK (seuil {}){interets}", facteur(f), seuil.texte), Verdict::Ok)
    }
}

/// Corps JSON d'une alerte : court, avec `text` (Slack, Mattermost…) et `content` (Discord) pour les messageries.
fn corps_alerte(genre: &str, adresse: Address, l: &Ligne, r: &Releve, seuil: &Seuil, texte: &str) -> Value {
    // Valeurs coupées comme à l'écran : santé à 3 décimales, marge à 2 décimales (en %), jamais arrondies vers le haut.
    let coupe = |wad: U256, decimales: i32| en_f64(wad / U256::from(10u8).pow(U256::from(18 - decimales)), decimales);
    let sante = l.sante.and_then(|s| s.facteur_wad).map(|f| coupe(f, 3));
    let marge = l
        .sante
        .and_then(|s| s.marge)
        .map(|m| if m.au_dessus { 1.0 } else { -1.0 } * en_f64(m.wad / U256::from(100_000_000_000_000u64), 2));
    json!({
        "source": "atelier-flare",
        "type": genre,
        "adresse": adresse.to_string(),
        "marche": l.marche.id.to_string(),
        "nom": l.nom(),
        "sante": sante,
        "seuil": seuil.texte,
        "marge_pct": marge,
        "bloc": r.bloc,
        "heure": date_paris(r.heure),
        "text": texte,
        "content": texte,
    })
}

/// Envoie un JSON à l'adresse web choisie par l'utilisateur (POST, 10 s au plus, sans suivre de redirection).
async fn envoyer_alerte(client: &reqwest::Client, url: &reqwest::Url, corps: &Value) -> Resultat<()> {
    let hote = url.host_str().unwrap_or("?");
    let rep = client.post(url.clone()).json(corps).send().await.map_err(|e| Erreur::Alerte(format!("{hote} : {e}")))?;
    if rep.status().is_success() { Ok(()) } else { Err(Erreur::Alerte(format!("{hote} a répondu HTTP {}", rep.status()))) }
}

fn client_alerte() -> Resultat<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent(concat!("atelier-flare/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| Erreur::Alerte(format!("client HTTP : {e}")))
}

/// Envoie l'alerte et dit ce qu'il en est (l'adresse complète n'est jamais affichée : elle peut contenir un secret).
async fn envoyer_et_dire(client: &reqwest::Client, url: &reqwest::Url, corps: &Value) {
    let hote = url.host_str().unwrap_or("?");
    match envoyer_alerte(client, url, corps).await {
        Ok(()) => dire!("    → alerte envoyée à {hote}"),
        Err(e) => dire!("    → {e}"),
    }
}

/// État d'alerte d'un marché, en surveillance.
#[derive(Default)]
struct EtatAlerte {
    en_alerte: bool,
    dernier_envoi: Option<Instant>,
}

pub async fn lancer(o: OptionsSante) -> Resultat<()> {
    let rpc = Rpc::nouveau(&o.rpc, PAUSE_RPC)?;
    rpc.verifier_chaine(CHAINE_FLARE).await?;
    let (bloc, _) = rpc.dernier_bloc().await?;

    // Marchés : ceux donnés à la main, sinon ceux découverts dans les journaux de Morpho.
    let (marches, origine) = if o.marches.is_empty() {
        let chemin = decouverte::chemin_cache()?;
        let autre_noeud;
        let journaux: &Rpc = if o.rpc_journaux == o.rpc {
            &rpc
        } else {
            autre_noeud = Rpc::nouveau(&o.rpc_journaux, decouverte::PAUSE_JOURNAUX)?;
            autre_noeud.verifier_chaine(CHAINE_FLARE).await?;
            &autre_noeud
        };
        let d = decouverte::decouvrir_avec_secours(journaux, o.secours_journaux.as_deref(), bloc, &chemin).await?;
        let origine = format!(
            "découverts dans les journaux de Morpho, lus jusqu'au bloc {} (cache : {})",
            nombre(d.lu_jusqu_a as f64, 0),
            d.cache.display()
        );
        (d.marches, origine)
    } else {
        (
            decouverte::marches_donnes(&rpc, &o.marches, bloc).await?,
            "indiqués avec --marche, paramètres vérifiés sur la chaîne".to_string(),
        )
    };

    let client = match &o.alerte_http {
        Some(_) => Some(client_alerte()?),
        None => None,
    };
    let mut jetons: HashMap<Address, Jeton> = HashMap::new();

    if !o.surveiller {
        let r = lire_releve(&rpc, o.adresse, &marches, &mut jetons).await?;
        afficher_releve(&o, &r, marches.len(), &origine);
        if let (Some(url), Some(client)) = (&o.alerte_http, &client) {
            for l in r.lignes.iter().filter(|l| l.sous_le_seuil(&o.seuil)) {
                let (texte, _) = ligne_surveillance(l, &r, &o.seuil);
                dire!("{texte}");
                envoyer_et_dire(client, url, &corps_alerte("alerte", o.adresse, l, &r, &o.seuil, &texte)).await;
            }
        }
        return Ok(());
    }

    dire!(
        "Surveillance de {} — {} marché(s) {} — un relevé toutes les {} s, seuil d'alerte {} (Ctrl+C pour arrêter)",
        o.adresse,
        marches.len(),
        if o.marches.is_empty() { "découverts dans les journaux de Morpho" } else { "indiqués avec --marche" },
        o.intervalle_s,
        o.seuil.texte
    );
    dire!("Les marchés créés après ce lancement ne seront vus qu'au prochain lancement.");
    let mut etats: HashMap<B256, EtatAlerte> = HashMap::new();
    let mut echecs = 0u32;
    loop {
        let debut = Instant::now();
        match lire_releve(&rpc, o.adresse, &marches, &mut jetons).await {
            Ok(r) => {
                echecs = 0;
                if r.lignes.is_empty() {
                    dire!(
                        "{} · bloc {} · aucune position dans les {} marché(s) lus",
                        date_paris(r.heure),
                        nombre(r.bloc as f64, 0),
                        marches.len()
                    );
                }
                for l in &r.lignes {
                    let (texte, verdict) = ligne_surveillance(l, &r, &o.seuil);
                    dire!("{texte}");
                    let etat = etats.entry(l.marche.id).or_default();
                    match verdict {
                        Verdict::Inconnu => {}
                        Verdict::Alerte => {
                            let rappel_du = etat.dernier_envoi.is_none_or(|t| t.elapsed() >= RAPPEL_ALERTE);
                            if let (Some(url), Some(client)) = (&o.alerte_http, &client)
                                && (!etat.en_alerte || rappel_du)
                            {
                                envoyer_et_dire(client, url, &corps_alerte("alerte", o.adresse, l, &r, &o.seuil, &texte)).await;
                                etat.dernier_envoi = Some(Instant::now());
                            }
                            etat.en_alerte = true;
                        }
                        Verdict::Ok => {
                            if etat.en_alerte {
                                let fin =
                                    format!("FIN D'ALERTE {} : santé revenue au-dessus du seuil {}", l.nom(), o.seuil.texte);
                                dire!("{fin}");
                                if let (Some(url), Some(client)) = (&o.alerte_http, &client)
                                    && etat.dernier_envoi.is_some()
                                {
                                    envoyer_et_dire(client, url, &corps_alerte("fin_alerte", o.adresse, l, &r, &o.seuil, &fin))
                                        .await;
                                }
                            }
                            etat.en_alerte = false;
                            etat.dernier_envoi = None;
                        }
                    }
                }
                // Une position en alerte qui disparaît (remboursée, ou soldée par une liquidation) : on le dit.
                for (id, etat) in etats.iter_mut().filter(|(id, e)| e.en_alerte && !r.lignes.iter().any(|l| l.marche.id == **id))
                {
                    let fin = format!("FIN D'ALERTE marché {} : plus aucune position (remboursée ou liquidée)", id_court(*id));
                    dire!("{fin}");
                    if let (Some(url), Some(client)) = (&o.alerte_http, &client)
                        && etat.dernier_envoi.is_some()
                    {
                        let corps = json!({
                            "source": "atelier-flare",
                            "type": "fin_alerte",
                            "adresse": o.adresse.to_string(),
                            "marche": id.to_string(),
                            "bloc": r.bloc,
                            "heure": date_paris(r.heure),
                            "text": fin,
                            "content": fin,
                        });
                        envoyer_et_dire(client, url, &corps).await;
                    }
                    etat.en_alerte = false;
                    etat.dernier_envoi = None;
                }
            }
            Err(e) => {
                echecs += 1;
                dire!("{} · lecture impossible ({echecs} de suite) : {e}", date_paris(maintenant()));
            }
        }
        tokio::time::sleep(Duration::from_secs(o.intervalle_s).saturating_sub(debut.elapsed())).await;
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use alloy_primitives::{address, uint};

    use super::*;
    use crate::morpho::MarketParams;

    fn ligne(facteur_wad: Option<U256>) -> Ligne {
        let params = MarketParams {
            loan_token: address!("e7cd86e13AC4309349F30B3435a9d337750fC82D"),
            collateral_token: address!("Ad552A648C74D49E10027AB8a618A3ad4901c5bE"),
            oracle: address!("183fe314130c9d4C1dcdC9695DAe6C92d913d29A"),
            irm: address!("E5B5627C5973AfAE1928a6b8e5c1D6AABFEC8a7a"),
            lltv: uint!(770_000_000_000_000_000_U256),
        };
        let sante = Sante {
            dette: U256::from(500_000_000u64),
            valeur_collateral: U256::from(950_000_000u64),
            emprunt_max: U256::from(731_500_000u64),
            facteur_wad,
            ltv_wad: None,
            prix_liquidation: None,
            marge: Some(morpho_math::Marge { au_dessus: true, wad: uint!(316_473_000_000_000_000_U256) }),
        };
        Ligne {
            marche: MarcheConnu { id: params.id(), bloc: 0, params },
            collateral: Jeton { symbole: "FXRP".into(), decimales: Some(6) },
            pret: Jeton { symbole: "USD₮0".into(), decimales: Some(6) },
            position: Position { supply_shares: U256::ZERO, borrow_shares: 1, collateral: 1 },
            dette: U256::from(500_000_000u64),
            depot: None,
            prix: None,
            sante: Some(sante),
            interets: Interets::Courus,
        }
    }

    fn seuil() -> Seuil {
        Seuil { wad: uint!(1_100_000_000_000_000_000_U256), texte: "1,10".into() }
    }

    #[test]
    fn lignes_de_surveillance_et_alertes() {
        let r = Releve { bloc: 75_838_427, heure: 1_796_138_516, lignes: Vec::new() };
        let (ok, verdict) = ligne_surveillance(&ligne(Some(uint!(1_463_000_000_000_000_000_U256))), &r, &seuil());
        assert_eq!(verdict, Verdict::Ok);
        assert!(ok.contains("FXRP/USD₮0 (0x2f31ab…7d942f) · santé 1,463 · marge 31,64 % · OK (seuil 1,10)"), "{ok}");
        let (texte, verdict) = ligne_surveillance(&ligne(Some(uint!(1_050_000_000_000_000_000_U256))), &r, &seuil());
        assert_eq!(verdict, Verdict::Alerte);
        assert!(texte.starts_with("ALERTE "), "{texte}");
        assert!(texte.contains("santé 1,050 sous le seuil 1,10"), "{texte}");
        let (texte, verdict) = ligne_surveillance(&ligne(Some(uint!(962_500_000_000_000_000_U256))), &r, &seuil());
        assert!(verdict == Verdict::Alerte && texte.contains("LIQUIDABLE"), "{texte}");
        // Au seuil exact : pas d'alerte (alerte seulement strictement en dessous).
        let (_, verdict) = ligne_surveillance(&ligne(Some(uint!(1_100_000_000_000_000_000_U256))), &r, &seuil());
        assert_eq!(verdict, Verdict::Ok);
        // Prix illisible avec une dette : verdict inconnu (l'état d'alerte précédent est gardé).
        let mut sans_prix = ligne(None);
        sans_prix.sante = None;
        let (texte, verdict) = ligne_surveillance(&sans_prix, &r, &seuil());
        assert_eq!(verdict, Verdict::Inconnu, "{texte}");
    }

    #[test]
    fn corps_json_de_l_alerte() {
        let r = Releve { bloc: 75_838_427, heure: 1_796_138_516, lignes: Vec::new() };
        let l = ligne(Some(uint!(1_050_000_000_000_000_000_U256)));
        let c = corps_alerte("alerte", Address::ZERO, &l, &r, &seuil(), "ALERTE essai");
        assert_eq!(c["source"], "atelier-flare");
        assert_eq!(c["type"], "alerte");
        assert_eq!(c["nom"], "FXRP/USD₮0");
        assert_eq!(c["sante"], 1.05);
        assert_eq!(c["marge_pct"], 31.64);
        assert_eq!(c["bloc"], 75_838_427);
        assert_eq!(c["text"], "ALERTE essai");
        assert_eq!(c["content"], "ALERTE essai");
        assert!(c.to_string().len() < 1_000, "le corps reste court");
    }
}
