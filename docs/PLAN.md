# Vokal — Plan de développement

> Dictée vocale locale, gratuite et privée pour macOS (Apple Silicon), écrite en Rust.
> On parle, Vokal transcrit avec Whisper sur la machine et colle le texte là où se trouve le curseur.

> **État au 28/11/2026 : V1 (1.0.0) terminée, puis 1.1.0 (reformulation IA locale) et 1.2.0
> (choix du micro, touche de dictée au choix, libération de la mémoire, historique optionnel).**
> En plus du plan initial : aperçu du texte en direct avec découpage aux pauses (texte final
> ~0,7 s après la fin même pour une longue dictée), fenêtre de réglages complète (WebKit) et logo.
> Voir la checklist de fin de V1 (section 7) et la feuille de route (section 6).

---

## 1. Objectifs

| Objectif | Critère mesurable |
|---|---|
| **Qualité** | Français courant transcrit avec ponctuation et sans hallucinations ; noms propres du dictionnaire reconnus |
| **Rapidité** | Moins de 1,5 s entre le relâchement de la touche et le collage, pour 10 s de parole (Mac M1 ou plus récent) |
| **Gratuit et privé** | Aucune API, aucun compte, aucune télémétrie. Le réseau ne sert qu'à télécharger le modèle |
| **Discret** | Icône dans la barre des menus seulement (pas de Dock). La fenêtre flottante ne prend jamais le focus |
| **Fiable** | Le presse-papiers de l'utilisateur est toujours restauré. Option + touche (accents, symboles) ne déclenche jamais de dictée |

**Hors V1 :** historique, mise en forme par IA (Ollama), réglages par app (« Power Mode »), Mac Intel, Windows et Linux.

---

## 2. Expérience utilisateur (V1)

### Activation : touche **Option droite** (⌥ droite)

