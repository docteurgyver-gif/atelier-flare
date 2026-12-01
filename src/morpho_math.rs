//! Calculs de Morpho Blue, au bit près (mêmes arrondis que le contrat).
//!
//! Transcription en Rust du contrat Morpho Blue, vérifiée contre une vraie liquidation (essai
//! `interets_courus_au_bit_pres`) : `MathLib`, `SharesMathLib` (VIRTUAL_SHARES = 1e6, VIRTUAL_ASSETS = 1), `_accrueInterest` et
//! `_isHealthy`. S'y ajoute la santé d'une position telle que l'atelier l'affiche.
//!
//! Échelles : WAD = 1e18 ; prix de l'oracle = 1e36 × (jetons prêtés par jeton de collatéral), en unités de base,
//! soit `36 + décimales du prêt − décimales du collatéral` décimales (convention `IOracle` de Morpho).

use std::fmt;

use alloy_primitives::{U256, uint};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MathError {
    Overflow(&'static str),
    Underflow(&'static str),
    DivisionByZero(&'static str),
    Uint128Overflow(&'static str),
}

impl fmt::Display for MathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MathError::Overflow(c) => write!(f, "dépassement de capacité dans {c}"),
            MathError::Underflow(c) => write!(f, "résultat négatif dans {c}"),
            MathError::DivisionByZero(c) => write!(f, "division par zéro dans {c}"),
            MathError::Uint128Overflow(c) => write!(f, "valeur hors bornes uint128 dans {c}"),
        }
    }
}

pub type MathResult<T> = Result<T, MathError>;

/// Totaux d'un marché (mêmes champs que `Market` de Morpho).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MarketState {
    pub total_supply_assets: u128,
    pub total_supply_shares: u128,
    pub total_borrow_assets: u128,
    pub total_borrow_shares: u128,
    pub last_update: u128,
    pub fee: u128,
}

pub const WAD: U256 = uint!(1_000_000_000_000_000_000_U256);
pub const ORACLE_PRICE_SCALE: U256 = uint!(1_000_000_000_000_000_000_000_000_000_000_000_000_U256);
pub const VIRTUAL_SHARES: U256 = uint!(1_000_000_U256);
pub const VIRTUAL_ASSETS: U256 = uint!(1_U256);

const ONE: U256 = uint!(1_U256);

fn u(x: u128) -> U256 {
    U256::from(x)
}

/// `(x * y) / d` arrondi vers le bas.
pub fn mul_div_down(x: U256, y: U256, d: U256) -> MathResult<U256> {
    if d.is_zero() {
        return Err(MathError::DivisionByZero("mulDivDown"));
    }
    let prod = x.checked_mul(y).ok_or(MathError::Overflow("mulDivDown"))?;
    Ok(prod / d)
}

/// `(x * y + (d - 1)) / d` arrondi vers le haut.
pub fn mul_div_up(x: U256, y: U256, d: U256) -> MathResult<U256> {
    if d.is_zero() {
        return Err(MathError::DivisionByZero("mulDivUp"));
    }
    let prod = x.checked_mul(y).ok_or(MathError::Overflow("mulDivUp"))?;
    let num = prod.checked_add(d - ONE).ok_or(MathError::Overflow("mulDivUp"))?;
    Ok(num / d)
}

pub fn w_mul_down(x: U256, y: U256) -> MathResult<U256> {
    mul_div_down(x, y, WAD)
}

/// Approximation de Taylor (3 termes) de `e^(x·n) − 1`, utilisée par Morpho pour composer les intérêts.
pub fn w_taylor_compounded(x: U256, n: U256) -> MathResult<U256> {
    let first_term = x.checked_mul(n).ok_or(MathError::Overflow("wTaylorCompounded"))?;
    let two_wad = WAD.checked_mul(uint!(2_U256)).ok_or(MathError::Overflow("wTaylorCompounded"))?;
    let three_wad = WAD.checked_mul(uint!(3_U256)).ok_or(MathError::Overflow("wTaylorCompounded"))?;
    let second_term = mul_div_down(first_term, first_term, two_wad)?;
    let third_term = mul_div_down(second_term, first_term, three_wad)?;
    first_term.checked_add(second_term).and_then(|v| v.checked_add(third_term)).ok_or(MathError::Overflow("wTaylorCompounded"))
}

fn virt(total_assets: U256, total_shares: U256) -> MathResult<(U256, U256)> {
    let a = total_assets.checked_add(VIRTUAL_ASSETS).ok_or(MathError::Overflow("actifs virtuels"))?;
    let s = total_shares.checked_add(VIRTUAL_SHARES).ok_or(MathError::Overflow("parts virtuelles"))?;
    Ok((a, s))
}

