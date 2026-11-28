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

/// Onde en V (comme le logo) : 9 barres arrondies dont les centres dessinent un V.
fn v_wave_sdf(x: f32, y: f32) -> f32 {
    // Mêmes proportions que assets/logo/generate.py, ramenées à 44 px.
    const HEIGHTS: [f32; 9] = [
        120.0, 190.0, 150.0, 230.0, 160.0, 230.0, 150.0, 190.0, 120.0,
    ];
    let scale = 30.0 / 460.0; // largeur de l'onde : 460 → 30 px
    let (left, right) = (7.0, 37.0);
    let (top, bottom) = (14.0, 34.0);
    let c = SIZE as f32 / 2.0;
    let r = 1.45; // demi-largeur des barres
    let step = (right - left) / 8.0;
    (0..9)
        .map(|i| {
            let bx = left + i as f32 * step;
            let t = 1.0 - (bx - c).abs() / (c - left);
            let cy = top + (bottom - top) * t;
            let half = (HEIGHTS[i] * scale / 2.0 - r).max(0.0);
            capsule(x, y, bx, cy - half, bx, cy + half, r)
        })
        .fold(f32::MAX, f32::min)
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
    render(v_wave_sdf, [0, 0, 0], 1.0)
}

/// Enregistrement : onde rouge (non template).
pub fn recording() -> Icon {
    render(v_wave_sdf, [255, 59, 48], 1.0)
}

/// Transcription / chargement : onde estompée (template).
pub fn busy() -> Icon {
    render(v_wave_sdf, [0, 0, 0], 0.4)
}
