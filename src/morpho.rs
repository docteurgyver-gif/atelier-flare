//! Morpho Blue : paramètres d'un marché, totaux, positions — encodage des appels et lecture des réponses.
//! Interfaces vérifiées le 01/12/2026 par des appels réussis sur Flare (voir `abi.rs` et le README).

use alloy_primitives::{Address, B256, U256, keccak256};
use serde::{Deserialize, Serialize};

use crate::abi;
use crate::erreur::{Erreur, Resultat};
use crate::morpho_math::MarketState;

/// Paramètres d'un marché Morpho (`MarketParams`). Ils ne changent jamais : l'identifiant du marché en est l'empreinte.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MarketParams {
    pub loan_token: Address,
    pub collateral_token: Address,
    pub oracle: Address,
    pub irm: Address,
    pub lltv: U256,
}

impl MarketParams {
    /// `abi.encode(marketParams)` : structure statique, 5 mots de 32 octets.
    pub fn mots(&self) -> [[u8; 32]; 5] {
        [
            abi::mot_adresse(self.loan_token),
            abi::mot_adresse(self.collateral_token),
            abi::mot_adresse(self.oracle),
            abi::mot_adresse(self.irm),
            abi::mot_u256(self.lltv),
        ]
    }

    /// Identifiant Morpho du marché : `keccak256(abi.encode(marketParams))` (`MarketParamsLib.id`).
    pub fn id(&self) -> B256 {
        keccak256(self.mots().concat())
    }

    /// Lit 5 mots à partir du mot `premier`.
    pub fn lire(d: &[u8], premier: usize) -> Resultat<Self> {
        Ok(Self {
            loan_token: abi::lire_adresse(d, premier)?,
            collateral_token: abi::lire_adresse(d, premier + 1)?,
            oracle: abi::lire_adresse(d, premier + 2)?,
            irm: abi::lire_adresse(d, premier + 3)?,
            lltv: abi::lire_u256(d, premier + 4)?,
        })
    }
}

/// Position d'une adresse dans un marché (`position(id, user)`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Position {
    /// Parts de dépôt (côté prêteur).
    pub supply_shares: U256,
    /// Parts d'emprunt (la dette).
    pub borrow_shares: u128,
    /// Collatéral déposé, en unités de base du jeton.
    pub collateral: u128,
}

impl Position {
    pub fn est_vide(&self) -> bool {
        self.supply_shares.is_zero() && self.borrow_shares == 0 && self.collateral == 0
    }
}

pub fn appel_id_to_market_params(id: B256) -> Vec<u8> {
    abi::appel(abi::SIG_ID_TO_MARKET_PARAMS, &[abi::mot_b256(id)])
}

pub fn appel_market(id: B256) -> Vec<u8> {
    abi::appel(abi::SIG_MARKET, &[abi::mot_b256(id)])
}

pub fn appel_position(id: B256, utilisateur: Address) -> Vec<u8> {
    abi::appel(abi::SIG_POSITION, &[abi::mot_b256(id), abi::mot_adresse(utilisateur)])
}

pub fn appel_price() -> Vec<u8> {
    abi::appel(abi::SIG_PRICE, &[])
}

/// `borrowRateView(MarketParams, Market)` du modèle de taux : deux structures statiques, 5 + 6 mots.
pub fn appel_borrow_rate_view(p: &MarketParams, m: &MarketState) -> Vec<u8> {
    let mut mots = p.mots().to_vec();
    for v in [m.total_supply_assets, m.total_supply_shares, m.total_borrow_assets, m.total_borrow_shares, m.last_update, m.fee] {
        mots.push(abi::mot_u256(U256::from(v)));
    }
    abi::appel(abi::SIG_BORROW_RATE_VIEW, &mots)
}

/// Réponse de `market(id)` : 6 × uint128.
pub fn lire_market(d: &[u8]) -> Resultat<MarketState> {
    Ok(MarketState {
        total_supply_assets: abi::lire_u128(d, 0)?,
        total_supply_shares: abi::lire_u128(d, 1)?,
        total_borrow_assets: abi::lire_u128(d, 2)?,
        total_borrow_shares: abi::lire_u128(d, 3)?,
        last_update: abi::lire_u128(d, 4)?,
        fee: abi::lire_u128(d, 5)?,
    })
}

