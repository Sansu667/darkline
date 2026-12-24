//! The panel: the page in view in Spanish, set in reading mode's type and theme, and its button.

use super::{Kind, Page, Piece, State, Trouble};
use crate::app::App;
use crate::reading::view::{Ink, body, ink};
use reader_i18n::t;
use rune::{Color, El, ScrollSpec, Span, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit, ScrollBar};

/// The viewer with the panel at its side. `window` is the window's width.
pub fn beside(s: &App, dark: bool, window: f32, viewer: El) -> El {
    if !super::shown(s) {
        s.translate_w.set(0.0);
        return viewer;
    }
    let width = (window * 0.42).clamp(280.0, 620.0).round();
    s.translate_w.set(width);
    row()
        .key("translate-split")
        .grow(1.0)
        .w_full()
        .min_h(0.0)
        .child(col().key("translate-viewer").w(0.0).grow(1.0).min_w(0.0).h_full().child(viewer))
        .child(panel(s, dark).w(width).h_full())
}

/// The toolbar's button.
pub fn button(s: &App, k: &Kit) -> El {
    Button::new(t::translate_short())
        .variant(ButtonVariant::GhostMuted)
        .control_size(ControlSize::Large)
        .pressed(super::shown(s))
        .help(t::translate_panel())
        .shortcut(crate::keymap::label("translate-panel"))
        .on_press(super::toggle)
        .build(k)
        .key("translate-toggle")
        .preserve_focus_on_press(true)
}

fn panel(s: &App, dark: bool) -> El {
    let st = crate::reading::style(s);
    if !st.sans {
        crate::reading::ensure_serif_fonts();
    }
    let i = ink(&st, dark);
    let k = crate::chrome::kit(i.dark);
    let pane = col().key("translate-panel").min_h(0.0).fill(i.bg).border_sides([0.0, 0.0, 0.0, 1.0], i.line).role("complementary").label(t::translate_panel().to_string());
    let (Some(tab), Some(n)) = (s.tab(), super::current(s)) else { return pane };
    let mut head = body(&st);
    head.size = 12.0;
    head.line_height = 16.0;
    let mut page = col().w_full().px(20.0).pt(16.0).pb(72.0);
    page = page.child(text(t::page_n(n + 1).to_string()).font(head).color(i.faint).mb(12.0));
    page = match tab.translate.pages.get(&n) {
        None => page.child(waiting(&i, k)),
        Some(p) => content(p, &st, &i, k, page),
    };
    // Keyed by the page: each opens at its own top.
    pane.child(col().key(format!("translate-page-{}-{n}", tab.id)).grow(1.0).w_full().min_h(0.0).scroll(ScrollSpec::default()).child(page).scroll_bar(k))
}

fn waiting(i: &Ink, k: &Kit) -> El {
    row().w_full().gap(8.0).center_y().child(rune_kit::Loader::new().size(14.0).color(i.faint).build(k)).child(text(t::translate_working()).color(i.muted))
}

fn content(p: &Page, st: &crate::reading::Style, i: &Ink, k: &Kit, mut out: El) -> El {
    let texts = match &p.state {
        State::Failed(why) => return out.child(trouble(*why, i, k)),
        State::Working => return out.child(waiting(i, k)),
        State::Done(texts) => texts,
    };
    if p.read && p.pieces.is_empty() {
        return out.child(text(t::reading_page_no_text()).color(i.muted).wrap());
    }
    let em = st.size;
    for (n, piece) in p.pieces.iter().enumerate() {
        out = out.child(match piece {
            Piece::Picture(px, width, aspect) => {
                let mut e = el().w(width * em / 11.0).shrink().min_w(0.0).aspect_ratio(*aspect).radius(4.0).fill(Color::WHITE).pixels(px);
                if i.dark {
                    e = e.opacity(0.92);
                }
                row().key(format!("translate-{n}")).w_full().justify_center().mb(em * 0.7).child(e)
            }
            Piece::Text(kind, at) => {
                let mut font = body(st);
                let (scale, weight, color, above) = match kind {
                    Kind::Title => (1.45, 650.0, i.text, 0.0),
                    Kind::Heading => (1.12, 650.0, i.text, 0.5),
                    Kind::Para | Kind::List => (1.0, 400.0, i.text, 0.0),
                    Kind::Caption => (0.88, 400.0, i.muted, 0.0),
                    Kind::Note => (0.8, 400.0, i.muted, 0.0),
                };
                font.size = em * scale;
                font.weight = weight;
                font.line_height = (font.size * 1.5).round();
                let (words, spans) = italics(texts.get(*at).map_or("", String::as_str));
                text(words).spans(spans).key(format!("translate-{n}")).font(font).color(color).wrap_anywhere().selectable(true).selection_color(i.selection).w_full().mt(em * above).mb(em * 0.7)
            }
        });
    }
    out
}

/// `(*boxplot*)`, how the translator marks an original term, as `(boxplot)` in italics. Only just
/// inside parentheses: elsewhere an asterisk is the text's own (a product, a note's mark).
fn italics(s: &str) -> (String, Vec<Span>) {
    let (mut out, mut spans, mut rest) = (String::new(), Vec::new(), s);
    while let Some(a) = rest.find("(*") {
        let term = &rest[a + 2..];
        let end = term.find("*)").filter(|&e| e > 0 && !term[..e].contains(['*', '(', ')', '\n']));
        out.push_str(&rest[..=a]);
        match end {
            Some(e) => {
                let from = out.len();
                out.push_str(&term[..e]);
                spans.push(Span::new(from, out.len()).italic());
                out.push(')');
                rest = &term[e + 2..];
            }
            None => rest = &rest[a + 1..],
        }
    }
    out.push_str(rest);
    (out, spans)
}

fn trouble(why: Trouble, i: &Ink, k: &Kit) -> El {
    let words = match why {
        Trouble::Missing => t::translate_missing(),
        Trouble::SignedOut => t::translate_signed_out(),
        Trouble::Limit => t::translate_limit(),
        Trouble::Slow => t::translate_slow(),
        Trouble::Failed => t::translate_failed(),
    };
    col()
        .w_full()
        .gap(12.0)
        .child(text(words).color(i.text).wrap())
        .child(row().child(Button::new(t::translate_retry()).variant(ButtonVariant::Ghost).control_size(ControlSize::Small).on_press(super::retry).build(k)))
}

#[cfg(test)]
mod tests {
    use super::italics;

    #[test]
    fn original_terms_lose_their_asterisks() {
        let (s, spans) = italics("caja (*boxplot*) y a(*b) o 2 * 3 (*)");
        assert_eq!(s, "caja (boxplot) y a(*b) o 2 * 3 (*)");
        assert_eq!(spans.len(), 1);
        assert_eq!(italics("(*uno*) (*dos*)").0, "(uno) (dos)");
    }
}
