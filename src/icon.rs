//! Icônes de la barre des menus, dessinées en code (icônes « template » :
//! noir + alpha, macOS les adapte automatiquement au mode clair/sombre).

use tray_icon::Icon;

const SIZE: u32 = 44; // 22 pt @2x

/// Distance signée à un segment [a, b] moins un rayon (forme « capsule »).
fn capsule(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32, r: f32) -> f32 {
    let (pax, pay) = (px - ax, py - ay);
    let (bax, bay) = (bx - ax, by - ay);
    let h = ((pax * bax + pay * bay) / (bax * bax + bay * bay)).clamp(0.0, 1.0);
    let (dx, dy) = (pax - bax * h, pay - bay * h);
    (dx * dx + dy * dy).sqrt() - r
}

/// Microphone : capsule pleine + arc en U + pied.
fn mic_sdf(x: f32, y: f32) -> f32 {
    let c = SIZE as f32 / 2.0;
    // Corps du micro.
    let body = capsule(x, y, c, 11.0, c, 21.0, 6.5);
    // Arc en U (anneau, moitié basse uniquement).
    let (dx, dy) = (x - c, y - 19.0);
    let ring = ((dx * dx + dy * dy).sqrt() - 11.5).abs() - 1.6;
    let ring = if y < 19.0 { f32::MAX } else { ring };
    // Extrémités arrondies de l'arc.
    let tips = capsule(x, y, c - 11.5, 17.0, c - 11.5, 19.0, 1.6).min(capsule(
        x,
        y,
        c + 11.5,
        17.0,
        c + 11.5,
        19.0,
        1.6,
    ));
    // Pied + base.
    let stem = capsule(x, y, c, 31.0, c, 36.0, 1.6);
    let base = capsule(x, y, c - 6.0, 37.0, c + 6.0, 37.0, 1.6);
    body.min(ring).min(tips).min(stem).min(base)
}

fn render(sdf: impl Fn(f32, f32) -> f32, rgb: [u8; 3], alpha: f32) -> Icon {
    let mut rgba = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let d = sdf(x as f32 + 0.5, y as f32 + 0.5);
            let a = (0.5 - d).clamp(0.0, 1.0) * alpha; // anticrénelage sur 1 px
            rgba.extend_from_slice(&[rgb[0], rgb[1], rgb[2], (a * 255.0) as u8]);
        }
    }
    Icon::from_rgba(rgba, SIZE, SIZE).expect("icône valide")
}

/// Au repos : icône « template » (noir, adaptée au thème par macOS).
pub fn idle() -> Icon {
    render(mic_sdf, [0, 0, 0], 1.0)
}

/// Enregistrement : micro rouge (non template).
pub fn recording() -> Icon {
    render(mic_sdf, [255, 59, 48], 1.0)
}

/// Transcription / chargement : micro estompé (template).
pub fn busy() -> Icon {
    render(mic_sdf, [0, 0, 0], 0.4)
}