/// Réponse de `position(id, user)` : (uint256 supplyShares, uint128 borrowShares, uint128 collateral).
pub fn lire_position(d: &[u8]) -> Resultat<Position> {
    Ok(Position { supply_shares: abi::lire_u256(d, 0)?, borrow_shares: abi::lire_u128(d, 1)?, collateral: abi::lire_u128(d, 2)? })
}

/// Réponse de `idToMarketParams(id)`, VÉRIFIÉE : l'empreinte des paramètres doit redonner l'identifiant demandé, et le
/// marché doit exister (un identifiant inconnu rend des paramètres tout à zéro).
pub fn lire_params_verifies(d: &[u8], id: B256) -> Resultat<MarketParams> {
    let p = MarketParams::lire(d, 0)?;
    if p == (MarketParams {
        loan_token: Address::ZERO,
        collateral_token: Address::ZERO,
        oracle: Address::ZERO,
        irm: Address::ZERO,
        lltv: U256::ZERO,
    }) {
        return Err(Erreur::Verification(format!("le marché {id} n'existe pas sur Morpho Blue (Flare)")));
    }
    if p.id() != id {
        return Err(Erreur::Verification(format!("le marché {id} ne correspond pas à ses paramètres ({})", p.id())));
    }
    Ok(p)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use alloy_primitives::{address, b256, uint};

    use super::*;

    /// Marché FXRP/USD₮0 : paramètres relus sur la chaîne le 01/12/2026 par `idToMarketParams`. Leur empreinte doit redonner l'identifiant du marché.
    fn fxrp_usdt0() -> MarketParams {
        MarketParams {
            loan_token: address!("e7cd86e13AC4309349F30B3435a9d337750fC82D"),
            collateral_token: address!("Ad552A648C74D49E10027AB8a618A3ad4901c5bE"),
            oracle: address!("183fe314130c9d4C1dcdC9695DAe6C92d913d29A"),
            irm: address!("E5B5627C5973AfAE1928a6b8e5c1D6AABFEC8a7a"),
            lltv: uint!(770_000_000_000_000_000_U256),
        }
    }

    #[test]
    fn identifiant_d_un_marche() {
        assert_eq!(fxrp_usdt0().id(), b256!("2f31ab3fc12d6d10d1de9e5c74053126f03ac1f80a2e6d69d36a411fef7d942f"));
    }

    #[test]
    fn parametres_verifies() {
        let p = fxrp_usdt0();
        let d = p.mots().concat();
        assert_eq!(lire_params_verifies(&d, p.id()).unwrap(), p);
        // Mauvais identifiant : refusé.
        assert!(lire_params_verifies(&d, B256::repeat_byte(7)).is_err());
        // Marché inconnu (tout à zéro) : refusé.
        assert!(lire_params_verifies(&[0u8; 160], B256::repeat_byte(7)).is_err());
    }

    #[test]
    fn encodage_des_appels() {
        let id = fxrp_usdt0().id();
        let a = appel_position(id, address!("00000000000000000000000000000000000000aa"));
        assert_eq!(a.len(), 4 + 64);
        assert_eq!(a[4 + 63], 0xaa);
        let m = MarketState {
            total_supply_assets: 1,
            total_supply_shares: 2,
            total_borrow_assets: 3,
            total_borrow_shares: 4,
            last_update: 5,
            fee: 6,
        };
        let b = appel_borrow_rate_view(&fxrp_usdt0(), &m);
        assert_eq!(b.len(), 4 + 11 * 32);
        assert_eq!(b[4 + 32 * 11 - 1], 6);
    }

    #[test]
    fn lecture_d_une_position() {
        let mut d = Vec::new();
        d.extend_from_slice(&abi::mot_u256(U256::ZERO));
        d.extend_from_slice(&abi::mot_u256(U256::from(1_234_567u64)));
        d.extend_from_slice(&abi::mot_u256(U256::from(9_876_543_210u64)));
        let p = lire_position(&d).unwrap();
        assert_eq!(p.borrow_shares, 1_234_567);
        assert_eq!(p.collateral, 9_876_543_210);
        assert!(!p.est_vide());
        assert!(lire_position(&d[..64]).is_err());
    }
}
