//! The Spanish panel beside the pages: the page in view translated, block by block in reading
//! order (`reader_export::flow`), by Claude Code (`engine`).
//!
//! It follows the page view (and reading mode's column). A page is asked for once the reader has
//! stayed on it (`SETTLE`: scrolling through a book translates nothing), one at a time, then the
//! page after it, so turning the page finds it done. What isn't prose (displayed formulas, tables, figures,
//! code) is never sent: the panel shows it as the page draws it.

mod engine;
pub mod view;

use crate::app::App;
use engine::Trouble;
use reader_core::{CancelToken, Document, PixelRect, Rect, RenderRequest};
use reader_export::{Block, Pass};
use rune::time::Instant;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

/// How long a page is in view before it's asked for.
const SETTLE: Duration = Duration::from_millis(900);
/// The end of the page before, sent along so a sentence cut by the page still makes sense.
const CONTEXT: usize = 600;

/// How a block of prose is set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Title,
    Heading,
    Para,
    Caption,
    Note,
    List,
}

/// A piece of the page, in reading order.
enum Piece {
    /// Prose, by its place among the page's texts.
    Text(Kind, usize),
    /// Shown as the page draws it, and its width in page points.
    Picture(rune::Pixels, f32, f32),
}

/// The same from the worker, its picture not yet the window's.
enum Raw {
    Text(Kind, usize),
    Picture(reader_core::Bitmap, f32),
}

enum State {
    Working,
    Done(Vec<String>),
    Failed(Trouble),
}

struct Page {
    /// Empty until the page has been read.
    pieces: Vec<Piece>,
    read: bool,
    state: State,
}

enum Msg {
    Pass(Arc<Pass>),
    Read(usize, Vec<Raw>),
    Text(usize, Result<Vec<String>, Trouble>),
}

/// A tab's translation.
#[derive(Default)]
pub struct Translate {
    pub on: bool,
    /// The document it's of (`Document::id`): another (an edit saved) starts over, from the
    /// translations on disk.
    doc: u64,
    pass: Option<Arc<Pass>>,
    pages: HashMap<usize, Page>,
    /// The page in view, and since when.
    seen: Option<(usize, Instant)>,
    /// The page being translated.
    busy: Option<usize>,
    link: Option<(Sender<Msg>, Receiver<Msg>)>,
}

/// The panel shows: a document, one pane.
pub fn shown(s: &App) -> bool {
    s.tab().is_some_and(|t| t.translate.on && t.doc.is_some() && t.error.is_none()) && !crate::split::shown(s) && !crate::present::is_active(s)
}

pub fn toggle(s: &mut App) {
    if let Some(t) = s.tab_mut() {
        t.translate.on = !t.translate.on;
        t.translate.seen = None;
    }
    s.mark_dirty();
}

/// Ask for the page in view again (after a failure).
fn retry(s: &mut App) {
    if let Some(page) = current(s)
        && let Some(t) = s.tab_mut()
        && t.translate.busy.is_none()
        && let Some(doc) = t.doc.clone()
    {
        start(&mut t.translate, &doc, page);
    }
    s.mark_dirty();
}

fn current(s: &App) -> Option<usize> {
    crate::reading::current_page(s).or_else(|| s.tab().map(|t| t.view.current_page(s.viewport)))
}