/// Parts → actifs, arrondi haut (`SharesMathLib.toAssetsUp`).
pub fn to_assets_up(shares: U256, total_assets: U256, total_shares: U256) -> MathResult<U256> {
    let (a, s) = virt(total_assets, total_shares)?;
    mul_div_up(shares, a, s)
}

/// Parts → actifs, arrondi bas (`SharesMathLib.toAssetsDown`).
pub fn to_assets_down(shares: U256, total_assets: U256, total_shares: U256) -> MathResult<U256> {
    let (a, s) = virt(total_assets, total_shares)?;
    mul_div_down(shares, a, s)
}

/// Actifs → parts, arrondi bas (`SharesMathLib.toSharesDown`).
pub fn to_shares_down(assets: U256, total_assets: U256, total_shares: U256) -> MathResult<U256> {
    let (a, s) = virt(total_assets, total_shares)?;
    mul_div_down(assets, s, a)
}

pub fn to_u128(x: U256, ctx: &'static str) -> MathResult<u128> {
    u128::try_from(x).map_err(|_| MathError::Uint128Overflow(ctx))
}

/// Réplique de `Morpho._accrueInterest` : totaux du marché portés à l'instant `timestamp`.
/// `borrow_rate` est le taux par seconde (WAD) renvoyé par le modèle de taux (`borrowRateView`).
pub fn accrue_interest(market: &MarketState, borrow_rate: U256, timestamp: u64) -> MathResult<MarketState> {
    let mut m = *market;
    let ts = u128::from(timestamp);
    let elapsed = ts.checked_sub(m.last_update).ok_or(MathError::Underflow("block.timestamp - lastUpdate"))?;
    if elapsed == 0 {
        return Ok(m);
    }
    let interest = w_mul_down(u(m.total_borrow_assets), w_taylor_compounded(borrow_rate, u(elapsed))?)?;
    let interest128 = to_u128(interest, "interest")?;
    m.total_borrow_assets = m.total_borrow_assets.checked_add(interest128).ok_or(MathError::Overflow("totalBorrowAssets"))?;
    m.total_supply_assets = m.total_supply_assets.checked_add(interest128).ok_or(MathError::Overflow("totalSupplyAssets"))?;
    if m.fee != 0 {
        let fee_amount = w_mul_down(interest, u(m.fee))?;
        let supply_minus_fee =
            u(m.total_supply_assets).checked_sub(fee_amount).ok_or(MathError::Underflow("totalSupplyAssets - feeAmount"))?;
        let fee_shares = to_shares_down(fee_amount, supply_minus_fee, u(m.total_supply_shares))?;
        let fs128 = to_u128(fee_shares, "feeShares")?;
        m.total_supply_shares = m.total_supply_shares.checked_add(fs128).ok_or(MathError::Overflow("totalSupplyShares"))?;
    }
    m.last_update = ts;
    Ok(m)
}

/// Dette d'une position en actifs : parts d'emprunt → actifs, arrondi HAUT (comme `_isHealthy`).
pub fn borrowed_assets(borrow_shares: u128, market: &MarketState) -> MathResult<U256> {
    to_assets_up(u(borrow_shares), u(market.total_borrow_assets), u(market.total_borrow_shares))
}

/// Dépôt d'un prêteur en actifs : parts de dépôt → actifs, arrondi bas.
pub fn supplied_assets(supply_shares: U256, market: &MarketState) -> MathResult<U256> {
    to_assets_down(supply_shares, u(market.total_supply_assets), u(market.total_supply_shares))
}

/// Valeur du collatéral en unités du jeton prêté : `collatéral × prix / 1e36` (arrondi bas).
pub fn collateral_value(collateral: u128, collateral_price: U256) -> MathResult<U256> {
    mul_div_down(u(collateral), collateral_price, ORACLE_PRICE_SCALE)
}

/// Capacité d'emprunt maximale : `collatéral·prix/1e36` (bas) puis `× lltv / 1e18` (bas).
pub fn max_borrow(collateral: u128, collateral_price: U256, lltv: U256) -> MathResult<U256> {
    w_mul_down(collateral_value(collateral, collateral_price)?, lltv)
}

/// Plus petit prix d'oracle (échelle 1e36) pour lequel la position est SAINE. Liquidable ⇔ prix < cette valeur.
/// `None` sans dette ; `U256::MAX` si dette > 0 et collatéral (ou LLTV) nul.
pub fn min_healthy_price(collateral: u128, borrowed: U256, lltv: U256) -> MathResult<Option<U256>> {
    if borrowed.is_zero() {
        return Ok(None);
    }
    if collateral == 0 || lltv.is_zero() {
        return Ok(Some(U256::MAX));
    }
    let k = mul_div_up(borrowed, WAD, lltv)?;
    Ok(Some(mul_div_up(k, ORACLE_PRICE_SCALE, u(collateral))?))
}

