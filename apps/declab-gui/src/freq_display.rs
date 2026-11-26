// made by CasualArclamp
//! SDR++-style frequency display: big digits you tune one at a time (as in
//! DecSAT's top bar, from which this is taken).
//!
//! - **scroll** over a digit steps it (carrying into the next);
//! - **click** its upper half to step up, its lower half to step down;
//! - **right-click** a digit to zero it and every digit to its right, as SDR++
//!   does (right-click the 100 kHz digit of 12.345.678 → 12.000.000).
//!
//! Leading zeros are dimmed; groups of three are separated by dots. The
//! bandwidth selector ([`bandwidth`]) is the same widget at kHz with one
//! decimal.

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, PointerButton, Sense, Ui, pos2, vec2,
};

/// Digits shown: up to 99.999.999.999 Hz, a Ku-band downlink behind an LNB.
const DIGITS: usize = 11;
/// The bandwidth selector's digits: the last is 100 Hz (a tenth of a kHz),
/// so 500 Hz to 9.999.99 MHz can be shown (the cap is 10 MHz).
const BW_DIGITS: usize = 8;
const BW_SCALE: u32 = 1;
/// The bandwidth cap, Hz: the widest useful VFO (a 10 MS/s source's span).
pub const BW_MAX_HZ: f64 = 10e6;
/// The default channel bandwidth when nothing else has set one, Hz.
pub const BW_DEFAULT_HZ: f64 = 25e3;

/// What a digit's interactions asked for, in units of the scaled value.
struct DigitEdit {
    delta: i64,
    zero_from: Option<u32>,
}

/// Draw fixed-point digits: `value` in units of 10^`scale` (so `scale` digits
/// follow the decimal point). Groups of three integers are dotted, as the
/// frequency display's are. Returns the requested edit.
fn draw_digits(
    ui: &mut Ui,
    digits: &[u8],
    scale: u32,
    height: f32,
) -> DigitEdit {
    let font = FontId::monospace(height * 0.82);
    let digit_w = ui
        .painter()
        .layout_no_wrap("0".into(), font.clone(), Color32::WHITE)
        .size()
        .x
        + 2.0;
    let sep_w = digit_w * 0.45;

    let text = ui.visuals().strong_text_color();
    let dim = ui.visuals().weak_text_color().gamma_multiply(0.5);
    let hover_bg = ui.visuals().widgets.hovered.weak_bg_fill;

    let mut edit = DigitEdit { delta: 0, zero_from: None };
    let places = digits.len() as u32;
    // Leading zeros are dimmed: everything before the first significant
    // digit, or all but the last when the value is zero.
    let first_significant = digits.iter().position(|&d| d != 0).unwrap_or(places as usize - 1);

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for (i, &d) in digits.iter().enumerate() {
            let place = places - 1 - i as u32;
            let step = 10i64.pow(place);
            let (rect, resp) = ui.allocate_exact_size(vec2(digit_w, height), Sense::click());

            if resp.hovered() {
                ui.painter()
                    .rect_filled(rect, CornerRadius::same(3), hover_bg);
                // One step per wheel event, whatever the platform's notch size
                // or egui's smoothing: count the raw MouseWheel events.
                let notches: i64 = ui.input(|inp| {
                    inp.raw
                        .events
                        .iter()
                        .map(|e| match e {
                            egui::Event::MouseWheel { delta, .. } if delta.y > 0.0 => 1,
                            egui::Event::MouseWheel { delta, .. } if delta.y < 0.0 => -1,
                            _ => 0,
                        })
                        .sum()
                });
                edit.delta += notches * step;
            }
            if resp.clicked()
                && let Some(p) = resp.interact_pointer_pos()
            {
                edit.delta += if p.y < rect.center().y { step } else { -step };
            }
            if resp.clicked_by(PointerButton::Secondary) {
                edit.zero_from = Some(place);
            }

            let color = if i < first_significant { dim } else { text };
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                d.to_string(),
                font.clone(),
                color,
            );

            // The decimal point after the digit at place `scale`, and a dot
            // after every third integer digit above it.
            if place == scale && scale > 0
                || scale == 0 && place.is_multiple_of(3) && place != 0
                || scale > 0 && place > scale && (place - scale).is_multiple_of(3)
            {
                let (r, _) = ui.allocate_exact_size(vec2(sep_w, height), Sense::hover());
                ui.painter().circle_filled(
                    pos2(r.center().x, r.bottom() - height * 0.22),
                    height * 0.05,
                    if i < first_significant { dim } else { text },
                );
            }
        }
    });
    edit
}