/// What the worker sent, and the next page to ask for: every frame. True when the panel changed.
pub fn poll(s: &mut App, tx: &mut rune::Tx) -> bool {
    let mut changed = false;
    for tab in &mut s.tabs {
        let t = &mut tab.translate;
        let msgs: Vec<Msg> = t.link.as_ref().map(|(_, rx)| rx.try_iter().collect()).unwrap_or_default();
        for m in msgs {
            changed = true;
            match m {
                Msg::Pass(p) => t.pass = Some(p),
                Msg::Read(page, raw) => {
                    if let Some(p) = t.pages.get_mut(&page) {
                        p.pieces = raw.into_iter().map(piece).collect();
                        p.read = true;
                    }
                }
                Msg::Text(page, result) => {
                    t.busy = None;
                    if let Some(p) = t.pages.get_mut(&page) {
                        p.state = match result {
                            Ok(texts) => State::Done(texts),
                            Err(why) => State::Failed(why),
                        };
                    }
                }
            }
        }
    }
    if !shown(s) {
        return changed;
    }
    let Some(page) = current(s) else { return changed };
    let Some(tab) = s.tab_mut() else { return changed };
    let Some(doc) = tab.doc.clone() else { return changed };
    let t = &mut tab.translate;
    if t.doc != doc.id() {
        // The worker's channel goes with it: a late answer is another document's.
        *t = Translate { on: true, doc: doc.id(), ..Default::default() };
        changed = true;
    }
    let since = match t.seen {
        Some((p, at)) if p == page => at,
        _ => {
            t.seen = Some((page, Instant::now()));
            changed = true;
            Instant::now()
        }
    };
    if t.busy.is_some() {
        return changed;
    }
    let next = match t.pages.get(&page).map(|p| &p.state) {
        None => Some(page),
        Some(State::Done(_)) if page + 1 < doc.page_count() && !t.pages.contains_key(&(page + 1)) => Some(page + 1),
        _ => None,
    };
    if let Some(next) = next {
        match SETTLE.checked_sub(since.elapsed()) {
            Some(left) if !left.is_zero() => tx.wake_after(left),
            _ => {
                start(t, &doc, next);
                changed = true;
            }
        }
    }
    changed
}

fn piece(raw: Raw) -> Piece {
    match raw {
        Raw::Text(k, i) => Piece::Text(k, i),
        Raw::Picture(b, width) => {
            let aspect = b.width.max(1) as f32 / b.height.max(1) as f32;
            let px = rune::Pixels::new();
            px.set(b.width, b.height, b.data);
            Piece::Picture(px, width, aspect)
        }
    }
}

/// Page `page` read and translated on a worker.
fn start(t: &mut Translate, doc: &Document, page: usize) {
    let (tx, _) = t.link.get_or_insert_with(channel);
    let (tx, doc, pass) = (tx.clone(), doc.clone(), t.pass.clone());
    t.busy = Some(page);
    t.pages.insert(page, Page { pieces: Vec::new(), read: false, state: State::Working });
    let spawned = crate::background::spawn("translate", move || {
        let result = work(&doc, page, pass, &tx);
        let _ = tx.send(Msg::Text(page, result));
        crate::ocr::wake();
    });
    if let Err(e) = spawned {
        tracing::warn!("translate: no worker: {e}");
        t.busy = None;
        t.pages.insert(page, Page { pieces: Vec::new(), read: false, state: State::Failed(Trouble::Failed) });
    }
}

fn work(doc: &Document, page: usize, pass: Option<Arc<Pass>>, tx: &Sender<Msg>) -> Result<Vec<String>, Trouble> {
    let cancel = CancelToken::new();
    let failed = |e: reader_core::Error| {
        tracing::warn!("translate: page {}: {e}", page + 1);
        Trouble::Failed
    };
    let pass = match pass {
        Some(p) => p,
        None => {
            let p = Arc::new(Pass::sample(doc, &cancel).map_err(failed)?);
            let _ = tx.send(Msg::Pass(p.clone()));
            p
        }
    };
    let flow = reader_export::flow(doc, &[page], &pass, &cancel).map_err(failed)?;
    let mut texts: Vec<String> = Vec::new();
    let mut raw: Vec<Raw> = Vec::new();
    for b in &flow.blocks {
        let words = crate::reading::plain(&b.block);
        let kind = match &b.block {
            Block::Page { .. } => continue,
            Block::Title(_) => Some(Kind::Title),
            Block::Heading { .. } => Some(Kind::Heading),
            Block::Para(_) => Some(Kind::Para),
            Block::Caption(_) => Some(Kind::Caption),
            Block::Footnote { .. } => Some(Kind::Note),
            Block::List { .. } => Some(Kind::List),
            Block::Code(_) | Block::Table { .. } | Block::Figure { .. } => None,
        };
        match kind.filter(|_| !formula(&words)) {
            Some(_) if words.trim().is_empty() => {}
            Some(kind) => {
                raw.push(Raw::Text(kind, texts.len()));
                texts.push(words);
            }
            None => {
                let lines = b.source.iter().filter(|s| s.page == page).map(|s| s.rect).reduce(|a, r| a.union(&r));
                let rect = b.region.filter(|(p, _)| *p == page).map(|(_, r)| r).or(lines);
                if let Some((bitmap, width)) = rect.and_then(|r| crop(doc, page, r, &cancel)) {
                    raw.push(Raw::Picture(bitmap, width));
                }
            }
        }
    }
    let _ = tx.send(Msg::Read(page, raw));
    crate::ocr::wake();
    let context = page.checked_sub(1).map(|before| tail(doc, before, &pass, &cancel)).unwrap_or_default();
    engine::translate(&texts, &context)
}

