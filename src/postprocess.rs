//! Nettoyage du texte produit par Whisper avant collage.

use std::sync::LazyLock;

use regex::Regex;

/// Phrases que Whisper « invente » (souvent sur du silence ou du bruit),
/// apprises sur des sous-titres de vidéos. Retirées où qu'elles apparaissent.
const HALLUCINATIONS: &[&str] = &[
    r"sous-titr(?:es|age)\s+r[ée]alis[ée]s?\s+par\s+(?:la\s+communaut[ée]\s+d'|les\s+membres\s+de\s+)?amara\.org",
    r"sous-titrage\s+(?:st'?\s*501|soci[ée]t[ée]\s+radio-canada|fr\s*\?)",
    r"sous-titres?\s+par\s+\S+",
    r"subtitles\s+by\s+the\s+amara\.org\s+community",
    r"(?:abonnez-vous|n'oubliez\s+pas\s+de\s+vous\s+abonner)[^.!?]*[.!?]?",
];

/// Textes qui, s'ils constituent toute la transcription, sont ignorés.
const WHOLE_HALLUCINATIONS: &[&str] = &[
    "merci",
    "merci beaucoup",
    "merci d'avoir regardé",
    "merci d'avoir regardé cette vidéo",
    "merci de votre attention",
    "thank you",
    "thanks for watching",
    "bye",
    "...",
    "…",
];

static HALLUCINATION_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!("(?i){}", HALLUCINATIONS.join("|"))).expect("regex valide")
});

/// Annotations non verbales : [Musique], (rires), *applaudissements*, ♪…
static ANNOTATION_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\[[^\]]*\]|\((?:rires?|musique|applaudissements|silence|bruit[^)]*)\)|\*[^*]*\*|[♪♫]+",
    )
    .expect("regex valide")
});

static SPACES_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").expect("regex valide"));

/// Remplacement défini par l'utilisateur (dictionnaire).
pub struct Replacement {
    re: Regex,
    to: String,
}

impl Replacement {
    /// `from` est cherché sans tenir compte des majuscules, en mots entiers.
    pub fn new(from: &str, to: &str) -> Option<Self> {
        let from = from.trim();
        if from.is_empty() {
            return None;
        }
        let is_word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
        let start = if is_word(from.chars().next()) {
            r"\b"
        } else {
            ""
        };
        let end = if is_word(from.chars().last()) {
            r"\b"
        } else {
            ""
        };
        let pattern = format!("(?i){start}{}{end}", regex::escape(from));
        Some(Self {
            re: Regex::new(&pattern).ok()?,
            to: to.to_string(),
        })
    }
}

/// Nettoie la transcription brute. Renvoie une chaîne vide s'il ne reste rien d'utile.
pub fn clean(raw: &str, replacements: &[Replacement]) -> String {
    let text = ANNOTATION_RE.replace_all(raw, " ");
    let text = HALLUCINATION_RE.replace_all(&text, " ");
    let mut text = SPACES_RE.replace_all(&text, " ").trim().to_string();

    let normalized = text
        .trim_end_matches(['.', '!', ' '])
        .to_lowercase()
        .replace('’', "'");
    if normalized.is_empty()
        || WHOLE_HALLUCINATIONS
            .iter()
            .any(|h| *h == normalized || h.trim_end_matches('.') == normalized)
    {
        return String::new();
    }

    for r in replacements {
        // `NoExpand` : un « $ » dans le remplacement est pris littéralement.
        text = r.re.replace_all(&text, regex::NoExpand(&r.to)).into_owned();
    }

    capitalize_first(text.trim())
}

fn capitalize_first(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}
