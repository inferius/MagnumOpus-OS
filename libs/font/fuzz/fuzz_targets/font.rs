//! Pismo TTF/OTF (napr. z balicku aplikace): tabulky, kerning, obrysy,
//! rasterizace.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(f) = font::Font::parse(data) else { return };
    let _ = f.line_metrics(16.0);
    let n = f.glyph_count();
    for ch in ['a', 'W', '\u{10d}', '\u{2603}', '1'] {
        let g = f.glyph_index(ch);
        let _ = f.advance(g, 16.0);
        let _ = f.kern(g, f.glyph_index('v'), 16.0);
        let _ = f.outline(g);
        let _ = f.rasterize(g, 13.0);
        let _ = f.rasterize_at(g, 64.0, 0.5);
    }
    // Par glyfu podle cisla (i ty bez znaku).
    for g in [0, 1, n / 2, n.saturating_sub(1), n] {
        let _ = f.outline(g);
        let _ = f.rasterize(g, 24.0);
    }
    let _ = f.text_width("Prilis zlutoucky kun", 15.0);
});
