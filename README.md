<p align="center"><img src="assets/logo/vokal-logo.png" width="128" alt="Logo Vokal"></p>

<h1 align="center">Vokal</h1>
<p align="center">Dictée vocale <b>locale, gratuite et privée</b> pour macOS (Apple Silicon), écrite en Rust.</p>

Maintiens **⌥ droite**, parle, relâche : ta voix est transcrite sur ton Mac par Whisper (large-v3-turbo, accéléré par Metal) et le texte est collé là où se trouve ton curseur, dans n'importe quelle app.

- 🔒 **Privé** — rien n'est envoyé sur Internet. Pas de compte, pas d'API, pas de télémétrie.
- ⚡ **Rapide** — le texte arrive environ 1 s après la fin de la dictée, même après plusieurs minutes de parole.
- 👀 **Aperçu en direct** — une fenêtre flottante montre ce que tu dis pendant que tu parles.
- 📖 **Dictionnaire perso** — noms propres, jargon et corrections automatiques.
- ✨ **Reformulation par IA locale** (option) — enlève les « euh, du coup, en fait » et rend le texte propre, via [Ollama](https://ollama.com), sans rien envoyer sur Internet.
- 🇫🇷 Optimisé pour le français ; anglais, espagnol, allemand, italien ou détection automatique.

## Utilisation

| Geste | Effet |
|---|---|
| Maintenir **⌥ droite** | Dictée tant que la touche est enfoncée, puis collage |
| Appui court sur **⌥ droite** | Démarre la dictée ; un nouvel appui court l'arrête |
| **Échap** pendant la dictée | Annule |
| **⌥ droite + touche** (é, {, …) | Reste un raccourci clavier normal, pas de dictée |

Les réglages s'ouvrent depuis l'icône de la barre des menus › **Réglages…**, ou en relançant Vokal alors qu'il tourne déjà.

## Installation

1. Ouvre `Vokal-1.0.0.dmg` et glisse **Vokal** dans **Applications**.
2. Lance Vokal. Au premier lancement :
   - autorise le **micro** et l'**accessibilité** (Réglages Système › Confidentialité et sécurité) ;
   - le modèle de transcription (≈ 550 Mo) se télécharge une seule fois.
3. Quand le menu de l'icône affiche « Prêt », maintiens ⌥ droite et parle.

> **Sur un autre Mac** : Vokal est signé avec un certificat personnel, pas par Apple. La première fois, fais **clic droit › Ouvrir** sur l'app (ou Réglages Système › Confidentialité et sécurité › « Ouvrir quand même »).

Prérequis : Mac Apple Silicon (M1 ou plus récent), macOS 13 ou plus, ~2 Go de mémoire libre.

## Reformulation par IA locale (optionnel)

```bash
brew install ollama && brew services start ollama
ollama pull qwen3:4b-instruct   # 2,5 Go
```

Puis Réglages › **IA locale** › « Reformuler le texte avec l'IA » (ou depuis le menu de l'icône). Ajoute ~0,5 s par dictée ; si Ollama ne répond pas, le texte est collé sans reformulation.

> Un mode « correction seule » (homophones vert/verre…) a été évalué puis écarté : Whisper les gère déjà en contexte, et un petit modèle ajoutait des fautes. Bancs d'essai : `tools/eval_enhance.py`, `tools/eval_rewrite.py`.

## Fichiers

| Emplacement | Contenu |
|---|---|
| `~/Library/Application Support/Vokal/config.toml` | Réglages |
| `~/Library/Application Support/Vokal/dictionary.toml` | Dictionnaire (modifiable à la main, rechargé automatiquement) |
| `~/Library/Application Support/Vokal/models/` | Modèles Whisper et détecteur de voix |
| `~/Library/Logs/Vokal/vokal.log` | Journal |

## Développement

Prérequis : Xcode, [Homebrew](https://brew.sh), puis `brew install rustup cmake && rustup default stable`.

```bash
./packaging/setup-signing.sh        # une seule fois : certificat « Vokal Dev »
./packaging/build-app.sh            # → dist/Vokal.app
./packaging/build-app.sh --install  # → /Applications/Vokal.app
./packaging/build-dmg.sh            # → dist/Vokal-<version>.dmg
cargo test                          # tests
```

La signature avec un certificat fixe permet à macOS de conserver les autorisations (micro, accessibilité) d'un build à l'autre.

### Tester le moteur sans l'interface

```bash
cargo run --release --bin vokal-cli -- 8                       # parle 8 s
cargo run --release --bin vokal-cli -- 8 --vocab "Relansy"     # avec vocabulaire
cargo run --release --bin vokal-cli -- --file audio.wav        # transcrit un fichier
cargo run --release --bin vokal-cli -- --file audio.wav --live # rejoue en temps réel (aperçu + découpage)
```

### Architecture

| Module | Rôle |
|---|---|
| `hotkey.rs` | Écoute globale du clavier (CGEventTap) : ⌥ droite, Échap, combinaisons |
| `app.rs` | Machine à états : maintenir / basculer → enregistrement → transcription → collage |
| `audio.rs` | Capture micro (cpal), rééchantillonnage 16 kHz |
| `engine.rs` | Thread de transcription : découpage aux pauses, aperçu, texte final |
| `transcriber.rs` | whisper.cpp + détecteur de voix Silero |
| `postprocess.rs` | Anti-hallucinations, remplacements du dictionnaire |
| `paste.rs` | Presse-papiers + ⌘V, restauration du presse-papiers d'origine |
| `overlay.rs` | Fenêtre flottante (NSPanel non activant) |
| `settings.rs` + `ui/settings.html` | Fenêtre de réglages (WebKit) |
| `config.rs`, `dictionary.rs`, `models.rs`, `autostart.rs`, `permissions.rs` | Réglages, dictionnaire, modèles, démarrage, autorisations |

Le logo se régénère avec `python3 assets/logo/generate.py` puis `./packaging/make-icon.sh assets/logo/b-onde-v-nuit.svg`.
