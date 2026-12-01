//! Mise en forme pour un lecteur humain : nombres à la française, heure de Paris, montants exacts.

use alloy_primitives::{Address, B256, U256};

/// Nombre à la française : espace entre les milliers, virgule décimale (`decimales` chiffres après la virgule).
pub fn nombre(x: f64, decimales: usize) -> String {
    if !x.is_finite() {
        return "—".to_string();
    }
    let brut = format!("{:.*}", decimales, x.abs());
    let signe = if x < 0.0 && brut.chars().any(|c| c.is_ascii_digit() && c != '0') { "-" } else { "" };
    format!("{signe}{}", a_la_francaise(&brut))
}

/// Écrit un nombre décimal « 1234567.89 » à la française : « 1 234 567,89 ».
pub fn a_la_francaise(brut: &str) -> String {
    let (signe, reste) = match brut.strip_prefix('-') {
        Some(r) => ("-", r),
        None => ("", brut),
    };
    let (entier, fraction) = match reste.split_once('.') {
        Some((e, f)) => (e, Some(f)),
        None => (reste, None),
    };
    let chiffres: Vec<char> = entier.chars().collect();
    let mut sortie = String::from(signe);
    for (i, c) in chiffres.iter().enumerate() {
        if i > 0 && (chiffres.len() - i).is_multiple_of(3) {
            sortie.push(' ');
        }
        sortie.push(*c);
    }
    if let Some(f) = fraction {
        sortie.push(',');
        sortie.push_str(f);
    }
    sortie
}

/// `valeur ÷ 10^decimales` écrit en décimal EXACT, à l'anglaise et sans séparateur (« 1234.5600 »).
/// Des décimales négatives multiplient : (5, −2) → « 500 ».
pub fn decimal_brut(valeur: U256, decimales: i32) -> String {
    let chiffres = valeur.to_string();
    if decimales <= 0 {
        if valeur.is_zero() {
            return chiffres;
        }
        let zeros = usize::try_from(decimales.unsigned_abs()).unwrap_or(0);
        return format!("{chiffres}{}", "0".repeat(zeros));
    }
    let d = usize::try_from(decimales.unsigned_abs()).unwrap_or(0);
    if chiffres.len() <= d {
        format!("0.{}{chiffres}", "0".repeat(d - chiffres.len()))
    } else {
        let (e, f) = chiffres.split_at(chiffres.len() - d);
        format!("{e}.{f}")
    }
}

/// Montant d'un jeton, exact, à la française, coupé (sans arrondi) à `garder` décimales au plus.
pub fn montant(valeur: U256, decimales_jeton: u8, garder: usize) -> String {
    let brut = decimal_brut(valeur, i32::from(decimales_jeton));
    let coupe = match brut.split_once('.') {
        Some((e, _)) if garder == 0 => e.to_string(),
        Some((e, f)) => format!("{e}.{}", f.chars().take(garder).collect::<String>()),
        None => brut,
    };
    a_la_francaise(&coupe)
}

/// Valeur décimale en `f64` (pour l'affichage seulement ; les comparaisons se font en entiers).
pub fn en_f64(valeur: U256, decimales: i32) -> f64 {
    decimal_brut(valeur, decimales).parse::<f64>().unwrap_or(f64::NAN)
}

/// Nombre avec `chiffres` chiffres significatifs, à la française (« 0,950064 », « 60 469,4 »).
pub fn significatif(x: f64, chiffres: usize) -> String {
    if !x.is_finite() {
        return "—".to_string();
    }
    if x == 0.0 {
        return "0".to_string();
    }
    let ordre = x.abs().log10().floor() as i64;
    let voulu = i64::try_from(chiffres).unwrap_or(6) - 1 - ordre;
    let decimales = usize::try_from(voulu.clamp(0, 30)).unwrap_or(0);
    nombre(x, decimales)
}

/// Pourcentage d'une valeur × 1e18 (« 52,63 % »), arrondi à 2 décimales.
pub fn pourcentage_wad(wad: U256) -> String {
    format!("{} %", nombre(en_f64(wad, 16), 2))
}

/// Pourcentage d'une valeur × 1e18 coupé (sans arrondi) à 2 décimales (« 31,64 % » pour 0,316473) : pour une marge,
/// on n'affiche jamais plus que la vraie.
pub fn pourcentage_coupe(wad: U256) -> String {
    let brut = decimal_brut(wad / U256::from(100_000_000_000_000u64), 2);
    format!("{} %", a_la_francaise(&brut))
}

/// Facteur × 1e18 coupé (sans arrondi) à 3 décimales : on n'affiche jamais une santé meilleure que la vraie.
pub fn facteur(wad: U256) -> String {
    let brut = decimal_brut(wad, 18);
    match brut.split_once('.') {
        Some((e, f)) => a_la_francaise(&format!("{e}.{}", f.chars().take(3).collect::<String>())),
        None => a_la_francaise(&brut),
    }
}