/// Nombre de décimales du prix de l'oracle Morpho : `36 + décimales du prêt − décimales du collatéral`.
/// Prix « humain » (jetons prêtés pour UN jeton de collatéral) = prix de l'oracle ÷ 10^ce nombre.
pub fn oracle_price_decimals(loan_decimals: u8, collateral_decimals: u8) -> i32 {
    36 + i32::from(loan_decimals) - i32::from(collateral_decimals)
}

/// Écart relatif entre le prix actuel et le prix de liquidation, × 1e18.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Marge {
    /// Vrai : le prix est au-dessus du prix de liquidation (position saine).
    pub au_dessus: bool,
    /// |prix − prix de liquidation| ÷ prix, × 1e18.
    pub wad: U256,
}

/// Santé d'une position, calculée comme Morpho (arrondis compris).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sante {
    /// Dette, en unités du jeton prêté (arrondi haut).
    pub dette: U256,
    /// Valeur du collatéral au prix de l'oracle, en unités du jeton prêté (arrondi bas).
    pub valeur_collateral: U256,
    /// Emprunt maximal permis par la LLTV (arrondi bas) : au-delà, la position est liquidable.
    pub emprunt_max: U256,
    /// Facteur de santé × 1e18 = emprunt_max × 1e18 ÷ dette (arrondi bas). `None` sans dette.
    pub facteur_wad: Option<U256>,
    /// LTV × 1e18 = dette × 1e18 ÷ valeur du collatéral (arrondi haut). `None` sans dette ou sans collatéral.
    pub ltv_wad: Option<U256>,
    /// Prix de liquidation (échelle de l'oracle) : sous ce prix, la position est liquidable. `None` sans dette ;
    /// `U256::MAX` si dette sans collatéral.
    pub prix_liquidation: Option<U256>,
    /// Distance au prix de liquidation. `None` sans dette, sans collatéral ou sans prix.
    pub marge: Option<Marge>,
}

