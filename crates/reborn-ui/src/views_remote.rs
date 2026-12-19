//! Remote Library's own drawing: menu entries like Radio's, covers on the results, and an album's
//! cover and facts above its songs. Loading, error and empty states are ordinary pages
//! (`views_system`).
use crate::{
    canvas::{Canvas, Icon, Moving},
    components, pages,
    remote::{album_detail, album_facts, RemoteView},
    screens::screen_title,
    text::Face,
    theme::{color, HEIGHT, WIDTH},
    views_system, Item, Ui,
};
use reborn_core::{AppModel, Screen, Track};

pub fn screen(c: &mut Canvas, ui: &Ui, m: &AppModel, tracks: &[Track], interactive: bool) {
    let page = pages::page(ui, m, tracks);
    if page.hero.is_some() {
        views_system::page(c, ui, m, tracks, interactive);
        return;
    }
    match m.screen {
        Screen::RemoteLibrary => menu(c, ui, m, &page, interactive),
        Screen::RemoteResults => results(c, ui, m, &page.rows, interactive),
        Screen::RemoteAlbum => album(c, ui, m, &page.rows, interactive),
        _ => {}
    }
}

const ENTRY_H: f32 = 52.;

fn menu(c: &mut Canvas, ui: &Ui, m: &AppModel, page: &pages::Page, interactive: bool) {
    components::status_bar(c, ui, m, &screen_title(m), true);
    let focus = m.navigation.focus.min(page.rows.len().saturating_sub(1));
    for (i, row) in page.rows.iter().enumerate() {
        let (tint, icon) = match row.key.as_str() {
            "remote_now" => (ui.accent(), Icon::Play),
            "remote_search" => (0x6EA0FFFF, Icon::Search),
            _ => (0xA07BFFFF, Icon::Vinyl),
        };
        let y = 42. + i as f32 * ENTRY_H;
        components::menu_entry(c, row, y, ENTRY_H, tint, icon, interactive && i == focus);
    }
    if let Some(status) = &page.status {
        c.text_mid_center(WIDTH / 2., HEIGHT - 22., status, Face::R11, color::DIM);
    }
}

/// A cover from the provider, or a calm tile until it arrives.
fn cover(c: &mut Canvas, ui: &Ui, cover_id: &str, x: f32, y: f32, size: f32) {
    if cover_id.is_empty() {
        components::placeholder(c, x, y, size, (size * 0.11).max(4.), 0);
        return;
    }
    let key = RemoteView::cover_key(cover_id);
    if ui.thumb_resident(key) {
        c.draw.push(reborn_graphics::Quad {
            tex: reborn_graphics::Tex::Thumb(key),
            ..reborn_graphics::Quad::rect(x, y, size, size, color::TEXT)
        });
        return;
    }
    components::placeholder(c, x, y, size, (size * 0.11).max(4.), key);
    ui.remote.want_cover(cover_id);
}

const RESULT_H: f32 = 53.;
const RESULT_ROWS: usize = 6;

fn results(c: &mut Canvas, ui: &Ui, m: &AppModel, rows: &[Item], interactive: bool) {
    let accent = ui.accent();
    components::status_bar(c, ui, m, &screen_title(m), true);
    let focus = m.navigation.focus.min(rows.len().saturating_sub(1));
    let first = components::list_window(m, focus, RESULT_ROWS);
    let (from, shown) = components::scroll_rows(ui, first, RESULT_ROWS, rows.len());
    let playing = m.current().filter(|t| t.is_remote());
    let rows_start = c.draw.len();
    for (i, row) in rows.iter().enumerate().skip(from).take(shown) {
        let y = 38. + (i as f32 - first as f32) * RESULT_H;
        let selected = interactive && i == focus;
        if selected {
            components::focus_row(c, 10., y + 1., WIDTH - 24., RESULT_H - 3.);
        }
        let index = |prefix: &str| {
            row.key
                .strip_prefix(prefix)
                .and_then(|i| i.parse::<usize>().ok())
        };
        let r = &ui.remote.results;
        let (cover_id, detail, is_album, now) =
            match (index("remote_album:"), index("remote_song:")) {
                (Some(a), _) => match r.albums.get(a) {
                    Some(a) => (a.cover_id.as_str(), album_detail(a), true, false),
                    None => continue,
                },
                (_, Some(s)) => match r.tracks.get(s) {
                    Some(t) => (
                        t.cover_id.as_str(),
                        row.secondary.clone(),
                        false,
                        playing.is_some_and(|p| p.title == t.title && p.album == t.album),
                    ),
                    None => continue,
                },
                _ => continue,
            };
        let size = if is_album { 40. } else { 32. };
        let inset = (RESULT_H - size) / 2.;
        cover(c, ui, cover_id, 20. + (40. - size) / 2., y + inset, size);
        let room = WIDTH - 72. - 50.;
        c.text_mid(
            72.,
            y + 18.,
            room,
            &row.label,
            if selected { Face::S15 } else { Face::R15 },
            if now { accent } else { color::TEXT },
        );
        c.text_mid(72., y + 36., room, &detail, Face::R11, color::MUTED);
        if is_album {
            c.icon(
                Icon::Chevron,
                WIDTH - 36.,
                y + RESULT_H / 2.,
                16.,
                color::DIM,
            );
        } else if now {
            c.icon(Icon::Speaker, WIDTH - 38., y + RESULT_H / 2., 15., accent);
        }
    }
    c.mark_moving(Moving::List {
        start: rows_start,
        end: c.draw.len(),
        top: 38.,
        bottom: 38. + RESULT_ROWS as f32 * RESULT_H,
        row_h: RESULT_H,
        first,
    });
    if rows.len() > RESULT_ROWS {
        components::scroll_rail(c, 44., 286., first, rows.len(), RESULT_ROWS, accent);
    }
}