/// Texte venu de la chaîne (symbole de jeton…) rendu sûr pour un terminal : sans caractères de contrôle (une
/// séquence d'échappement cachée dans un symbole ne doit pas pouvoir piloter le terminal), et borné en longueur.
pub fn nettoyer(texte: &str, longueur_max: usize) -> String {
    let propre: String = texte.chars().filter(|c| !c.is_control()).take(longueur_max).collect();
    if propre.trim().is_empty() { "?".to_string() } else { propre }
}

pub fn adresse_courte(a: Address) -> String {
    raccourcir(&a.to_string(), 6, 4)
}

pub fn id_court(id: B256) -> String {
    raccourcir(&id.to_string(), 8, 6)
}

fn raccourcir(s: &str, debut: usize, fin: usize) -> String {
    match (s.get(..debut), s.get(s.len().saturating_sub(fin)..)) {
        (Some(d), Some(f)) if s.len() > debut + fin => format!("{d}…{f}"),
        _ => s.to_string(),
    }
}

/// Durée lisible : « 42 s », « 7 min », « 3 h 05 », « 2 j 4 h ».
pub fn duree(secondes: u64) -> String {
    match secondes {
        0..=119 => format!("{secondes} s"),
        120..=7_199 => format!("{} min", secondes / 60),
        7_200..=172_799 => format!("{} h {:02}", secondes / 3_600, (secondes % 3_600) / 60),
        _ => format!("{} j {} h", secondes / 86_400, (secondes % 86_400) / 3_600),
    }
}

/// Jours écoulés depuis le 01/01/1970 pour une date du calendrier grégorien.
fn jours_depuis_date(annee: i64, mois: i64, jour: i64) -> i64 {
    let a = if mois <= 2 { annee - 1 } else { annee };
    let ere = a.div_euclid(400);
    let annee_ere = a - ere * 400;
    let jour_annee = (153 * (if mois > 2 { mois - 3 } else { mois + 9 }) + 2) / 5 + jour - 1;
    let jour_ere = annee_ere * 365 + annee_ere / 4 - annee_ere / 100 + jour_annee;
    ere * 146_097 + jour_ere - 719_468
}

/// Date du calendrier grégorien pour un nombre de jours écoulés depuis le 01/01/1970.
fn date_depuis_jours(jours: i64) -> (i64, i64, i64) {
    let z = jours + 719_468;
    let ere = z.div_euclid(146_097);
    let jour_ere = z - ere * 146_097;
    let annee_ere = (jour_ere - jour_ere / 1_460 + jour_ere / 36_524 - jour_ere / 146_096) / 365;
    let jour_annee = jour_ere - (365 * annee_ere + annee_ere / 4 - annee_ere / 100);
    let mp = (5 * jour_annee + 2) / 153;
    let jour = jour_annee - (153 * mp + 2) / 5 + 1;
    let mois = if mp < 10 { mp + 3 } else { mp - 9 };
    let annee = annee_ere + ere * 400 + i64::from(mois <= 2);
    (annee, mois, jour)
}

/// Dernier dimanche d'un mois de 31 jours, en jours depuis le 01/01/1970 (le 01/01/1970 était un jeudi).
fn dernier_dimanche(annee: i64, mois: i64) -> i64 {
    let fin = jours_depuis_date(annee, mois, 31);
    fin - (fin + 4).rem_euclid(7)
}

/// Heure de Paris (heure d'été du dernier dimanche de mars au dernier dimanche d'octobre, bascule à 1 h UTC).
pub fn date_paris(secondes_unix: u64) -> String {
    let t = i64::try_from(secondes_unix).unwrap_or(i64::MAX / 4);
    let (annee_utc, _, _) = date_depuis_jours(t.div_euclid(86_400));
    let debut_ete = dernier_dimanche(annee_utc, 3) * 86_400 + 3_600;
    let fin_ete = dernier_dimanche(annee_utc, 10) * 86_400 + 3_600;
    let decalage = if t >= debut_ete && t < fin_ete { 7_200 } else { 3_600 };
    let local = t + decalage;
    let (annee, mois, jour) = date_depuis_jours(local.div_euclid(86_400));
    let s = local.rem_euclid(86_400);
    format!("{jour:02}/{mois:02}/{annee} {:02}:{:02}:{:02}", s / 3_600, (s % 3_600) / 60, s % 60)
}