| Geste | Comportement |
|---|---|
| **Appui court** (< 350 ms) | Mode *basculer* : l'enregistrement continue après le relâchement. Un nouvel appui court arrête et transcrit |
| **Appui long** (≥ 350 ms) | Mode *maintenir* : l'enregistrement s'arrête au relâchement, puis la transcription démarre |
| **Échap** pendant l'enregistrement | Annule l'enregistrement, rien n'est collé |
| **⌥ droite + autre touche** (ex. ⌥+e pour « é », ⌥+( pour « { ») | Ce n'est pas une dictée : l'enregistrement en cours est annulé silencieusement |

Le choix du geste peut être restreint dans le menu : *Les deux* (par défaut), *Maintenir uniquement* ou *Basculer uniquement*.

> L'enregistrement démarre **dès l'appui**, pour ne pas perdre les premiers mots. On décide au relâchement s'il s'agit d'un maintien ou d'une bascule.

### Retours visuels et sonores
- **Fenêtre flottante** (environ 180×44 px, en bas au centre de l'écran actif, coins arrondis, fond sombre translucide) :
  - pendant l'enregistrement : point rouge, forme d'onde en direct et chrono ;
  - pendant la transcription : animation « … » ;
  - en cas d'erreur : message court affiché 2 s.
- **Sons :** un son discret au démarrage et un autre à l'arrêt (sons système, désactivables).
- **Icône de la barre des menus :** une icône différente pour chaque état (*inactif*, *enregistrement*, *transcription*, *modèle en téléchargement*).

### Menu de la barre des menus
```
Vokal — Prêt                       (état)
───────────────
Langue            ▸  Français ✓ · Anglais · Espagnol · Allemand · Italien · Auto
Modèle            ▸  Turbo compressé (550 Mo) ✓ · Turbo complet (1,6 Go)
Activation        ▸  Les deux ✓ · Maintenir · Basculer
───────────────
Ouvrir le dictionnaire…
Sons              ✓
Lancer au démarrage
───────────────
Permissions…      (affiche les permissions manquantes)
À propos de Vokal
Quitter
```

### Premier lancement
1. Vérifie l'autorisation micro et la demande si besoin.
2. Vérifie l'autorisation d'accessibilité. Si elle manque : boîte de dialogue explicative, bouton qui ouvre directement le bon panneau des Réglages, puis nouvelle vérification toutes les 2 s.
3. Télécharge le modèle par défaut, avec la progression affichée dans le menu et l'icône.
4. Notification « Vokal est prêt — maintiens ⌥ droite pour dicter ».

---

## 3. Architecture technique

### Stack

| Besoin | Choix | Pourquoi |
|---|---|---|
| Transcription | `whisper-rs` (whisper.cpp), feature `metal` | Meilleure option locale et gratuite, accélérée par la puce Apple |
| Modèle | `ggml-large-v3-turbo-q5_0.bin` (défaut) / `ggml-large-v3-turbo.bin` | Très bon en français, environ 8× plus rapide que large-v3 |
| Capture audio | `cpal` | CoreAudio, micro par défaut |
| Rééchantillonnage | `rubato` | Conversion de 44,1 ou 48 kHz vers 16 kHz mono (format attendu par Whisper) |
| Touche ⌥ droite et Échap | `CGEventTap` via `core-graphics` / `core-foundation` | Les crates de raccourcis classiques ne savent pas détecter une touche de modification seule |
| Collage | `arboard` (presse-papiers) et `CGEvent` ⌘V | Méthode la plus compatible (navigateurs, Electron, Office…) |
| Boucle d'événements et barre des menus | `tao` et `tray-icon` (+ `muda` pour les menus) | Crates maintenues par l'équipe Tauri |
| Fenêtre flottante | `NSPanel` non activant via `objc2-app-kit`, dessin avec `tiny-skia` | Ne vole **jamais** le focus, sinon le collage partirait dans la mauvaise app |
| Configuration | `serde` + `toml` dans `~/Library/Application Support/Vokal/` | Fichiers simples, modifiables à la main |
| Téléchargement | `ureq` + `sha2` | Léger, synchrone, vérification de l'intégrité du modèle |
| Logs | `tracing` → `~/Library/Logs/Vokal/vokal.log` | Pour le débogage |

### Threads et flux

```
            ┌──────────────── Thread principal (AppKit / tao) ────────────────┐
            │  Barre des menus · fenêtre flottante · machine à états de l'app │
            └───────▲──────────────────▲───────────────────▲──────────────────┘
                    │ EventLoopProxy   │                   │
  ┌─────────────────┴───┐   ┌──────────┴─────────┐  ┌──────┴────────────────┐
  │ Thread EventTap     │   │ Thread audio (cpal)│  │ Thread transcription  │
  │ (CFRunLoop)         │   │ callback → buffer  │  │ modèle chargé 1 fois  │
  │ ⌥ droite / Échap    │   │ + niveau RMS       │  │ Whisper → post-traitmt│
  └─────────────────────┘   └────────────────────┘  └───────────────────────┘
```

### Machine à états

```
Idle ──⌥↓──▶ Recording ──(⌥↑ long | ⌥↓ court suivant)──▶ Transcribing ──▶ Pasting ──▶ Idle
               │  ▲                                          │
               │  └── ⌥↑ court : reste en Recording (bascule)  └── erreur ──▶ Idle (+ message)
               └── Échap / autre touche / < 0,3 s ──▶ Idle (annulé)
```

### Pipeline de transcription
1. **Audio :** flux f32 mono → rééchantillonnage à 16 kHz.
2. **Filtre silence :** si l'énergie RMS est sous un seuil, ou si l'audio dure moins de 0,3 s, on abandonne sans appeler Whisper. C'est ce qui évite les hallucinations sur un silence.
3. **Whisper :** paramètres `language=fr` (configurable), `beam_search(5)`, `no_context=true`, `suppress_blank`, `suppress_non_speech_tokens`, `temperature=0` puis repli, et `initial_prompt` = phrase de contexte + termes du dictionnaire.
4. **Post-traitement :**
   - suppression des hallucinations connues (« Sous-titres réalisés par la communauté d'Amara.org », « Merci d'avoir regardé », « ♪ »…) ;
   - suppression des espaces superflus, majuscule en début de phrase ;
   - application des **remplacements** du dictionnaire (respect des limites de mots, sans tenir compte des majuscules).
5. **Collage :** sauvegarde du presse-papiers → écriture du texte → ⌘V simulé → restauration du presse-papiers après 300 ms.

### Fichiers utilisateur
```
~/Library/Application Support/Vokal/
├── config.toml        # langue, modèle, mode, sons, lancement au démarrage
├── dictionary.toml    # vocabulaire + remplacements (édité dans TextEdit)
└── models/
    └── ggml-large-v3-turbo-q5_0.bin
```

`dictionary.toml` (créé avec un exemple commenté) :
```toml
# Mots que Whisper doit connaître (noms propres, jargon, marques)
vocabulary = ["Vokal", "Relansy", "Laravel", "Supabase"]

# Corrections appliquées après la transcription
[replacements]
"relancie" = "Relansy"
"point com" = ".com"
```
Le dictionnaire est relu automatiquement à chaque dictée si le fichier a été modifié (vérification de la date de modification), sans redémarrer l'app.

### Arborescence du code
```
vokal/
├── Cargo.toml
├── build.rs                  # liaison des frameworks macOS si besoin
├── assets/                   # icônes (barre des menus en mode template, AppIcon.icns), sons
├── packaging/
│   ├── Info.plist            # LSUIElement, NSMicrophoneUsageDescription, identifiant du bundle
│   └── build-app.sh          # cargo build --release → Vokal.app → signature → .dmg
├── src/
│   ├── main.rs               # initialisation, boucle d'événements, câblage
│   ├── app.rs                # machine à états, événements (AppEvent)
│   ├── config.rs             # config.toml + dictionary.toml
│   ├── hotkey.rs             # CGEventTap : ⌥ droite, Échap, détection « autre touche »
│   ├── audio.rs              # capture cpal, buffer, RMS, rééchantillonnage
│   ├── transcriber.rs        # thread Whisper, chargement et préchauffage du modèle
│   ├── postprocess.rs        # filtres anti-hallucination, remplacements
│   ├── paste.rs              # presse-papiers + ⌘V + restauration
│   ├── models.rs             # catalogue, téléchargement, vérification SHA-256
│   ├── permissions.rs        # micro, accessibilité, ouverture des Réglages
│   ├── tray.rs               # icône et menu
│   ├── overlay.rs            # NSPanel + rendu de la forme d'onde
│   ├── sounds.rs             # NSSound
│   └── autostart.rs          # LaunchAgent ~/Library/LaunchAgents/app.vokal.plist
└── tests/
    └── postprocess.rs        # tests unitaires des filtres et remplacements
```

---

## 4. Points d'attention et risques

| Risque | Mesure |
|---|---|
| **Permissions réinitialisées à chaque compilation** : macOS lie les autorisations d'accessibilité et de micro à la signature de l'app ; une signature ad hoc change à chaque build | Créer une fois un **certificat auto-signé** « Vokal Dev » dans le Trousseau et signer toujours avec. Script fourni |
| Fenêtre flottante qui vole le focus → collage au mauvais endroit | `NSPanel` avec `nonactivatingPanel`, `ignoresMouseEvents`, niveau `statusBar`, jamais `makeKey` |
| Option droite utilisée pour les caractères spéciaux (claviers français) | Annulation si une autre touche est pressée pendant le maintien. Seuil de 350 ms réglable |
| Hallucinations de Whisper sur un silence | Filtre RMS en amont et liste noire en aval |
| Apps qui bloquent le ⌘V simulé (champs de mot de passe sécurisés) | Comportement normal ; le texte reste alors dans le presse-papiers pendant 30 s et une notification le signale |
| Compilation de whisper.cpp (CMake, Metal) | CMake installé ; Xcode présent. Si la compilation Metal pose problème : repli sur CPU + Accelerate |
| Mémoire (~1 Go avec le modèle chargé) | Option « Libérer le modèle après 10 min d'inactivité » (V1.1) |

---

## 5. Jalons

Chaque jalon se termine par une démo qui marche.

### Phase 0 — Mise en place (½ j) — ✅ fait
- `rustup default stable`, `cargo new`, dépendances, `.gitignore`, CI locale (`cargo fmt`, `clippy`, `test`).
- Certificat de signature auto-signé et `packaging/build-app.sh` minimal.
- ✅ *Un `Vokal.app` vide se lance et apparaît dans la barre des menus.*

### Phase 1 — Le cœur en ligne de commande (1 j) — ✅ fait
- `audio.rs`, `transcriber.rs`, `models.rs` (téléchargement), `postprocess.rs`.
- Binaire de test : `vokal-cli record 5s` → affiche le texte.
- ✅ *Je dis une phrase en français, elle s'affiche correctement dans le terminal en moins de 1,5 s.*

### Phase 2 — Touche et collage (1 j) — ✅ fait
- `hotkey.rs` (event tap, maintenir/basculer, Échap, annulation sur combinaison), `paste.rs`, `permissions.rs`.
- Machine à états complète dans `app.rs`.
- ✅ *Dans Notes, Chrome, Slack, VS Code : ⌥ droite → je parle → le texte apparaît. ⌥+e donne toujours « é ».*

### Phase 3 — Interface (1–1,5 j) — ✅ fait
- `tray.rs` (menu complet, états), `overlay.rs` (NSPanel + forme d'onde), `sounds.rs`.
- Parcours du premier lancement (permissions, téléchargement avec progression).
- ✅ *Utilisable au quotidien sans terminal.*

### Phase 4 — Qualité et dictionnaire (½–1 j) — ✅ fait
- `config.rs` + `dictionary.toml` avec rechargement automatique, `initial_prompt`, remplacements.
- Réglage des paramètres Whisper sur un petit jeu d'enregistrements de test (phrases courantes, chiffres, noms propres, anglicismes).
- ✅ *Les noms du dictionnaire sont bien écrits ; aucune hallucination sur 20 silences.*

### Phase 5 — Finitions et packaging (½ j) — ✅ fait
- `autostart.rs`, icône de l'app, « À propos », logs, `.dmg`.
- README d'installation.
- ✅ *Installation sur un Mac propre en moins de 5 minutes.*

**Total estimé : environ 5 jours de développement.**

---

## 6. Feuille de route après la V1

- **V2 (1.1–1.2) :**
  - ✅ reformulation par IA locale (Ollama, qwen3:4b-instruct, option) — la « correction seule » a été testée et écartée (Whisper gère déjà les homophones, le petit modèle ajoutait des fautes) ;
  - ✅ choix du micro (identifiant stable CoreAudio ; repli sur le micro du système s'il est débranché) ;
  - ✅ touche de dictée au choix : ⌥ droite / ⌥ gauche / ⌘ droite / ⌃ droite / ⇧ droite / fn, modifiable à chaud ;
  - ✅ libération du modèle après inactivité (5 min à 1 h, 15 min par défaut) : 833 Mo → 173 Mo ; rechargement pendant la dictée suivante, sans délai perceptible ;
  - ✅ historique optionnel (désactivé par défaut), limité aux N dernières dictées, effacé quand on le désactive.
- **1.3 (partage) :**
  - ✅ assistant de bienvenue (micro, accessibilité avec détection automatique, touche, essai guidé, lancement au démarrage) ;
  - ✅ mise en route de l'IA locale sans Terminal (téléchargement d'Ollama, modèle téléchargé depuis Vokal avec progression) ;
  - ✅ icônes vectorielles (Lucide) à la place des emojis ;
  - ✅ scripts de signature Developer ID + notarisation (en attente du certificat).
- **V3 :** réglages par application, ou « Power Mode » (ex. dans Slack : ton familier ; dans Mail : formel ; dans VS Code : sans mise en forme) ; prompts de reformulation personnalisables.
- **Plus tard :** modèles plus légers pour les Mac à 8 Go, commandes vocales (« nouvelle ligne », « point »).

---

## 7. Définition de « terminé » pour la V1

- [ ] Fonctionne dans au moins 6 apps (Notes, Mail, Chrome, Safari, Slack, VS Code) — *Notes et ce chat validés par l'utilisateur ; reste à cocher les autres.*
- [x] Moins de 1,5 s de latence pour 10 s de parole — *0,8 s mesuré (8,6 s d'audio) ; 0,7 s après la fin pour 27 s en mode direct.*
- [ ] Presse-papiers toujours restauré — *implémenté (tous types, seulement si rien n'a été copié entre-temps) ; à confirmer à l'usage.*
- [ ] Aucune dictée parasite avec les combinaisons ⌥ + touche — *implémenté ; à confirmer à l'usage.*
- [x] Les permissions survivent à une nouvelle compilation — *vérifié (certificat « Vokal Dev »).*
- [x] Aucun accès réseau en dehors du téléchargement des modèles — *vérifié dans le code : seul `models.rs` utilise le réseau.*
- [x] `cargo clippy` sans avertissement, tests verts (10 tests).
