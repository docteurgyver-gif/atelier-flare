//! Adresses et points d'accès utilisés par l'atelier. AUCUNE n'est inventée : chacune vient de la documentation
//! officielle de Flare ou de nos propres relevés, et a été relue sur la chaîne le
//! 01/12/2026 par un appel réussi (détail dans le README, « Adresses vérifiées le 01/12/2026 »).

use alloy_primitives::{Address, address};

/// Identifiant de la chaîne Flare (réseau principal).
pub const CHAINE_FLARE: u64 = 14;

/// Morpho Blue sur Flare. Source : nos relevés du 27/11/2026. Relu sur la chaîne le 01/12/2026 :
/// 15 582 octets de code ; `idToMarketParams(0x2f31…942f)` = USD₮0 / FXRP / oracle 0x183f…d29A / IRM 0xE5B5…8a7a /
/// LLTV 77 %, conforme à nos relevés.
pub const MORPHO: Address = address!("f4346f5132e810f80a28487a79c7559d9797e8b0");

/// Premier bloc où le code de Morpho existe (17/12/2025 17:50:14, heure de Paris). Trouvé le 01/12/2026 par
/// dichotomie sur `eth_getCode` (pas de code au bloc 52 378 787, code au bloc 52 378 788, sur deux nœuds différents),
/// et confirmé par le journal `SetOwner` émis par la transaction de déploiement 0x4302…549d dans ce même bloc.
pub const MORPHO_BLOC_DEPLOIEMENT: u64 = 52_378_788;

/// Registre des contrats de Flare (`FlareContractRegistry`), même adresse sur les quatre réseaux Flare.
/// Source : dev.flare.network (référence Solidity). Relu le 01/12/2026 : 3 197 octets de code ;
/// `getAllContracts()` liste « FtsoV2 ».
pub const REGISTRE_FLARE: Address = address!("aD67FE66660Fb8dFE9d6b1b4240d8650e30F6019");

/// Nom sous lequel le registre donne l'adresse de FtsoV2 (sensible à la casse).
pub const NOM_FTSO_V2: &str = "FtsoV2";

/// Nœud public officiel de Flare (dev.flare.network, page « Network »). Relevé le 01/12/2026 : sa limite de plage
/// pour `eth_getLogs` varie (plus de 30 blocs refusés à 16 h 20, 1 000 000 de blocs acceptés à 16 h 50).
pub const RPC_OFFICIEL: &str = "https://flare-api.flare.network/ext/C/rpc";

/// Second nœud public listé par la documentation officielle de Flare (hébergé par QuickNode). Il accepte
/// `eth_getLogs` sur 10 000 blocs par requête (relevé le 01/12/2026) : il sert de SECOURS pour relire les journaux
/// de Morpho quand le nœud officiel n'accepte que de petites plages (et seulement si l'utilisateur n'a choisi aucun
/// nœud lui-même).
pub const RPC_SECOURS_JOURNAUX: &str = "https://stylish-light-theorem.flare-mainnet.quiknode.pro/ext/bc/C/rpc";

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// L'adresse du registre est recopiée avec sa somme de contrôle (majuscules/minuscules) de la documentation :
    /// elle doit être valide.
    #[test]
    fn somme_de_controle_du_registre() {
        let lue = Address::parse_checksummed("0xaD67FE66660Fb8dFE9d6b1b4240d8650e30F6019", None).unwrap();
        assert_eq!(lue, REGISTRE_FLARE);
    }
}