/// The last words of a page's running text.
fn tail(doc: &Document, page: usize, pass: &Pass, cancel: &CancelToken) -> String {
    let Ok(flow) = reader_export::flow(doc, &[page], pass, cancel) else { return String::new() };
    let last = flow.blocks.iter().rev().find(|b| matches!(b.block, Block::Para(_))).map(|b| crate::reading::plain(&b.block)).unwrap_or_default();
    let skip = last.chars().count().saturating_sub(CONTEXT);
    last.chars().skip(skip).collect()
}

/// `rect` of the page drawn, with a little room round it (a sum's limits, a root's bar stand out
/// of their line's box), and its width in page points.
fn crop(doc: &Document, page: usize, rect: Rect, cancel: &CancelToken) -> Option<(reader_core::Bitmap, f32)> {
    let size = doc.page_size(page).ok()?;
    let r = rect.inflate(6.0, 5.0).intersect(&Rect::new(0.0, 0.0, size.w, size.h));
    if r.is_empty() {
        return None;
    }
    let scale = (1400.0 / r.width()).clamp(1.0, 4.0);
    let px = |v: f32| (v * scale).round().max(0.0) as u32;
    let mut req = RenderRequest::page(page, scale);
    req.region = Some(PixelRect { x: px(r.x0), y: px(r.y0), w: px(r.width()).max(1), h: px(r.height()).max(1) });
    doc.render(&req, cancel).ok().map(|b| (b, r.width()))
}

/// A displayed formula, not prose: it has mathematics in it and few of its characters are in
/// words. A guess, on purpose a careful one: prose with symbols among it is translated, and the
/// translator copies the symbols.
fn formula(text: &str) -> bool {
    let math = |c: char| matches!(c, '=' | '<' | '>' | '+' | '±' | '×' | '÷' | '¬' | '|' | '~') || matches!(c as u32, 0x2190..=0x22FF | 0x27C0..=0x27FF | 0x2900..=0x2AFF | 0x1D400..=0x1D7FF);
    let all = text.chars().filter(|c| !c.is_whitespace()).count();
    if all == 0 || all > 400 || !text.chars().any(math) {
        return false;
    }
    let words: usize = text.split(|c: char| !c.is_alphabetic()).map(|w| w.chars().count()).filter(|n| *n >= 3).sum();
    (words as f32) < all as f32 * 0.35
}

#[cfg(test)]
mod tests {
    use super::formula;

    #[test]
    fn formulas_are_told_from_prose() {
        for f in ["∀x (P(x) → Q(x))", "f(x) = a0 + a1x + a2x2 (1)", "Γ ⊢ φ ∨ ψ"] {
            assert!(formula(f), "{f}");
        }
        for p in ["Let f = g be a continuous function on the interval.", "3.2 Truth", "Hence A ⊆ B whenever x ∈ A implies x ∈ B for every x.", ""] {
            assert!(!formula(p), "{p}");
        }
    }
}
