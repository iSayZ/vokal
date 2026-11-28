use vokal::postprocess::{Replacement, clean};

fn r(pairs: &[(&str, &str)]) -> Vec<Replacement> {
    pairs
        .iter()
        .filter_map(|(a, b)| Replacement::new(a, b))
        .collect()
}

#[test]
fn trims_and_capitalizes() {
    assert_eq!(clean("  bonjour   à tous.  ", &[]), "Bonjour à tous.");
}

#[test]
fn removes_amara_hallucination() {
    let raw = " Le rendez-vous est demain. Sous-titres réalisés par la communauté d'Amara.org";
    assert_eq!(clean(raw, &[]), "Le rendez-vous est demain.");
}

#[test]
fn drops_whole_hallucinations() {
    assert_eq!(clean(" Merci.", &[]), "");
    assert_eq!(clean("Merci d'avoir regardé cette vidéo !", &[]), "");
    assert_eq!(clean("Merci d’avoir regardé.", &[]), "");
    // … mais garde « merci » dans une vraie phrase.
    assert_eq!(clean("merci pour ton aide", &[]), "Merci pour ton aide");
}

#[test]
fn removes_annotations() {
    assert_eq!(clean("[Musique] Bonjour (rires) ♪", &[]), "Bonjour");
}

#[test]
fn applies_replacements_on_whole_words() {
    let reps = r(&[("relancie", "Relansy"), ("point com", ".com")]);
    assert_eq!(
        clean("je travaille sur Relancie, voir relansy point com", &reps),
        "Je travaille sur Relansy, voir relansy .com"
    );
    // Pas de remplacement à l'intérieur d'un mot.
    assert_eq!(clean("relanciers", &reps), "Relanciers");
}

#[test]
fn replacement_dollar_is_literal() {
    let reps = r(&[("dollars", "$")]);
    assert_eq!(clean("dix dollars", &reps), "Dix $");
}
