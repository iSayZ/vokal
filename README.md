<p align="center"><img src="assets/logo/vokal-logo.png" width="128" alt="Logo Vokal"></p>

<h1 align="center">Vokal</h1>
<p align="center">Dictée vocale <b>locale, gratuite et privée</b> pour macOS (Apple Silicon), écrite en Rust.</p>

Maintiens **⌥ droite** (ou la touche de ton choix), parle, relâche : ta voix est transcrite sur ton Mac par Whisper (large-v3-turbo, accéléré par Metal) et le texte est collé là où se trouve ton curseur, dans n'importe quelle app.

- 🔒 **Privé** — rien n'est envoyé sur Internet. Pas de compte, pas d'API, pas de télémétrie.
- ⚡ **Rapide** — le texte arrive environ 1 s après la fin de la dictée, même après plusieurs minutes de parole.
- 👀 **Aperçu en direct** — une fenêtre flottante montre ce que tu dis pendant que tu parles.
- 📖 **Dictionnaire perso** — noms propres, jargon et corrections automatiques.
- 🎙️ **Micro et touche au choix** — ⌥ droite, ⌥ gauche, ⌘ droite, ⌃ droite, ⇧ droite ou fn.
- 🪶 **Léger au repos** — le modèle est libéré de la mémoire après 15 min sans dictée (réglable) et se recharge pendant que tu parles.
- 🕘 **Historique** (option, désactivé par défaut) — les N dernières dictées, pour les recopier.
- ✨ **Reformulation par IA locale** (option) — enlève les « euh, du coup, en fait » et rend le texte propre, via [Ollama](https://ollama.com), sans rien envoyer sur Internet.
- 🇫🇷 Optimisé pour le français ; anglais, espagnol, allemand, italien ou détection automatique.

## Utilisation

| Geste | Effet |
|---|---|
| Maintenir **⌥ droite** ¹ | Dictée tant que la touche est enfoncée, puis collage |
| Appui court sur **⌥ droite** | Démarre la dictée ; un nouvel appui court l'arrête |
| **Échap** pendant la dictée | Annule |
| **⌥ droite + touche** (é, {, …) | Reste un raccourci clavier normal, pas de dictée |

¹ Touche modifiable dans Réglages › Général › Raccourci.

Pour écrire dans l'app au premier plan, Vokal place le texte dans le presse-papiers, simule ⌘V, puis **remet ton presse-papiers d'origine** 0,4 s plus tard (le texte dicté est marqué « éphémère » pour que les gestionnaires de presse-papiers l'ignorent).

Les réglages s'ouvrent depuis l'icône de la barre des menus › **Réglages…**, ou en relançant Vokal alors qu'il tourne déjà.

## Installation

1. Ouvre `Vokal-<version>.dmg` et glisse **Vokal** dans **Applications**.
2. Lance Vokal : un **assistant de bienvenue** guide les autorisations (micro, accessibilité), le choix de la touche et un premier essai. Le modèle de transcription (≈ 550 Mo) se télécharge pendant ce temps, une seule fois.
3. C'est prêt : maintiens ⌥ droite et parle. (L'assistant se relance depuis Réglages › À propos.)

> **Sur un autre Mac** : un DMG produit avec un certificat *Developer ID* est notarisé par Apple et s'ouvre sans alerte (voir « Distribuer »). Signé avec le certificat local « Vokal Dev », il faut passer par Réglages Système › Confidentialité et sécurité › « Ouvrir quand même ».

Prérequis : Mac Apple Silicon (M1 ou plus récent), macOS 13 ou plus, ~2 Go de mémoire libre.

## Reformulation par IA locale (optionnel)

Tout se fait depuis Réglages › **IA locale**, sans Terminal :
1. **Télécharger Ollama** (gratuit), l'installer et le lancer une fois ;
2. **Télécharger le modèle d'IA** (qwen3:4b-instruct, 2,5 Go) depuis Vokal, avec barre de progression ;
3. activer « Reformuler le texte avec l'IA » (ou depuis le menu de l'icône).

La section **Modèles conseillés** propose les modèles testés sur la reformulation en français (`tools/eval_rewrite.py`) : **Qwen3 4B Instruct** (recommandé, 2,5 Go, ~0,5 s) et **Qwen3 8B** (plus soigné, 5,2 Go, ~1 s, Mac 16 Go). Téléchargement, choix et suppression se font en un clic. Llama 3.2 3B, Mistral 7B et Gemma 3 4B ont été écartés (commentaires ajoutés, fautes, sens modifié). Cocher « Reformuler » dans le menu de l'icône sans IA installée ouvre directement cet onglet.

(Équivalent en ligne de commande : `brew install ollama && brew services start ollama && ollama pull qwen3:4b-instruct`.) Ajoute ~0,5 s par dictée ; si Ollama ne répond pas, le texte est collé sans reformulation.

> Un mode « correction seule » (homophones vert/verre…) a été évalué puis écarté : Whisper les gère déjà en contexte, et un petit modèle ajoutait des fautes. Bancs d'essai : `tools/eval_enhance.py`, `tools/eval_rewrite.py`.

## Fichiers

| Emplacement | Contenu |
|---|---|
| `~/Library/Application Support/Vokal/config.toml` | Réglages |
| `~/Library/Application Support/Vokal/dictionary.toml` | Dictionnaire (modifiable à la main, rechargé automatiquement) |
| `~/Library/Application Support/Vokal/history.json` | Historique (seulement s'il est activé) |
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

### Distribuer

Avec un compte Apple Developer : crée un certificat **Developer ID Application** (Xcode › Réglages › Comptes › Gérer les certificats), puis une fois :

```bash
xcrun notarytool store-credentials vokal-notary --apple-id <Apple ID> --team-id <TEAMID> --password <mot de passe pour app>
./packaging/build-dmg.sh   # signe avec Developer ID, notarise et agrafe le ticket Apple
```

Le mot de passe pour app se crée sur [account.apple.com](https://account.apple.com) › Connexion et sécurité. Les icônes de l'interface viennent de [Lucide](https://lucide.dev) (licence ISC).

La signature avec un certificat fixe permet à macOS de conserver les autorisations (micro, accessibilité) d'un build à l'autre.

### Tester le moteur sans l'interface

```bash
cargo run --release --bin vokal-cli -- 8                       # parle 8 s
cargo run --release --bin vokal-cli -- 8 --vocab "Relansy"     # avec vocabulaire
cargo run --release --bin vokal-cli -- --file audio.wav        # transcrit un fichier
cargo run --release --bin vokal-cli -- --file audio.wav --live # rejoue en temps réel (aperçu + découpage)
cargo run --release --bin vokal-cli -- --file audio.wav --live --idle 3  # + veille du modèle puis rechargement
cargo run --release --bin vokal-cli -- --mics                  # liste les micros
```

### Architecture

| Module | Rôle |
|---|---|
| `hotkey.rs` | Écoute globale du clavier (CGEventTap) : touche de dictée, Échap, combinaisons |
| `app.rs` | Machine à états : maintenir / basculer → enregistrement → transcription → collage |
| `audio.rs` | Capture micro (cpal), rééchantillonnage 16 kHz |
| `engine.rs` | Thread de transcription : découpage aux pauses, aperçu, texte final, veille du modèle |
| `transcriber.rs` | whisper.cpp + détecteur de voix Silero |
| `postprocess.rs` | Anti-hallucinations, remplacements du dictionnaire |
| `paste.rs` | Presse-papiers + ⌘V, restauration du presse-papiers d'origine |
| `overlay.rs` | Fenêtre flottante (NSPanel non activant) |
| `settings.rs` + `ui/settings.html` | Fenêtre de réglages (WebKit) |
| `history.rs` | Historique optionnel des dernières dictées |
| `config.rs`, `dictionary.rs`, `models.rs`, `autostart.rs`, `permissions.rs` | Réglages, dictionnaire, modèles, démarrage, autorisations |

Le logo se régénère avec `python3 assets/logo/generate.py` puis `./packaging/make-icon.sh assets/logo/b-onde-v-nuit.svg`.
