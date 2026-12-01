//! Encodage et décodage ABI minimal, écrit à la main : pas de bibliothèque de portefeuille, rien qui sache signer.
//!
//! Chaque signature ci-dessous a été vérifiée le 01/12/2026 par un appel réussi sur Flare (voir le README, « Adresses
//! vérifiées »). Les sélecteurs sont recalculés par keccak256 et comparés, dans les essais, aux valeurs données par
//! `cast sig` ce jour-là.

use alloy_primitives::{Address, B256, U256, keccak256};

use crate::erreur::{Erreur, Resultat};

// Morpho Blue
pub const SIG_ID_TO_MARKET_PARAMS: &str = "idToMarketParams(bytes32)";
pub const SIG_MARKET: &str = "market(bytes32)";
pub const SIG_POSITION: &str = "position(bytes32,address)";
/// Événement émis par Morpho à la création d'un marché (`EventsLib.CreateMarket(Id indexed id, MarketParams)`).
pub const SIG_CREATE_MARKET: &str = "CreateMarket(bytes32,(address,address,address,address,uint256))";
// Oracle Morpho (IOracle) et modèle de taux (IIrm)
pub const SIG_PRICE: &str = "price()";
pub const SIG_BORROW_RATE_VIEW: &str =
    "borrowRateView((address,address,address,address,uint256),(uint128,uint128,uint128,uint128,uint128,uint128))";
// Jetons ERC-20
pub const SIG_DECIMALS: &str = "decimals()";
pub const SIG_SYMBOL: &str = "symbol()";
// Registre des contrats de Flare et FtsoV2
pub const SIG_GET_CONTRACT_ADDRESS_BY_NAME: &str = "getContractAddressByName(string)";
pub const SIG_GET_FEED_BY_ID: &str = "getFeedById(bytes21)";
pub const SIG_GET_SUPPORTED_FEED_IDS: &str = "getSupportedFeedIds()";
pub const SIG_CALCULATE_FEE_BY_IDS: &str = "calculateFeeByIds(bytes21[])";

/// Les 4 premiers octets de keccak256(signature).
pub fn selecteur(signature: &str) -> [u8; 4] {
    let h = keccak256(signature.as_bytes());
    [h[0], h[1], h[2], h[3]]
}

/// Sujet (topic 0) d'un événement : keccak256(signature).
pub fn sujet(signature: &str) -> B256 {
    keccak256(signature.as_bytes())
}

pub fn mot_u256(v: U256) -> [u8; 32] {
    v.to_be_bytes::<32>()
}

pub fn mot_adresse(a: Address) -> [u8; 32] {
    let mut m = [0u8; 32];
    m[12..].copy_from_slice(a.as_slice());
    m
}

pub fn mot_b256(b: B256) -> [u8; 32] {
    b.0
}

/// Un `bytesN` (N ≤ 32) est aligné à GAUCHE dans son mot, complété par des zéros.
pub fn mot_bytes21(id: &[u8; 21]) -> [u8; 32] {
    let mut m = [0u8; 32];
    m[..21].copy_from_slice(id);
    m
}

/// Données d'appel : sélecteur puis arguments statiques, un mot chacun.
pub fn appel(signature: &str, mots: &[[u8; 32]]) -> Vec<u8> {
    let mut d = Vec::with_capacity(4 + 32 * mots.len());
    d.extend_from_slice(&selecteur(signature));
    for m in mots {
        d.extend_from_slice(m);
    }
    d
}

/// Données d'appel pour une fonction qui prend une seule `string`.
pub fn appel_chaine(signature: &str, texte: &str) -> Vec<u8> {
    let octets = texte.as_bytes();
    let mut d = appel(signature, &[mot_u256(U256::from(32u8)), mot_u256(U256::from(octets.len()))]);
    d.extend_from_slice(octets);
    d.resize(d.len() + (32 - octets.len() % 32) % 32, 0);
    d
}

/// Données d'appel pour une fonction qui prend un seul `bytes21[]`.
pub fn appel_tableau_bytes21(signature: &str, ids: &[[u8; 21]]) -> Vec<u8> {
    let mut mots = vec![mot_u256(U256::from(32u8)), mot_u256(U256::from(ids.len()))];
    mots.extend(ids.iter().map(mot_bytes21));
    appel(signature, &mots)
}

/// Le mot numéro `i` (32 octets) des données.
pub fn mot(d: &[u8], i: usize) -> Resultat<[u8; 32]> {
    let debut = i.checked_mul(32).ok_or_else(|| Erreur::Decodage("position hors bornes".into()))?;
    d.get(debut..debut + 32)
        .and_then(|s| <[u8; 32]>::try_from(s).ok())
        .ok_or_else(|| Erreur::Decodage(format!("réponse trop courte ({} octets, mot {i} demandé)", d.len())))
}

pub fn lire_u256(d: &[u8], i: usize) -> Resultat<U256> {
    Ok(U256::from_be_bytes(mot(d, i)?))
}

