//! Erreurs de l'atelier : chaque échec dit d'où il vient, en clair.

use std::fmt;

use crate::morpho_math::MathError;

#[derive(Debug)]
pub enum Erreur {
    /// Ligne de commande incorrecte.
    Options(String),
    /// Le nœud ne répond pas, ou répond mal (réseau, code HTTP).
    Acces(String),
    /// Le nœud a répondu par une erreur JSON-RPC (par exemple un appel refusé par un contrat).
    Refus { methode: String, code: i64, message: String },
    /// Réponse illisible.
    Decodage(String),
    /// Une vérification a échoué (mauvaise chaîne, identifiant de marché incohérent…).
    Verification(String),
    /// Calcul impossible (division par zéro, dépassement de capacité).
    Calcul(MathError),
    /// Lecture ou écriture d'un fichier.
    Fichier(std::io::Error),
    /// Envoi d'une alerte HTTP vers l'adresse choisie par l'utilisateur.
    Alerte(String),
    /// Le nœud des journaux n'accepte que de petites plages de blocs : relire l'historique serait déraisonnable.
    PlageEtroite { noeud: String, blocs: u64, requetes: u64 },
}

impl Erreur {
    /// Erreur sans doute passagère (nœud surchargé, délai dépassé) : la redemander plus tard a un sens.
    pub fn est_passagere(&self) -> bool {
        match self {
            Erreur::Refus { message, .. } => message_passager(message),
            Erreur::Acces(_) => true,
            _ => false,
        }
    }
}

/// Reconnaît les messages d'erreur JSON-RPC qui annoncent une surcharge ou un délai dépassé.
/// Attention : « requested too many blocks » (limite de plage des journaux) n'est PAS passager.
pub fn message_passager(message: &str) -> bool {
    let m = message.to_ascii_lowercase();
    [
        "timed out",
        "timeout",
        "rate limit",
        "too many requests",
        "try again",
        "temporarily",
        "busy",
        "overloaded",
        // Nœud derrière un répartiteur, un bloc en retard sur le bloc demandé.
        "header not found",
        "unknown block",
        "missing trie node",
        "unfinalized",
    ]
    .iter()
    .any(|motif| m.contains(motif))
}

impl fmt::Display for Erreur {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Erreur::Options(m) => write!(f, "ligne de commande : {m}"),
            Erreur::Acces(m) => write!(f, "accès au nœud : {m}"),
            Erreur::Refus { methode, code, message } => write!(f, "{methode} refusé par le nœud (code {code}) : {message}"),
            Erreur::Decodage(m) => write!(f, "réponse illisible : {m}"),
            Erreur::Verification(m) => write!(f, "vérification : {m}"),
            Erreur::Calcul(e) => write!(f, "calcul : {e}"),
            Erreur::Fichier(e) => write!(f, "fichier : {e}"),
            Erreur::Alerte(m) => write!(f, "alerte HTTP : {m}"),
            Erreur::PlageEtroite { noeud, blocs, requetes } => write!(
                f,
                "le nœud {noeud} ne lit les journaux que par {blocs} blocs : il faudrait environ {requetes} requêtes \
                 pour relire l'historique de Morpho. Donnez un nœud qui accepte de plus grandes plages avec \
                 --rpc-journaux <URL>, ou indiquez vos marchés avec --marche <ID>."
            ),
        }
    }
}

impl std::error::Error for Erreur {}

impl From<std::io::Error> for Erreur {
    fn from(e: std::io::Error) -> Self {
        Erreur::Fichier(e)
    }
}

impl From<MathError> for Erreur {
    fn from(e: MathError) -> Self {
        Erreur::Calcul(e)
    }
}

pub type Resultat<T> = Result<T, Erreur>;

#[cfg(test)]
mod tests {
    use super::*;

    /// Messages relevés le 01/12/2026 sur les nœuds publics de Flare.
    #[test]
    fn messages_passagers_ou_non() {
        assert!(message_passager("request timed out"));
        assert!(message_passager("Too Many Requests"));
        assert!(message_passager("header not found"));
        assert!(!message_passager("requested too many blocks from 75836970 to 75837000, maximum is set to 30"));
        assert!(!message_passager("eth_getLogs is limited to a 10,000 range"));
        assert!(!message_passager("execution reverted"));
    }
}