/// The digits of `value` (an integer in units of 10^-`scale`) most
/// significant first.
fn digits_of(value: u64, places: usize, scale: u32) -> Vec<u8> {
    let digits = places + scale as usize;
    (0..digits)
        .map(|i| ((value / 10u64.pow((digits - 1 - i) as u32)) % 10) as u8)
        .collect()
}

/// The digit edit's effect: the new value clamped to `[min, max]`, whether
/// anything changed.
fn apply(edit: DigitEdit, value: u64, scale: u32, min: f64, max: f64, hz: &mut f64) -> bool {
    let pow = 10i64.pow(scale);
    let mut new = value as i64 + edit.delta;
    if let Some(place) = edit.zero_from {
        let unit = 10i64.pow(place + 1);
        new = new / unit * unit;
    }
    let new = (new as f64 / pow as f64).clamp(min, max);
    if (new - *hz).abs() >= 0.5 / pow as f64 {
        *hz = new;
        true
    } else {
        false
    }
}

/// Draw the display for `hz` and apply any edits. Returns true when the value
/// changed; the result is clamped to `[min, max]`.
pub fn show(ui: &mut Ui, hz: &mut f64, min: f64, max: f64, height: f32) -> bool {
    let value = hz.round().clamp(0.0, 10f64.powi(DIGITS as i32) - 1.0) as u64;
    let edit = draw_digits(ui, &digits_of(value, DIGITS, 0), 0, height);
    apply(edit, value, 0, min, max, hz)
}

/// The bandwidth selector: kHz with one decimal (the last digit is 100 Hz),
/// the same interactions as the frequency display. The result is clamped to
/// `[min, max]` kHz.
pub fn bandwidth(ui: &mut Ui, khz: &mut f64, min: f64, max: f64, height: f32) -> bool {
    let value = (*khz * 10.0).round().clamp(0.0, 10f64.powi(BW_DIGITS as i32) - 1.0) as u64;
    let edit = draw_digits(ui, &digits_of(value, BW_DIGITS, BW_SCALE), BW_SCALE, height);
    apply(edit, value, BW_SCALE, min, max, khz)
}

/// `value` with the digit at `place` (0 = units) and all below it set to 0.
#[cfg(test)]
fn zeroed_from(value: i64, place: u32) -> i64 {
    let unit = 10i64.pow(place + 1);
    value / unit * unit
}

#[cfg(test)]
mod tests {
    #[test]
    fn right_click_zeroes_the_digit_and_everything_below() {
        // 12.345.678: right-click the 100 kHz digit (the 3, place 5).
        assert_eq!(super::zeroed_from(12_345_678, 5), 12_000_000);
        // The units digit: just that one.
        assert_eq!(super::zeroed_from(12_345_678, 0), 12_345_670);
        // The top digit: everything.
        assert_eq!(super::zeroed_from(12_345_678, 7), 0);
    }

    #[test]
    fn digit_extraction_matches_the_value() {
        let v: u64 = 546_166_667;
        let d = super::digits_of(v, super::DIGITS, 0);
        assert_eq!(d, vec![0, 0, 5, 4, 6, 1, 6, 6, 6, 6, 7]);
    }

    #[test]
    fn bandwidth_digits_and_edits() {
        // 25.0 kHz.
        let d = super::digits_of(250, super::BW_DIGITS, super::BW_SCALE);
        assert_eq!(d, vec![0, 0, 0, 0, 0, 0, 2, 5, 0]);
        // Scroll the 10 kHz digit up: 35.0.
        let edit = super::DigitEdit { delta: 100, zero_from: None };
        let mut khz = 25.0;
        assert!(super::apply(edit, 250, super::BW_SCALE, 0.5, 10_000.0, &mut khz));
        assert_eq!(khz, 35.0);
        // Right-click the 1 kHz digit: 20.0.
        let edit = super::DigitEdit { delta: 0, zero_from: Some(1) };
        assert!(super::apply(edit, 250, super::BW_SCALE, 0.5, 10_000.0, &mut khz));
        assert_eq!(khz, 20.0);
        // The decimal digit steps a hundred Hz: 25.1.
        let edit = super::DigitEdit { delta: 1, zero_from: None };
        assert!(super::apply(edit, 250, super::BW_SCALE, 0.5, 10_000.0, &mut khz));
        assert!((khz - 25.1).abs() < 1e-9);
        // Below the minimum it clamps to 0.5 kHz (500 Hz).
        let edit = super::DigitEdit { delta: -1000, zero_from: None };
        assert!(super::apply(edit, 251, super::BW_SCALE, 0.5, 10_000.0, &mut khz));
        assert_eq!(khz, 0.5);
    }
}
