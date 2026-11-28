//! Fenêtre flottante affichée pendant la dictée : point d'état, forme d'onde,
//! chrono et aperçu du texte. C'est un `NSPanel` non activant qui ignore la
//! souris : il ne prend **jamais** le focus, le texte est donc collé dans la
//! bonne application.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSBackingStoreType, NSBox, NSBoxType, NSColor, NSFont,
    NSFontAttributeName, NSFontWeightRegular, NSForegroundColorAttributeName, NSPanel, NSScreen,
    NSStatusWindowLevel, NSTextAlignment, NSTextField, NSTitlePosition, NSView,
    NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_foundation::{
    NSAttributedString, NSDictionary, NSMutableAttributedString, NSPoint, NSRect, NSSize, NSString,
};

const WIDTH: f64 = 460.0;
const ROW: f64 = 44.0;
const PAD: f64 = 16.0;
const BAR_WIDTH: f64 = 3.0;
const BAR_MAX: f64 = 26.0;
/// Caractères d'aperçu affichés au maximum (~4 lignes) : on garde la fin.
const MAX_PREVIEW_CHARS: usize = 260;
const MARGIN_BOTTOM: f64 = 28.0;

/// Ce que la fenêtre doit montrer.
pub enum View<'a> {
    Hidden,
    Recording {
        elapsed: Duration,
        levels: &'a VecDeque<f32>,
        committed: &'a str,
        tentative: &'a str,
    },
    Transcribing {
        committed: &'a str,
        tentative: &'a str,
    },
    Message(&'a str),
}

pub struct Overlay {
    panel: Retained<NSPanel>,
    dot: Retained<NSBox>,
    bars: Vec<Retained<NSBox>>,
    timer: Retained<NSTextField>,
    text: Retained<NSTextField>,
    visible: bool,
    /// Texte affiché (évite de recalculer la mise en page à chaque image).
    shown_text: (String, String),
    height: f64,
    anim_start: Instant,
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))
}

fn rounded_box(mtm: MainThreadMarker, color: &NSColor, radius: f64) -> Retained<NSBox> {
    let b = NSBox::initWithFrame(NSBox::alloc(mtm), rect(0.0, 0.0, 1.0, 1.0));
    b.setBoxType(NSBoxType::Custom);
    b.setTitlePosition(NSTitlePosition::NoTitle);
    b.setBorderWidth(0.0);
    b.setCornerRadius(radius);
    b.setFillColor(color);
    b
}

