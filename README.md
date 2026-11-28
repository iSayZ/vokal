# Vokal

Dictée vocale **locale, gratuite et privée** pour macOS (Apple Silicon), écrite en Rust.

Maintiens **⌥ droite**, parle, relâche : le texte est transcrit sur ta machine (Whisper large-v3-turbo, accéléré par Metal) puis collé là où se trouve ton curseur.

- 🔒 Rien n'est envoyé sur Internet. Pas de compte, pas d'API.
- 🇫🇷 Optimisé pour le français, avec d'autres langues disponibles.
- 📖 Dictionnaire perso pour les noms propres et le jargon.

> 🚧 En cours de développement : voir [docs/PLAN.md](docs/PLAN.md).

## Compiler et lancer

Prérequis : Xcode, [Homebrew](https://brew.sh), puis `brew install rustup cmake && rustup default stable`.

```bash
./packaging/setup-signing.sh      # une seule fois : certificat « Vokal Dev »
./packaging/build-app.sh          # → dist/Vokal.app
./packaging/build-app.sh --install  # → /Applications/Vokal.app
```

La signature avec un certificat fixe permet à macOS de garder les autorisations (micro, accessibilité) d'un build à l'autre.

## Tester le moteur en ligne de commande

```bash
cargo run --release --bin vokal-cli -- 5                 # parle 5 s, affiche le texte
cargo run --release --bin vokal-cli -- 8 --vocab "Relansy,Supabase"
cargo run --release --bin vokal-cli -- --file audio.wav  # transcrit un fichier
```
Le premier lancement télécharge le modèle (≈ 550 Mo) dans `~/Library/Application Support/Vokal/models/`.
