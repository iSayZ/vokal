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

Prérequis : Mac Apple Silicon (M1 ou plus récent), macOS 13 ou plus, ~2 Go de mémoire libre.

Vokal n'est pas (encore) distribué en application prête à l'emploi : il se compile depuis les sources, en quelques minutes.

1. Installe les outils : [Xcode](https://apps.apple.com/app/xcode/id497799835) (ou `xcode-select --install`), [Homebrew](https://brew.sh), puis :
   ```bash
   brew install rustup cmake && rustup default stable
   ```
2. Récupère le code et installe l'app :
   ```bash
   git clone https://github.com/iSayZ/vokal.git && cd vokal
   ./packaging/setup-signing.sh        # une seule fois : crée un certificat local
   ./packaging/build-app.sh --install  # compile et copie Vokal dans /Applications
   ```
   Le certificat local permet à macOS de conserver les autorisations (micro, accessibilité) quand tu mets Vokal à jour.
3. Lance **Vokal** depuis Applications : un **assistant de bienvenue** guide les autorisations, le choix de la touche et un premier essai. Le modèle de transcription (≈ 550 Mo) se télécharge pendant ce temps, une seule fois.
4. C'est prêt : maintiens ⌥ droite et parle. (L'assistant se relance depuis Réglages › À propos.)

**Mettre à jour** : `git pull && ./packaging/build-app.sh --install`.

## Reformulation par IA locale (optionnel)

Tout se fait depuis Réglages › **IA locale**, sans Terminal :
1. **Télécharger Ollama** (gratuit), l'installer et le lancer une fois ;
2. **Télécharger le modèle d'IA** (qwen3:4b-instruct, 2,5 Go) depuis Vokal, avec barre de progression ;
3. activer « Reformuler le texte avec l'IA » (ou depuis le menu de l'icône).

La section **Modèles conseillés** propose les modèles testés sur la reformulation en français : **Qwen3 4B Instruct** (recommandé, 2,5 Go, ~0,5 s) et **Qwen3 8B** (plus soigné, 5,2 Go, ~1 s, Mac 16 Go). Téléchargement, choix et suppression se font en un clic. Cocher « Reformuler » dans le menu de l'icône sans IA installée ouvre directement cet onglet.

(Équivalent en ligne de commande : `brew install ollama && brew services start ollama && ollama pull qwen3:4b-instruct`.) Ajoute ~0,5 s par dictée ; si Ollama ne répond pas, le texte est collé sans reformulation.

## Fichiers

| Emplacement | Contenu |
|---|---|
| `~/Library/Application Support/Vokal/config.toml` | Réglages |
| `~/Library/Application Support/Vokal/dictionary.toml` | Dictionnaire (modifiable à la main, rechargé automatiquement) |
| `~/Library/Application Support/Vokal/history.json` | Historique (seulement s'il est activé) |
| `~/Library/Application Support/Vokal/models/` | Modèles Whisper et détecteur de voix |
| `~/Library/Logs/Vokal/vokal.log` | Journal |

## Désinstaller

Quitte Vokal depuis l'icône de la barre des menus, supprime `/Applications/Vokal.app`, puis le dossier `~/Library/Application Support/Vokal` (réglages et modèles) si tu veux tout effacer.

## Licence

[MIT](LICENSE). Les icônes de l'interface viennent de [Lucide](https://lucide.dev) (licence ISC) ; la transcription repose sur [whisper.cpp](https://github.com/ggerganov/whisper.cpp).