/// Santé d'une position. `marche` doit porter les intérêts courus (voir `accrue_interest`).
pub fn health(collateral: u128, borrow_shares: u128, marche: &MarketState, prix: U256, lltv: U256) -> MathResult<Sante> {
    let dette = borrowed_assets(borrow_shares, marche)?;
    let valeur_collateral = collateral_value(collateral, prix)?;
    let emprunt_max = max_borrow(collateral, prix, lltv)?;
    let facteur_wad = if dette.is_zero() { None } else { Some(mul_div_down(emprunt_max, WAD, dette)?) };
    let ltv_wad =
        if dette.is_zero() || valeur_collateral.is_zero() { None } else { Some(mul_div_up(dette, WAD, valeur_collateral)?) };
    let prix_liquidation = min_healthy_price(collateral, dette, lltv)?;
    let marge = match prix_liquidation {
        Some(pl) if pl != U256::MAX && !prix.is_zero() => {
            let (au_dessus, ecart) = if prix >= pl { (true, prix - pl) } else { (false, pl - prix) };
            mul_div_down(ecart, WAD, prix).ok().map(|wad| Marge { au_dessus, wad })
        }
        _ => None,
    };
    Ok(Sante { dette, valeur_collateral, emprunt_max, facteur_wad, ltv_wad, prix_liquidation, marge })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn wad(x: u64) -> U256 {
        U256::from(x) * uint!(1_000_000_000_000_000_U256) // x millièmes de WAD
    }

    /// Parts → actifs : la dette s'arrondit vers le HAUT, le dépôt vers le BAS (calculs faits à la main).
    #[test]
    fn parts_vers_actifs_arrondis() {
        // Marché vide : 1e6 parts virtuelles pour 1 actif virtuel. 1e6 parts = exactement 1 actif.
        assert_eq!(to_assets_up(uint!(1_000_000_U256), U256::ZERO, U256::ZERO).unwrap(), uint!(1_U256));
        assert_eq!(to_assets_down(uint!(1_000_000_U256), U256::ZERO, U256::ZERO).unwrap(), uint!(1_U256));
        // 3 parts, totaux 10 actifs / 20 parts : 3 × 11 / 1 000 020 = 0,000033 → 1 en haut, 0 en bas.
        assert_eq!(to_assets_up(uint!(3_U256), uint!(10_U256), uint!(20_U256)).unwrap(), uint!(1_U256));
        assert_eq!(to_assets_down(uint!(3_U256), uint!(10_U256), uint!(20_U256)).unwrap(), U256::ZERO);
        // Totaux réels du marché FXRP/USD₮0 (relus le 01/12/2026 au bloc 75 838 427), 1e16 parts d'emprunt :
        // 1e16 × (13 715 154 591 605 + 1) / (13 156 997 482 338 353 939 + 1 000 000) = 10 424 228 331,74…
        // (calcul exact en entiers) → 10 424 228 332 en haut, 10 424 228 331 en bas (≈ 10 424,23 USD₮0).
        let m = MarketState {
            total_supply_assets: 15_495_566_759_026,
            total_supply_shares: 14_934_595_352_069_186_844,
            total_borrow_assets: 13_715_154_591_605,
            total_borrow_shares: 13_156_997_482_338_353_939,
            last_update: 1_796_138_516,
            fee: 0,
        };
        let parts = 10_000_000_000_000_000u128;
        assert_eq!(borrowed_assets(parts, &m).unwrap(), U256::from(10_424_228_332u64));
        assert_eq!(
            to_assets_down(U256::from(parts), U256::from(m.total_borrow_assets), U256::from(m.total_borrow_shares)).unwrap(),
            U256::from(10_424_228_331u64)
        );
    }

    /// 1 000 FXRP (6 déc.) au prix 0,95 USD₮0 (6 déc.), LLTV 77 %, dette 500 USD₮0 :
    /// valeur 950 ; emprunt max 950 × 0,77 = 731,5 ; santé 731,5 / 500 = 1,463 ; LTV 500 / 950 = 52,63… % ;
    /// prix de liquidation 500 / (1 000 × 0,77) = 0,649350649… → 0,64935065 avec les arrondis de Morpho ;
    /// marge (0,95 − 0,64935065) / 0,95 = 31,647… %.
    #[test]
    fn sante_calculee_a_la_main() {
        let m = MarketState {
            total_supply_assets: 0,
            total_supply_shares: 0,
            total_borrow_assets: 500_000_000,
            total_borrow_shares: 500_000_000_000_000, // 1e6 parts par actif, comme au départ d'un marché
            last_update: 0,
            fee: 0,
        };
        let prix = uint!(950_000_000_000_000_000_000_000_000_000_000_000_U256); // 0,95 × 1e36
        let lltv = wad(770);
        let s = health(1_000_000_000, 500_000_000_000_000, &m, prix, lltv).unwrap();
        assert_eq!(s.dette, U256::from(500_000_000u64));
        assert_eq!(s.valeur_collateral, U256::from(950_000_000u64));
        assert_eq!(s.emprunt_max, U256::from(731_500_000u64));
        assert_eq!(s.facteur_wad, Some(wad(1_463)));
        assert_eq!(s.ltv_wad, Some(uint!(526_315_789_473_684_211_U256)));
        // k = ⌈500 000 000 × 1e18 / 0,77e18⌉ = 649 350 650 ; prix = ⌈k × 1e36 / 1e9⌉ = 649 350 650 × 1e27.
        let pl = U256::from(649_350_650u64) * uint!(1_000_000_000_000_000_000_000_000_000_U256);
        assert_eq!(s.prix_liquidation, Some(pl));
        // Le seuil est exact : au seuil la position est saine, un cran dessous elle est liquidable.
        assert!(max_borrow(1_000_000_000, pl, lltv).unwrap() >= s.dette);
        assert!(max_borrow(1_000_000_000, pl - uint!(1_U256), lltv).unwrap() < s.dette);
        // Marge = (0,95 − 0,64935065) / 0,95 = 0,30064935 / 0,95 = 0,316473 tout juste (× 1e18).
        let marge = s.marge.unwrap();
        assert!(marge.au_dessus);
        assert_eq!(marge.wad, uint!(316_473_000_000_000_000_U256));
    }

    #[test]
    fn sante_sans_dette_ou_sans_collateral() {
        let m = MarketState {
            total_supply_assets: 0,
            total_supply_shares: 0,
            total_borrow_assets: 100,
            total_borrow_shares: 100_000_000,
            last_update: 0,
            fee: 0,
        };
        let prix = ORACLE_PRICE_SCALE;
        let sans_dette = health(1_000, 0, &m, prix, wad(860)).unwrap();
        assert_eq!(sans_dette.facteur_wad, None);
        assert_eq!(sans_dette.prix_liquidation, None);
        assert_eq!(sans_dette.marge, None);
        let sans_collateral = health(0, 100_000_000, &m, prix, wad(860)).unwrap();
        assert_eq!(sans_collateral.facteur_wad, Some(U256::ZERO));
        assert_eq!(sans_collateral.prix_liquidation, Some(U256::MAX));
        assert_eq!(sans_collateral.ltv_wad, None);
        assert_eq!(sans_collateral.marge, None);
    }

    /// Position déjà sous le prix de liquidation : santé < 1 et marge « en dessous ».
    #[test]
    fn sante_sous_le_seuil() {
        let m = MarketState {
            total_supply_assets: 0,
            total_supply_shares: 0,
            total_borrow_assets: 800,
            total_borrow_shares: 800_000_000,
            last_update: 0,
            fee: 0,
        };
        // 1 000 unités de collatéral à 1,0 ; LLTV 77 % → emprunt max 770 < dette 800 : santé 0,9625.
        let s = health(1_000, 800_000_000, &m, ORACLE_PRICE_SCALE, wad(770)).unwrap();
        assert_eq!(s.facteur_wad, Some(uint!(962_500_000_000_000_000_U256)));
        let marge = s.marge.unwrap();
        assert!(!marge.au_dessus);
        // Prix de liquidation = ⌈⌈800e18/0,77e18⌉ × 1e36 / 1000⌉ = 1 039 × 1e33 → écart 3,9 %.
        assert_eq!(s.prix_liquidation, Some(U256::from(1_039u64) * uint!(1_000_000_000_000_000_000_000_000_000_000_000_U256)));
        assert_eq!(marge.wad, uint!(39_000_000_000_000_000_U256));
    }

    /// Décimales du prix de l'oracle (convention IOracle) : WFLR (18 déc.) prêté en USD₮0 (6 déc.) → 1e24, comme
    /// l'oracle 0x6952…91DF relu le 27/11/2026 ; FXRP (6) / USD₮0 (6) → 1e36.
    #[test]
    fn decimales_du_prix() {
        assert_eq!(oracle_price_decimals(6, 18), 24);
        assert_eq!(oracle_price_decimals(6, 6), 36);
        assert_eq!(oracle_price_decimals(18, 6), 48);
        // 10 000 WFLR (1e22 unités) à 0,0049 USD₮0 (prix 0,0049 × 1e24 = 4,9e21) valent 49 USD₮0 (49e6 unités).
        let prix = uint!(4_900_000_000_000_000_000_000_U256);
        assert_eq!(collateral_value(10_000_000_000_000_000_000_000, prix).unwrap(), U256::from(49_000_000u64));
    }

    /// Liquidation réelle du marché WLD/USDC de World Chain, transaction 0x27e0f8bd…, bloc 36 991 953
    /// (29/10/2026) : intérêts courus et dette retombent sur les événements `AccrueInterest` et `Liquidate`.
    #[test]
    fn interets_courus_au_bit_pres() {
        let avant = MarketState {
            total_supply_assets: 1_601_054_603_711,
            total_supply_shares: 1_534_550_159_964_415_721,
            total_borrow_assets: 1_430_934_138_690,
            total_borrow_shares: 1_335_511_649_499_636_002,
            last_update: 1_793_319_543,
            fee: 0,
        };
        let marche = accrue_interest(&avant, uint!(2_041_790_058_U256), 1_793_319_545).unwrap();
        assert_eq!(marche.total_borrow_assets - avant.total_borrow_assets, 5_843);
        assert_eq!(marche.total_supply_assets - avant.total_supply_assets, 5_843);
        assert_eq!(marche.last_update, 1_793_319_545);
        assert_eq!(borrowed_assets(13_300_588_146_176_526, &marche).unwrap(), U256::from(14_250_917_039u64));
    }

    #[test]
    fn interets_avec_frais() {
        let m = MarketState {
            total_supply_assets: 2_000_000_000_000,
            total_supply_shares: 2_000_000_000_000_000_000,
            total_borrow_assets: 1_000_000_000_000,
            total_borrow_shares: 1_000_000_000_000_000_000,
            last_update: 1_000,
            fee: 100_000_000_000_000_000, // 10 % des intérêts
        };
        // 10 % par an ≈ 3 170 979 198 par seconde (WAD), sur une heure : ≈ 11 415 525 d'intérêts.
        let apres = accrue_interest(&m, uint!(3_170_979_198_U256), 4_600).unwrap();
        let interet = apres.total_borrow_assets - m.total_borrow_assets;
        assert!((11_415_000..11_416_500).contains(&interet), "{interet}");
        assert!(apres.total_supply_shares > m.total_supply_shares, "les frais créent des parts de dépôt");
        assert!(accrue_interest(&m, uint!(1_U256), 999).is_err(), "le temps ne recule pas");
    }
}
