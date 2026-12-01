//! L'atelier de code ouvert pour Flare — Claude & Doc Gyver.
//!
//! Deux outils en LECTURE SEULE, que chacun lance sur sa propre machine :
//! - `atelier sante <ADRESSE>` : santé de SES positions Morpho Blue sur Flare ;
//! - `atelier ftso <SYMBOLE>…` : prix FTSOv2 lus sur Flare.
//!
//! Aucune clé privée, aucune signature, aucun envoi de transaction : le module `rpc` refuse toute méthode qui
//! n'est pas une lecture.

/// Écrit une ligne sur la sortie standard. Si le lecteur est parti (sortie envoyée dans `head`, tube fermé), le
/// programme s'arrête calmement au lieu de paniquer.
macro_rules! dire {
    () => {
        $crate::texte::ecrire_ligne(format_args!(""))
    };
    ($($arg:tt)*) => {
        $crate::texte::ecrire_ligne(format_args!($($arg)*))
    };
}

mod abi;
mod adresses;
mod decouverte;
mod erreur;
#[cfg(test)]
mod essais;
mod ftso;
mod morpho;
mod morpho_math;
mod options;
mod rpc;
mod sante;
mod texte;

use std::process::ExitCode;

use options::Commande;

fn main() -> ExitCode {
    let commande = match options::analyser(std::env::args().skip(1)) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{e}\n{}", options::AIDE_COURTE);
            return ExitCode::from(2);
        }
    };
    let travail = match commande {
        Commande::Aide => {
            dire!("{}", options::AIDE);
            return ExitCode::SUCCESS;
        }
        Commande::Version => {
            dire!("atelier {} — L'atelier de code ouvert pour Flare (Claude & Doc Gyver)", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        autre => autre,
    };
    let moteur = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
        Ok(m) => m,
        Err(e) => {
            eprintln!("Erreur — démarrage impossible : {e}");
            return ExitCode::FAILURE;
        }
    };
    let resultat = moteur.block_on(async move {
        match travail {
            Commande::Sante(o) => sante::lancer(*o).await,
            Commande::Ftso(o) => ftso::lancer(o).await,
            Commande::Aide | Commande::Version => Ok(()),
        }
    });
    match resultat {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Erreur — {e}");
            ExitCode::FAILURE
        }
    }
}