impl Overlay {
    pub fn new(mtm: MainThreadMarker, bars: usize) -> Self {
        let frame = rect(0.0, 0.0, WIDTH, ROW);
        let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
            NSPanel::alloc(mtm),
            frame,
            NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel,
            NSBackingStoreType::Buffered,
            false,
        );
        unsafe { panel.setReleasedWhenClosed(false) };
        panel.setLevel(NSStatusWindowLevel);
        panel.setOpaque(false);
        panel.setBackgroundColor(Some(&NSColor::clearColor()));
        panel.setHasShadow(true);
        panel.setIgnoresMouseEvents(true);
        panel.setHidesOnDeactivate(false);
        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );

        let content = NSView::initWithFrame(NSView::alloc(mtm), frame);
        panel.setContentView(Some(&content));

        let bg = rounded_box(mtm, &NSColor::colorWithWhite_alpha(0.07, 0.93), 16.0);
        bg.setFrame(frame);
        bg.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        content.addSubview(&bg);

        let dot = rounded_box(mtm, &NSColor::systemRedColor(), 5.0);
        content.addSubview(&dot);

        let bar_color = NSColor::colorWithWhite_alpha(1.0, 0.9);
        let bars: Vec<_> = (0..bars)
            .map(|_| {
                let b = rounded_box(mtm, &bar_color, BAR_WIDTH / 2.0);
                content.addSubview(&b);
                b
            })
            .collect();

        let timer = NSTextField::labelWithString(&NSString::from_str("0:00"), mtm);
        timer.setFont(Some(&NSFont::monospacedDigitSystemFontOfSize_weight(
            13.0,
            unsafe { NSFontWeightRegular },
        )));
        timer.setTextColor(Some(&NSColor::colorWithWhite_alpha(1.0, 0.6)));
        timer.setAlignment(NSTextAlignment::Right);
        content.addSubview(&timer);

        let text = NSTextField::wrappingLabelWithString(&NSString::from_str(""), mtm);
        text.setPreferredMaxLayoutWidth(WIDTH - 2.0 * PAD);
        content.addSubview(&text);

        let mut overlay = Self {
            panel,
            dot,
            bars,
            timer,
            text,
            visible: false,
            shown_text: (String::new(), String::new()),
            height: ROW,
            anim_start: Instant::now(),
        };
        overlay.layout();
        overlay
    }

    pub fn update(&mut self, view: View) {
        match view {
            View::Hidden => {
                if self.visible {
                    self.panel.orderOut(None);
                    self.visible = false;
                }
                return;
            }
            View::Recording {
                elapsed,
                levels,
                committed,
                tentative,
            } => {
                self.dot.setFillColor(&NSColor::systemRedColor());
                self.dot.setHidden(false);
                let secs = elapsed.as_secs();
                self.set_timer(&format!("{}:{:02}", secs / 60, secs % 60));
                self.set_text(committed, tentative);
                let row_y = self.height - ROW;
                let n = self.bars.len();
                for (i, bar) in self.bars.iter().enumerate() {
                    let level = levels.get(levels.len().saturating_sub(n) + i).copied();
                    // Échelle perceptive : la voix normale remplit ~70 % de la hauteur.
                    let v = ((level.unwrap_or(0.0) * 14.0).sqrt()).min(1.0) as f64;
                    self.place_bar(bar, i, row_y, 3.0 + v * (BAR_MAX - 3.0));
                }
            }
            View::Transcribing {
                committed,
                tentative,
            } => {
                self.dot.setFillColor(&NSColor::systemOrangeColor());
                self.set_timer("…");
                self.set_text(committed, tentative);
                // Vague douce qui défile : « je réfléchis ».
                let t = self.anim_start.elapsed().as_secs_f64();
                let row_y = self.height - ROW;
                for (i, bar) in self.bars.iter().enumerate() {
                    let phase = t * 6.0 - i as f64 * 0.35;
                    let h = 3.0 + (phase.sin() * 0.5 + 0.5).powi(3) * 10.0;
                    self.place_bar(bar, i, row_y, h);
                }
            }
            View::Message(msg) => {
                self.dot.setFillColor(&NSColor::systemYellowColor());
                self.set_timer("");
                self.set_text(msg, "");
                let row_y = self.height - ROW;
                for (i, bar) in self.bars.iter().enumerate() {
                    self.place_bar(bar, i, row_y, 3.0);
                }
            }
        }

        if !self.visible {
            self.anim_start = Instant::now();
            self.position();
            self.panel.orderFrontRegardless();
            self.visible = true;
        }
    }

    fn set_timer(&self, s: &str) {
        self.timer.setStringValue(&NSString::from_str(s));
    }

    fn set_text(&mut self, committed: &str, tentative: &str) {
        if self.shown_text.0 == committed && self.shown_text.1 == tentative {
            return;
        }
        self.shown_text = (committed.to_string(), tentative.to_string());
        let (c, t) = tail(committed, tentative, MAX_PREVIEW_CHARS);
        let s = NSMutableAttributedString::new();
        let font = NSFont::systemFontOfSize(13.5);
        for (part, alpha) in [(c.as_str(), 0.95), (t.as_str(), 0.5)] {
            if part.is_empty() {
                continue;
            }
            let color = NSColor::colorWithWhite_alpha(1.0, alpha);
            let keys = unsafe { [NSForegroundColorAttributeName, NSFontAttributeName] };
            let values: [&AnyObject; 2] = [color.as_ref(), font.as_ref()];
            let attrs = NSDictionary::from_slices(&keys, &values);
            let piece = unsafe {
                NSAttributedString::new_with_attributes(&NSString::from_str(part), &attrs)
            };
            s.appendAttributedString(&piece);
        }
        self.text.setAttributedStringValue(&s);
        self.layout();
    }

    /// Recalcule la hauteur selon le texte et place les éléments.
    fn layout(&mut self) {
        let has_text = !self.shown_text.0.is_empty() || !self.shown_text.1.is_empty();
        let text_h = if has_text {
            self.text.fittingSize().height.ceil()
        } else {
            0.0
        };
        let height = if has_text { ROW + text_h + 12.0 } else { ROW };
        let changed = (height - self.height).abs() > 0.5;
        self.height = height;

        let row_y = height - ROW;
        self.dot
            .setFrame(rect(PAD, row_y + ROW / 2.0 - 5.0, 10.0, 10.0));
        self.timer.setFrame(rect(
            WIDTH - PAD - 52.0,
            row_y + (ROW - 17.0) / 2.0,
            52.0,
            17.0,
        ));
        self.text.setHidden(!has_text);
        self.text
            .setFrame(rect(PAD, 12.0, WIDTH - 2.0 * PAD, text_h));

        if changed && self.visible {
            self.position();
        }
    }

    fn place_bar(&self, bar: &NSBox, i: usize, row_y: f64, h: f64) {
        let left = PAD + 22.0;
        let right = WIDTH - PAD - 60.0;
        let step = (right - left) / self.bars.len() as f64;
        bar.setFrame(rect(
            left + i as f64 * step,
            row_y + (ROW - h) / 2.0,
            BAR_WIDTH,
            h,
        ));
    }

    /// En bas au centre de l'écran principal, au-dessus du Dock.
    fn position(&self) {
        let mtm = self.panel.mtm();
        let Some(screen) = NSScreen::mainScreen(mtm) else {
            return;
        };
        let vf = screen.visibleFrame();
        let x = vf.origin.x + (vf.size.width - WIDTH) / 2.0;
        let y = vf.origin.y + MARGIN_BOTTOM;
        self.panel
            .setFrame_display(rect(x, y, WIDTH, self.height), true);
    }
}

/// Garde la fin du texte (au plus `max` caractères), coupée à un mot.
fn tail(committed: &str, tentative: &str, max: usize) -> (String, String) {
    let sep = if !committed.is_empty() && !tentative.is_empty() {
        " "
    } else {
        ""
    };
    let t_len = tentative.chars().count();
    let c_len = committed.chars().count() + sep.chars().count();
    if c_len + t_len <= max {
        return (format!("{committed}{sep}"), tentative.to_string());
    }
    if t_len >= max {
        return (String::new(), cut_start(tentative, max));
    }
    (
        cut_start(&format!("{committed}{sep}"), max - t_len),
        tentative.to_string(),
    )
}

fn cut_start(s: &str, keep: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    let start = chars.len().saturating_sub(keep);
    let mut out: String = chars[start..].iter().collect();
    if start > 0 {
        if let Some(i) = out.find(' ') {
            out = out[i + 1..].to_string();
        }
        out.insert_str(0, "… ");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::tail;

    #[test]
    fn tail_keeps_end() {
        let (c, t) = tail("un deux trois quatre", "cinq", 12);
        assert_eq!(t, "cinq");
        assert!(c.starts_with("… "));
        assert!(c.ends_with("quatre "));
    }

    #[test]
    fn tail_short_untouched() {
        assert_eq!(tail("a", "b", 100), ("a ".into(), "b".into()));
    }
}