/// Entier non signé de `bits` bits : les octets de tête doivent être nuls.
fn lire_borne(d: &[u8], i: usize, octets_utiles: usize, quoi: &str) -> Resultat<U256> {
    let m = mot(d, i)?;
    if m[..32 - octets_utiles].iter().any(|&o| o != 0) {
        return Err(Erreur::Decodage(format!("{quoi} hors bornes (mot {i})")));
    }
    Ok(U256::from_be_bytes(m))
}

pub fn lire_u128(d: &[u8], i: usize) -> Resultat<u128> {
    u128::try_from(lire_borne(d, i, 16, "uint128")?).map_err(|_| Erreur::Decodage("uint128 hors bornes".into()))
}

pub fn lire_u64(d: &[u8], i: usize) -> Resultat<u64> {
    u64::try_from(lire_borne(d, i, 8, "uint64")?).map_err(|_| Erreur::Decodage("uint64 hors bornes".into()))
}

pub fn lire_u8(d: &[u8], i: usize) -> Resultat<u8> {
    u8::try_from(lire_borne(d, i, 1, "uint8")?).map_err(|_| Erreur::Decodage("uint8 hors bornes".into()))
}

/// `int8` : signe étendu sur tout le mot (0x00… pour un positif, 0xff… pour un négatif).
pub fn lire_i8(d: &[u8], i: usize) -> Resultat<i8> {
    let m = mot(d, i)?;
    let v = i8::from_be_bytes([m[31]]);
    let tete = if v < 0 { 0xff } else { 0x00 };
    if m[..31].iter().any(|&o| o != tete) {
        return Err(Erreur::Decodage(format!("int8 mal encodé (mot {i})")));
    }
    Ok(v)
}

pub fn lire_adresse(d: &[u8], i: usize) -> Resultat<Address> {
    let m = mot(d, i)?;
    if m[..12].iter().any(|&o| o != 0) {
        return Err(Erreur::Decodage(format!("adresse mal encodée (mot {i})")));
    }
    Ok(Address::from_slice(&m[12..]))
}

/// Un décalage ou une longueur ABI, converti en `usize` borné par la taille des données.
fn lire_taille(d: &[u8], position_octet: usize) -> Resultat<usize> {
    let m = d
        .get(position_octet..position_octet + 32)
        .and_then(|s| <[u8; 32]>::try_from(s).ok())
        .ok_or_else(|| Erreur::Decodage("décalage hors des données".into()))?;
    let v = U256::from_be_bytes(m);
    usize::try_from(v).ok().filter(|&n| n <= d.len()).ok_or_else(|| Erreur::Decodage("taille ABI incohérente".into()))
}

/// Les octets d'une valeur dynamique (`string`, `bytes`) dont le décalage est dans le mot `i`.
fn lire_dynamique(d: &[u8], i: usize) -> Resultat<&[u8]> {
    let decalage = lire_taille(d, i * 32)?;
    let longueur = lire_taille(d, decalage)?;
    let debut = decalage + 32;
    d.get(debut..debut + longueur).ok_or_else(|| Erreur::Decodage("valeur dynamique tronquée".into()))
}

/// Une `string` renvoyée seule (décalage dans le mot 0). Les octets non UTF-8 sont remplacés.
pub fn lire_chaine(d: &[u8]) -> Resultat<String> {
    Ok(String::from_utf8_lossy(lire_dynamique(d, 0)?).into_owned())
}

/// Symbole d'un jeton : `string` (cas normal) ou `bytes32` (anciens jetons). `None` si illisible.
pub fn lire_symbole(d: &[u8]) -> Option<String> {
    if let Ok(s) = lire_chaine(d) {
        return Some(s);
    }
    if d.len() == 32 {
        let utiles: Vec<u8> = d.iter().copied().take_while(|&o| o != 0).collect();
        return Some(String::from_utf8_lossy(&utiles).into_owned());
    }
    None
}