/// Écrit une ligne sur la sortie standard (voir la macro `dire!`). Tube fermé par le lecteur : arrêt sans bruit ;
/// autre erreur d'écriture (disque plein…) : message et arrêt en échec.
pub fn ecrire_ligne(args: std::fmt::Arguments<'_>) {
    use std::io::Write as _;
    if let Err(e) = writeln!(std::io::stdout().lock(), "{args}") {
        if e.kind() == std::io::ErrorKind::BrokenPipe {
            std::process::exit(0);
        }
        eprintln!("Erreur — écriture impossible sur la sortie : {e}");
        std::process::exit(1);
    }
}

/// Heure de l'horloge du PC (secondes Unix).
pub fn maintenant() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use alloy_primitives::uint;

    use super::*;

    #[test]
    fn nombres_a_la_francaise() {
        assert_eq!(nombre(1_234_567.891, 2), "1 234 567,89");
        assert_eq!(nombre(999.5, 0), "1 000");
        assert_eq!(nombre(-12.5, 1), "-12,5");
        assert_eq!(nombre(-0.001, 2), "0,00");
        assert_eq!(a_la_francaise("-1234.5"), "-1 234,5");
    }

    /// Mise à l'échelle par les décimales : exacte, sans passer par les nombres à virgule.
    #[test]
    fn decimales_exactes() {
        // FLR/USD lu sur FtsoV2 le 01/12/2026 : valeur 492 926, 8 décimales → 0,00492926.
        assert_eq!(decimal_brut(U256::from(492_926u64), 8), "0.00492926");
        // BTC/USD : 6 046 937, 2 décimales → 60 469,37.
        assert_eq!(a_la_francaise(&decimal_brut(U256::from(6_046_937u64), 2)), "60 469,37");
        assert_eq!(decimal_brut(U256::from(5u8), -2), "500");
        assert_eq!(decimal_brut(U256::ZERO, -3), "0");
        assert_eq!(decimal_brut(U256::from(7u8), 0), "7");
        // Prix d'oracle FXRP/USD₮0 (36 décimales) relu le 01/12/2026.
        let prix = uint!(950_063_552_748_781_488_635_567_521_042_465_246_U256);
        assert_eq!(decimal_brut(prix, 36), "0.950063552748781488635567521042465246");
        assert_eq!(significatif(en_f64(prix, 36), 6), "0,950064");
        // 12 345,999999 FXRP (6 décimales) coupés à 2 décimales, sans arrondi.
        assert_eq!(montant(U256::from(12_345_999_999u64), 6, 2), "12 345,99");
        assert_eq!(montant(U256::from(12_345_999_999u64), 6, 0), "12 345");
    }

    #[test]
    fn facteurs_et_pourcentages() {
        assert_eq!(facteur(uint!(1_463_000_000_000_000_000_U256)), "1,463");
        // 0,9999 n'est jamais affiché « 1,000 ».
        assert_eq!(facteur(uint!(999_999_999_999_999_999_U256)), "0,999");
        assert_eq!(pourcentage_wad(uint!(526_315_789_473_684_211_U256)), "52,63 %");
        assert_eq!(pourcentage_coupe(uint!(316_473_000_000_000_000_U256)), "31,64 %");
        assert_eq!(pourcentage_coupe(uint!(39_000_000_000_000_000_U256)), "3,90 %");
        assert_eq!(pourcentage_coupe(uint!(1_500_000_000_000_000_000_U256)), "150,00 %");
        assert_eq!(significatif(60_469.37, 6), "60 469,4");
        assert_eq!(significatif(0.00492926, 6), "0,00492926");
    }

    #[test]
    fn textes_venus_de_la_chaine() {
        assert_eq!(nettoyer("USD₮0", 16), "USD₮0");
        assert_eq!(nettoyer("EVIL\u{1b}[2J", 16), "EVIL[2J");
        assert_eq!(nettoyer("\u{7}\u{0}", 16), "?");
        assert_eq!(nettoyer("ABCDEFGHIJKLMNOPQRSTUVWXYZ", 5), "ABCDE");
    }

    #[test]
    fn durees() {
        assert_eq!(duree(4), "4 s");
        assert_eq!(duree(600), "10 min");
        assert_eq!(duree(3 * 3_600 + 5 * 60), "3 h 05");
        assert_eq!(duree(2 * 86_400 + 4 * 3_600), "2 j 4 h");
    }

    #[test]
    fn heure_de_paris_hiver_et_ete() {
        assert_eq!(date_paris(1_793_319_545), "30/10/2026 01:19:05");
        assert_eq!(date_paris(1_784_116_800), "15/07/2026 14:00:00");
        assert_eq!(date_paris(1_774_745_999), "29/03/2026 01:59:59");
        assert_eq!(date_paris(1_774_746_000), "29/03/2026 03:00:00");
        // Déploiement de Morpho sur Flare : bloc 52 378 788, heure 1 765 990 214.
        assert_eq!(date_paris(1_765_990_214), "17/12/2025 17:50:14");
    }
}
