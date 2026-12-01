# Contribuer / Contributing

Idées, rapports de bugs et propositions sont les bienvenus, en français ou en anglais : ouvrez une *issue*.

Avant une demande de fusion (*pull request*) :

- `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` et `cargo test` doivent passer (le contrôle
  automatique les relance à chaque envoi) ;
- l'atelier reste en **lecture seule** : aucune clé, aucune signature, aucune transaction ;
- toute nouvelle adresse de contrat est vérifiée sur la chaîne, avec sa source et sa date (voir « Adresses vérifiées »
  dans le README).

*(English)* Ideas, bug reports and pull requests are welcome, in French or English. Please keep the workshop
read-only, make sure fmt, clippy and tests pass, and document any new contract address with its source and the date it
was checked on-chain.