/// Un `bytes21[]` renvoyé seul (décalage dans le mot 0). Les 11 octets de fin de chaque mot doivent être nuls.
pub fn lire_tableau_bytes21(d: &[u8]) -> Resultat<Vec<[u8; 21]>> {
    let decalage = lire_taille(d, 0)?;
    let n = lire_taille(d, decalage)?;
    let mut sortie = Vec::with_capacity(n);
    for k in 0..n {
        let debut = decalage + 32 + 32 * k;
        let m = d.get(debut..debut + 32).ok_or_else(|| Erreur::Decodage("tableau bytes21 tronqué".into()))?;
        if m[21..].iter().any(|&o| o != 0) {
            return Err(Erreur::Decodage("bytes21 mal encodé".into()));
        }
        let mut id = [0u8; 21];
        id.copy_from_slice(&m[..21]);
        sortie.push(id);
    }
    Ok(sortie)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use alloy_primitives::{address, hex};

    use super::*;

    /// Sélecteurs donnés par `cast sig` le 01/12/2026, et sujet de CreateMarket lu dans les vrais journaux de Morpho
    /// sur Flare ce jour-là.
    #[test]
    fn selecteurs_verifies() {
        assert_eq!(selecteur(SIG_ID_TO_MARKET_PARAMS), hex!("2c3c9157"));
        assert_eq!(selecteur(SIG_MARKET), hex!("5c60e39a"));
        assert_eq!(selecteur(SIG_POSITION), hex!("93c52062"));
        assert_eq!(selecteur(SIG_PRICE), hex!("a035b1fe"));
        assert_eq!(selecteur(SIG_BORROW_RATE_VIEW), hex!("8c00bf6b"));
        assert_eq!(selecteur(SIG_DECIMALS), hex!("313ce567"));
        assert_eq!(selecteur(SIG_SYMBOL), hex!("95d89b41"));
        assert_eq!(selecteur(SIG_GET_CONTRACT_ADDRESS_BY_NAME), hex!("82760fca"));
        assert_eq!(selecteur(SIG_GET_FEED_BY_ID), hex!("93e9f806"));
        assert_eq!(selecteur(SIG_GET_SUPPORTED_FEED_IDS), hex!("fa9962bc"));
        assert_eq!(selecteur(SIG_CALCULATE_FEE_BY_IDS), hex!("31af71a0"));
        assert_eq!(
            sujet(SIG_CREATE_MARKET),
            B256::from(hex!("ac4b2400f169220b0c0afdde7a0b32e775ba727ea1cb30b35f935cdaab8683ac"))
        );
    }

    #[test]
    fn appel_avec_une_chaine() {
        // getContractAddressByName("FtsoV2") : sélecteur, décalage 0x20, longueur 6, « FtsoV2 » complété à 32 octets.
        let d = appel_chaine(SIG_GET_CONTRACT_ADDRESS_BY_NAME, "FtsoV2");
        assert_eq!(d.len(), 4 + 32 * 3);
        assert_eq!(&d[..4], &hex!("82760fca"));
        assert_eq!(d[4 + 31], 0x20);
        assert_eq!(d[4 + 63], 6);
        assert_eq!(&d[68..74], b"FtsoV2");
        assert!(d[74..].iter().all(|&o| o == 0));
    }

    #[test]
    fn appel_avec_un_tableau_bytes21() {
        let flr: [u8; 21] = hex!("01464c522f55534400000000000000000000000000");
        let d = appel_tableau_bytes21(SIG_CALCULATE_FEE_BY_IDS, &[flr]);
        assert_eq!(d.len(), 4 + 32 * 3);
        assert_eq!(d[4 + 31], 0x20);
        assert_eq!(d[4 + 63], 1);
        assert_eq!(&d[68..89], &flr);
        assert!(d[89..].iter().all(|&o| o == 0));
    }

    #[test]
    fn lectures_bornees() {
        let mut d = vec![0u8; 64];
        d[31] = 0x2a;
        d[32..].copy_from_slice(&[0xff; 32]);
        assert_eq!(lire_u8(&d, 0).unwrap(), 42);
        assert_eq!(lire_i8(&d, 1).unwrap(), -1);
        assert!(lire_u8(&d, 1).is_err());
        assert!(lire_adresse(&d, 1).is_err());
        assert!(mot(&d, 2).is_err());
        let a = address!("e7cd86e13ac4309349f30b3435a9d337750fc82d");
        assert_eq!(lire_adresse(&mot_adresse(a), 0).unwrap(), a);
    }

    #[test]
    fn symboles_string_ou_bytes32() {
        // symbol() de USD₮0 sur Flare (relu le 01/12/2026) : une `string` UTF-8 de 7 octets.
        let mut d = mot_u256(U256::from(32u8)).to_vec();
        d.extend_from_slice(&mot_u256(U256::from(7u8)));
        let mut texte = "USD₮0".as_bytes().to_vec();
        texte.resize(32, 0);
        d.extend_from_slice(&texte);
        assert_eq!(lire_symbole(&d).unwrap(), "USD₮0");
        // Ancien format bytes32.
        let mut b = [0u8; 32];
        b[..3].copy_from_slice(b"MKR");
        assert_eq!(lire_symbole(&b).unwrap(), "MKR");
        // Longueur annoncée plus grande que les données : refusé, sans paniquer.
        let mut faux = mot_u256(U256::from(32u8)).to_vec();
        faux.extend_from_slice(&mot_u256(U256::from(1_000_000u32)));
        assert!(lire_chaine(&faux).is_err());
    }

    #[test]
    fn tableau_bytes21() {
        let flr: [u8; 21] = hex!("01464c522f55534400000000000000000000000000");
        let xrp: [u8; 21] = hex!("015852502f55534400000000000000000000000000");
        let d = appel_tableau_bytes21("x()", &[flr, xrp]);
        assert_eq!(lire_tableau_bytes21(&d[4..]).unwrap(), vec![flr, xrp]);
    }
}