const HEAD_H: f32 = 104.;
const TRACK_H: f32 = 50.;
/// Songs shown under the album's head (`screens::visible_rows_for`).
pub const ALBUM_ROWS: usize = 4;

fn album(c: &mut Canvas, ui: &Ui, m: &AppModel, rows: &[Item], interactive: bool) {
    let accent = ui.accent();
    components::status_bar(c, ui, m, &screen_title(m), true);
    if let Some(a) = &ui.remote.opened {
        let side = 84.;
        components::cover_shadow(c, 20., 46., side);
        cover(c, ui, &a.cover_id, 20., 46., side);
        let x = 20. + side + 16.;
        let room = WIDTH - x - 20.;
        c.text_mid(x, 64., room, &a.title, Face::S17, color::TEXT);
        c.text_mid(x, 87., room, &a.artist, Face::R13, color::MUTED);
        let facts = album_facts(a, ui.remote.tracks.len());
        c.text_mid(x, 109., room, &facts, Face::R11, color::DIM);
    }
    let top = 38. + HEAD_H;
    let focus = m.navigation.focus.min(rows.len().saturating_sub(1));
    let first = components::list_window(m, focus, ALBUM_ROWS);
    let (from, shown) = components::scroll_rows(ui, first, ALBUM_ROWS, rows.len());
    let playing = m.current().filter(|t| t.is_remote());
    let rows_start = c.draw.len();
    for (i, row) in rows.iter().enumerate().skip(from).take(shown) {
        let y = top + (i as f32 - first as f32) * TRACK_H;
        let selected = interactive && i == focus;
        if selected {
            components::focus_row(c, 10., y + 1., WIDTH - 24., TRACK_H - 3.);
        }
        let now = ui
            .remote
            .tracks
            .get(i)
            .is_some_and(|t| playing.is_some_and(|p| p.title == t.title && p.album == t.album));
        let tint = if now { accent } else { color::TEXT };
        c.text_mid(
            24.,
            y + TRACK_H / 2.,
            WIDTH - 130.,
            &row.label,
            if selected { Face::S15 } else { Face::R15 },
            tint,
        );
        if now {
            c.icon(Icon::Speaker, WIDTH - 96., y + TRACK_H / 2., 15., accent);
        }
        let w = crate::text::width(Face::R13, &row.secondary);
        c.text_mid(
            WIDTH - 36. - w,
            y + TRACK_H / 2.,
            w + 2.,
            &row.secondary,
            Face::R13,
            color::MUTED,
        );
    }
    c.mark_moving(Moving::List {
        start: rows_start,
        end: c.draw.len(),
        top,
        bottom: top + ALBUM_ROWS as f32 * TRACK_H,
        row_h: TRACK_H,
        first,
    });
    if rows.len() > ALBUM_ROWS {
        let height = ALBUM_ROWS as f32 * TRACK_H - 8.;
        components::scroll_rail(c, top + 4., height, first, rows.len(), ALBUM_ROWS, accent);
    }
}
