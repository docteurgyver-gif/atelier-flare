# L'atelier de code ouvert pour Flare

*Claude & Doc Gyver* — [English version](README.en.md)

[![CI](https://github.com/docteurgyver-gif/atelier-flare/actions/workflows/ci.yml/badge.svg)](https://github.com/docteurgyver-gif/atelier-flare/actions/workflows/ci.yml)

Un atelier de petits outils libres, propres et utiles pour les personnes qui utilisent **Flare** (chaîne n° 14).
Chaque outil tourne **sur votre propre machine** et ne fait que **lire** la chaîne : aucune clé privée, aucune
signature, aucune transaction, aucun service à qui confier quoi que ce soit.

Premier livrable : un programme en ligne de commande, `atelier`, avec deux outils.

| Outil | Ce qu'il fait |
|---|---|
| `atelier sante` | Santé de **vos** positions Morpho Blue sur Flare : collatéral, dette, LTV, LLTV, facteur de santé, prix de liquidation, marge avant liquidation. Mode surveillance avec alerte. |
| `atelier ftso` | Prix FTSOv2 lus directement sur Flare (FLR/USD, XRP/USD, BTC/USD…), avec leur horodatage et leur âge. |

## Installation

Il faut Rust (installation : <https://rustup.rs>). Puis, dans le dossier du projet :

```bash
cargo build --release
```

Le programme se trouve ensuite dans `target/release/atelier`. Les essais : `cargo test --release`.

## `atelier sante` : santé de vos positions Morpho Blue

```bash
# Une lecture : toutes vos positions, dans tous les marchés Morpho de Flare
./target/release/atelier sante 0xVOTRE_ADRESSE

# Un seul marché (plus rapide : pas de découverte des marchés)
./target/release/atelier sante 0xVOTRE_ADRESSE --marche 0xIDENTIFIANT_DU_MARCHE

# Surveillance : une ligne par relevé, une ligne ALERTE quand la santé passe sous 1,10
./target/release/atelier sante 0xVOTRE_ADRESSE --surveiller --seuil 1.10 --intervalle 60

# La même chose, avec un court message JSON envoyé à VOTRE adresse web (webhook)
./target/release/atelier sante 0xVOTRE_ADRESSE --surveiller --alerte-http https://VOTRE_SERVICE/VOTRE_CROCHET
```

| Option | Rôle | Par défaut |
|---|---|---|
| `--marche <ID>` | Lire seulement ce marché (option répétable) | tous les marchés découverts |
| `--surveiller` | Relire en boucle (Ctrl+C pour arrêter) | une seule lecture |
| `--seuil <NOMBRE>` | Seuil d'alerte du facteur de santé (`1.10` ou `1,10`) | 1.10 |
| `--intervalle <SECONDES>` | Temps entre deux relevés en surveillance (10 au minimum) | 60 |
| `--alerte-http <URL>` | Votre adresse web qui reçoit un JSON quand la santé passe sous le seuil | aucune |
| `--rpc <URL>` | Nœud Flare pour les lectures | nœud public officiel |
| `--rpc-journaux <URL>` | Nœud pour relire les journaux de Morpho (découverte des marchés) | celui de `--rpc` (avec un secours automatique, voir plus bas) |

Exemple de sortie (**exemple fictif**, chiffres inventés pour l'illustration) :

```text
Santé de vos positions Morpho Blue sur Flare — lecture seule
Adresse : 0xVOTRE_ADRESSE
Bloc 75 840 000 du 01/12/2026 16:51:39 (heure de Paris)
17 marché(s) lu(s) — découverts dans les journaux de Morpho, lus jusqu'au bloc 75 840 000 (cache : ~/.cache/atelier-flare/marches-morpho-flare.json)

Marché FXRP/USD₮0 — id 0x2f31ab3fc12d6d10d1de9e5c74053126f03ac1f80a2e6d69d36a411fef7d942f
  Collatéral déposé      : 1 000,000000 FXRP
  Dette                  : 500,000000 USD₮0 (intérêts comptés jusqu'à ce bloc)
  Prix de l'oracle       : 1 FXRP = 0,950000 USD₮0
  Valeur du collatéral   : 950,000000 USD₮0 (au prix de l'oracle)
  LTV                    : 52,63 % (dette ÷ valeur du collatéral)
  LLTV                   : 77,00 % (LTV à partir de laquelle la position est liquidable)
  Facteur de santé       : 1,463 (sous 1, la position serait liquidable)
  Prix de liquidation    : 1 FXRP = 0,649351 USD₮0 (en dessous : liquidable)
  Marge                  : le prix du FXRP peut baisser de 31,64 % avant la liquidation
```

En surveillance, une ligne par relevé :

```text
01/12/2026 16:50:00 · bloc 75 839 980 · FXRP/USD₮0 (0x2f31ab…7d942f) · santé 1,463 · marge 31,64 % · OK (seuil 1,10)
ALERTE 01/12/2026 16:51:00 · bloc 75 840 035 · FXRP/USD₮0 (0x2f31ab…7d942f) · santé 1,050 sous le seuil 1,10 · marge 4,76 %
```

### Ce que veulent dire les chiffres

- **Collatéral déposé** : ce que vous avez mis en garantie dans ce marché.
- **Dette** : ce que vous devez, intérêts compris jusqu'au bloc lu.
- **Prix de l'oracle** : le prix que **Morpho** utilise pour ce marché (celui de son oracle), exprimé en jeton
  emprunté pour un jeton de collatéral. Ce n'est pas forcément le prix affiché par une plateforme d'échange.
- **Valeur du collatéral** : collatéral × prix de l'oracle, en jeton emprunté.
- **LTV** (*loan-to-value*, « prêt sur valeur ») : dette ÷ valeur du collatéral.
- **LLTV** (*liquidation LTV*) : la LTV maximale fixée pour ce marché. Si votre LTV la dépasse, la position peut
  être liquidée.
- **Facteur de santé** : (valeur du collatéral × LLTV) ÷ dette. Au-dessus de 1, la position n'est pas liquidable ;
  sous 1, elle l'est. Il est affiché tronqué (jamais arrondi vers le haut).
- **Prix de liquidation** : le prix de l'oracle sous lequel la position devient liquidable, à dette égale.
- **Marge** : de combien, en pourcentage, le prix de l'oracle peut baisser avant d'atteindre le prix de liquidation.
- **Dépôt (côté prêteur)** : si vous avez aussi prêté dans ce marché, le montant correspondant.

### Comment l'outil trouve vos marchés

Morpho Blue ne tient pas de liste de ses marchés : chaque création de marché laisse un événement `CreateMarket`
dans les journaux de la chaîne. L'outil relit ces journaux depuis le déploiement de Morpho sur Flare (bloc
52 378 788), par tranches de blocs, vérifie chaque marché (l'empreinte keccak256 de ses paramètres doit redonner son
identifiant), puis garde la liste dans une cache locale : `~/.cache/atelier-flare/marches-morpho-flare.json` (ou
`$XDG_CACHE_HOME/atelier-flare/`). Ensuite, il lit votre position dans chaque marché connu.

- **La première fois**, l'outil lit tout l'historique (environ 23,5 millions de blocs). Quand le nœud officiel
  accepte de grandes plages de blocs, c'est l'affaire de quelques secondes (relevé le 01/12/2026 à 16 h 54 :
  16 secondes en tout).
- Le nœud officiel n'accepte pas toujours ces grandes plages (relevé le même jour à 16 h 20 : 30 blocs par requête
  au plus). L'outil réessaie, puis, si le refus persiste, passe tout seul au second nœud public listé par la
  documentation de Flare (QuickNode, 10 000 blocs par requête) : environ 2 350 requêtes, soit 8 minutes (relevé :
  476 secondes), une seule fois. Une coupure ne fait presque rien perdre : la cache est écrite au fur et à mesure.
- **Ensuite**, seuls les nouveaux blocs sont relus : quelques secondes (mesuré le 01/12/2026 : 2 secondes en tout).
- Ce passage automatique n'a lieu que si vous n'avez indiqué aucun nœud. Si le nœud que vous avez choisi n'accepte
  que de petites plages, l'outil refuse de lancer des milliers de requêtes et vous propose `--rpc-journaux <URL>`
  ou `--marche <ID>`.

### Alerte HTTP (`--alerte-http`)

Quand la santé d'une position passe sous le seuil, l'outil envoie une requête `POST` avec un court JSON à l'adresse
que **vous** avez choisie (par exemple un crochet web de votre messagerie). Il renvoie un rappel au plus toutes les
30 minutes tant que la situation dure, et un message `fin_alerte` quand la santé repasse au-dessus du seuil (ou quand
la position disparaît : remboursée ou liquidée). Champs :
`source`, `type` (`alerte` ou `fin_alerte`), `adresse`, `marche`, `nom`, `sante`, `seuil`, `marge_pct`, `bloc`,
`heure`, et le texte de l'alerte dans `text` (compris par Slack, Mattermost…) et `content` (compris par Discord).
L'outil n'affiche que le nom du serveur, jamais l'adresse complète (elle peut contenir un secret), ne suit pas les
redirections et ne lance jamais de commande du système.

## `atelier ftso` : prix FTSOv2

```bash
./target/release/atelier ftso FLR/USD XRP/USD BTC/USD
./target/release/atelier ftso --liste        # les flux actifs, par ordre alphabétique
```

L'adresse du contrat FtsoV2 n'est pas écrite en dur : elle est demandée à chaque lancement au **registre officiel
des contrats de Flare**. Les noms sont comparés à la liste des flux actifs (`getSupportedFeedIds`), sans tenir
compte des majuscules ; un identifiant de 21 octets (`0x01…`) est aussi accepté. Sortie relevée le 01/12/2026 :

```text
Prix FTSOv2 sur Flare — bloc 75 839 432 du 01/12/2026 16:41:47 (heure de Paris)
FtsoV2 : 0x7BDE3Df0624114eDB3A67dFe6753e62f4e7c1d20 (adresse donnée par le registre des contrats de Flare 0xaD67FE66660Fb8dFE9d6b1b4240d8650e30F6019)

FLR/USD    1 FLR = 0,00492291 USD
           valeur brute 492 291 · 8 décimales · horodatage 01/12/2026 16:41:46 (il y a 4 s) · id 0x01464c522f55534400000000000000000000000000
XRP/USD    1 XRP = 0,951673 USD
           valeur brute 951 673 · 6 décimales · horodatage 01/12/2026 16:41:46 (il y a 4 s) · id 0x015852502f55534400000000000000000000000000
BTC/USD    1 BTC = 60 745,51 USD
           valeur brute 6 074 551 · 2 décimales · horodatage 01/12/2026 16:41:46 (il y a 4 s) · id 0x014254432f55534400000000000000000000000000
```

- **Valeur brute** et **décimales** : ce que renvoie FtsoV2 ; le prix vaut valeur ÷ 10^décimales (calcul exact, sans
  arrondi). Le nombre de décimales peut changer d'un flux à l'autre et dans le temps : il est relu à chaque fois.
- **Horodatage** : l'heure de la dernière mise à jour du flux ; **âge** : le temps écoulé depuis, selon l'horloge de
  votre PC. Les flux FTSOv2 « à latence de bloc » sont mis à jour environ toutes les 1,1 seconde.
- **Identifiant** : 21 octets = 1 octet de catégorie (01 crypto, 02 devise, 03 matière première, 04 action,
  21 personnalisé) puis le nom en ASCII complété par des zéros.

## Limites et approximations

- **Intérêts** : la dette est portée jusqu'au bloc lu en appliquant la formule de Morpho (`_accrueInterest`) avec le
  taux que renvoie le modèle de taux du marché (`borrowRateView`). Vérification du 01/12/2026 : sur une position test,
  le résultat est identique, à l'unité près, à celui de Morpho lui-même (simulation de `accrueInterest`). Si ce taux
  ne peut pas être lu, l'outil le dit et affiche la dette telle qu'enregistrée à la dernière mise à jour du marché.
- **Prix de liquidation** : calculé à dette égale. Les intérêts font monter la dette avec le temps, donc le prix de
  liquidation monte lentement lui aussi. Si le jeton emprunté n'est pas une monnaie stable, le prix est relatif
  (collatéral exprimé en jeton emprunté).
- **Oracle** : l'outil montre le prix que Morpho utilise. Une liquidation peut survenir très vite une fois le seuil
  franchi : un relevé toutes les 60 secondes ne remplace pas votre propre vigilance.
- **Surveillance** : les marchés créés après le lancement ne sont vus qu'au lancement suivant. Une lecture qui échoue
  est signalée par une ligne, puis l'outil réessaie au relevé suivant. L'envoi d'une alerte HTTP dépend du réseau et
  du service qui la reçoit.
- **Nœuds publics** : ils limitent le débit. L'outil reste poli : une requête à la fois, au plus 4 à 5 par seconde,
  reprises avec attente croissante sur les refus et les pannes, lectures de journaux par tranches bornées.
- **Votre adresse seulement** : l'outil lit les positions de l'adresse que vous lui donnez, rien d'autre. Il ne
  dresse aucune liste ni aucun classement des positions d'autrui.

## Lecture seule, par construction

- Aucune clé privée, aucun code de signature, aucune bibliothèque de portefeuille.
- Le module d'accès au nœud refuse toute méthode qui n'est pas une lecture : seules `eth_chainId`,
  `eth_blockNumber`, `eth_getBlockByNumber`, `eth_call`, `eth_getLogs` et `eth_getCode` peuvent partir (essai
  automatique à l'appui).
- L'outil vérifie que le nœud sert bien Flare (identifiant de chaîne 14) avant toute lecture.
- Les textes venus de la chaîne (symboles de jetons) sont nettoyés avant affichage : un symbole piégé ne peut pas
  piloter votre terminal.
- Code en Rust, `unsafe` interdit ; `unwrap`, `expect`, `todo` et `unimplemented` refusés par clippy.

## Adresses vérifiées le 01/12/2026

Aucune adresse ni interface n'est inventée. Chacune vient de la documentation officielle de Flare ou de nos propres relevés, et a été **relue sur la chaîne
le 01/12/2026** par un appel réussi.

| Élément | Valeur | Source et vérification du 01/12/2026 |
|---|---|---|
| Morpho Blue | `0xf4346f5132e810f80a28487a79c7559d9797e8b0` | Nos relevés (27/11/2026). `eth_getCode` : 15 582 octets. `idToMarketParams(0x2f31…942f)` : USD₮0 `0xe7cd…C82D`, FXRP `0xAd55…c5bE`, oracle `0x183f…d29A`, modèle de taux `0xE5B5…8a7a`, LLTV 77 %, conformes. `market(id)` et `position(id, adresse)` répondent. |
| Déploiement de Morpho | bloc 52 378 788 (17/12/2025 17:50:14) | Dichotomie sur `eth_getCode` : pas de code au bloc 52 378 787, du code au bloc 52 378 788, sur deux nœuds différents. Journal `SetOwner` émis par Morpho dans ce bloc (transaction `0x430288b6…549d`). |
| Événement `CreateMarket` | sujet `0xac4b2400f169220b0c0afdde7a0b32e775ba727ea1cb30b35f935cdaab8683ac` | keccak256 de `CreateMarket(bytes32,(address,address,address,address,uint256))`. Lecture complète des journaux par l'outil : 17 marchés, chacun vérifié (empreinte des paramètres = identifiant), même résultat qu'une lecture indépendante. |
| Registre des contrats de Flare | `0xaD67FE66660Fb8dFE9d6b1b4240d8650e30F6019` | dev.flare.network (référence Solidity : même adresse sur les quatre réseaux Flare). `eth_getCode` : 3 197 octets. `getAllContracts()` liste « FtsoV2 ». |
| FtsoV2 | `0x7BDE3Df0624114eDB3A67dFe6753e62f4e7c1d20` | **Non écrite en dur** : `getContractAddressByName("FtsoV2")` du registre, à chaque lancement. Du code à cette adresse ; `getFeedById(FLR/USD)` = (492 926 ; 8 ; horodatage) ; `calculateFeeByIds` = 0 ; `getSupportedFeedIds()` : 65 flux. |
| Nœud public officiel (par défaut) | `https://flare-api.flare.network/ext/C/rpc` | dev.flare.network (page « Network »). Identifiant de chaîne 14. `eth_getLogs` : limite variable (plus de 30 blocs refusés à 16 h 20 : « maximum is set to 30 » ; 1 000 000 de blocs acceptés à 16 h 50). |
| Nœud public QuickNode (secours des journaux) | `https://stylish-light-theorem.flare-mainnet.quiknode.pro/ext/bc/C/rpc` | Listé sur la même page de la documentation de Flare. Identifiant de chaîne 14. `eth_getLogs` : plage de 10 000 blocs acceptée, au-delà refusée (« eth_getLogs is limited to a 10,000 range »). |

Interfaces (sélecteurs calculés par keccak256, comparés à `cast sig` et contrôlés par un essai automatique), toutes
confirmées par un appel réussi le 01/12/2026 :

| Fonction | Sélecteur | Contrat |
|---|---|---|
| `idToMarketParams(bytes32)` | `0x2c3c9157` | Morpho Blue |
| `market(bytes32)` | `0x5c60e39a` | Morpho Blue |
| `position(bytes32,address)` | `0x93c52062` | Morpho Blue |
| `price()` | `0xa035b1fe` | oracle du marché (échelle 1e36, convention `IOracle` de Morpho) |
| `borrowRateView((address,address,address,address,uint256),(uint128,uint128,uint128,uint128,uint128,uint128))` | `0x8c00bf6b` | modèle de taux du marché |
| `decimals()` | `0x313ce567` | jetons ERC-20 |
| `symbol()` | `0x95d89b41` | jetons ERC-20 |
| `getContractAddressByName(string)` | `0x82760fca` | registre des contrats de Flare |
| `getFeedById(bytes21)` | `0x93e9f806` | FtsoV2, renvoie (valeur, décimales, horodatage) |
| `getSupportedFeedIds()` | `0xfa9962bc` | FtsoV2 |
| `calculateFeeByIds(bytes21[])` | `0x31af71a0` | FtsoV2 |

## Mentions

- Claude est un modèle d'IA d'Anthropic ; ce projet n'est ni affilié à Anthropic ni soutenu par Anthropic.
- Ce projet n'est affilié ni à Flare, ni à Morpho, ni à aucun protocole.
- Rien ici n'est un conseil financier : l'outil décrit l'état de la chaîne, il ne recommande rien.
- Logiciel fourni « tel quel », sans garantie d'aucune sorte (voir les licences).

## Contribuer

Idées, bugs et propositions : ouvrez une *issue*, en français ou en anglais. Les règles tiennent en trois lignes
dans [CONTRIBUTING.md](CONTRIBUTING.md). Pour signaler une faille : [SECURITY.md](SECURITY.md). Les versions sont
décrites dans [CHANGELOG.md](CHANGELOG.md).

## Licence

Au choix : [MIT](LICENSE-MIT) ou [Apache 2.0](LICENSE-APACHE) (`MIT OR Apache-2.0`).

## Pour les développeurs

```text
src/main.rs         point d'entrée
src/options.rs      ligne de commande (écrite à la main)
src/rpc.rs          accès JSON-RPC en lecture seule, cadencé, avec reprises
src/abi.rs          encodage et décodage ABI minimal, écrit à la main
src/adresses.rs     adresses vérifiées, avec leur source
src/morpho.rs       appels et réponses de Morpho Blue
src/morpho_math.rs  calculs de Morpho au bit près (parts, intérêts, santé)
src/decouverte.rs   découverte des marchés par les journaux CreateMarket, cache locale
src/sante.rs        outil « sante »
src/ftso.rs         outil « ftso »
src/texte.rs        mise en forme à la française, heure de Paris
```

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

Le contrôle automatique (GitHub Actions) relance ces trois commandes à chaque envoi.

*Claude & Doc Gyver*
