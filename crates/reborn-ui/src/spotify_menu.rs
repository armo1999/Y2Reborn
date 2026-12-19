//! Holding Select on a Spotify song (Add to Queue, Like, Go to Album, Go to Artist), and Now
//! Playing's options while Spotify plays here.
use crate::*;
use reborn_core::spotify::{SpotifyItem, SpotifyRequest, SPOTIFY_URL};

impl Ui {
    /// The Spotify song a list row stands for.
    fn spotify_song(&self, key: &str) -> Option<&SpotifyItem> {
        let at = |prefix: &str| key.strip_prefix(prefix)?.parse::<usize>().ok();
        let s = &self.spotify;
        let item = if let Some(i) = at("spotify_item:") {
            s.items.get(i)
        } else if let Some(i) = at("spotify_track:") {
            s.tracks.get(i)
        } else if let Some(i) = at("spotify_artist_song:") {
            s.artist.get(i)
        } else {
            None
        };
        item.filter(|i| i.is_track())
    }

    pub(crate) fn spotify_plays(m: &AppModel) -> bool {
        m.current()
            .is_some_and(|t| t.is_radio() && t.path.as_os_str() == SPOTIFY_URL)
    }

    fn like_row(&self, song: &SpotifyItem, key: &str) -> Item {
        if self.spotify.liked.contains(&song.uri) {
            Item::new("Remove from Liked Songs", key)
        } else {
            Item::new("Add to Liked Songs", key)
        }
    }

    /// A Spotify song row's menu; None for any other row.
    pub(crate) fn spotify_song_rows(&self, m: &AppModel, key: &str) -> Option<Vec<Item>> {
        if !matches!(
            m.screen,
            Screen::SpotifyList | Screen::SpotifyTracks | Screen::SpotifyArtist
        ) {
            return None;
        }
        let song = self.spotify_song(key)?;
        let mut rows = vec![
            Item::new("Add to Queue", "spotify_ctx_queue"),
            self.like_row(song, "spotify_ctx_like"),
        ];
        // Not from the album or artist already open.
        let on_album = m.screen == Screen::SpotifyTracks
            && self
                .spotify
                .opened
                .as_ref()
                .is_some_and(|o| o.id == song.album_id);
        if !song.album_id.is_empty() && !on_album {
            rows.push(Item::new("Go to Album", "spotify_ctx_album"));
        }
        if !song.artist_id.is_empty() && m.screen != Screen::SpotifyArtist {
            rows.push(Item::new("Go to Artist", "spotify_ctx_artist"));
        }
        Some(rows)
    }

    /// Now Playing's options while Spotify plays.
    pub(crate) fn spotify_playing_rows(&self) -> Vec<Item> {
        let s = &self.spotify;
        let mut rows = vec![];
        if let Some(song) = &s.playing {
            rows.push(self.like_row(song, "spotify_np_like"));
        }
        rows.push(
            Item::new("Shuffle", "spotify_shuffle_toggle").with_secondary(if s.shuffle {
                "On"
            } else {
                "Off"
            }),
        );
        rows.push(Item::new("Repeat", "spotify_repeat").with_secondary(s.repeat.label()));
        if let Some(song) = &s.playing {
            if !song.album_id.is_empty() {
                rows.push(Item::new("Go to Album", "spotify_np_album"));
            }
            if !song.artist_id.is_empty() {
                rows.push(Item::new("Go to Artist", "spotify_np_artist"));
            }
        }
        rows.push(Item::new("Stop Spotify", "radio_stop"));
        rows
    }

    fn spotify_go_album(&mut self, m: &mut AppModel, song: &SpotifyItem) -> Effect {
        let Some(album) = song.album_item() else {
            return Effect::None;
        };
        let title = album.name.clone();
        self.spotify.opened = Some(album);
        self.spotify.tracks.clear();
        self.spotify.loading = true;
        self.spotify.error = None;
        self.spotify.last_request = Some(SpotifyRequest::Open(0));
        Self::go(m, Screen::SpotifyTracks, &title);
        Effect::Spotify(SpotifyRequest::Open(0))
    }

    fn spotify_go_artist(&mut self, m: &mut AppModel, song: &SpotifyItem) -> Effect {
        let Some(artist) = song.artist_item() else {
            return Effect::None;
        };
        let title = artist.name.clone();
        self.spotify.artist.clear();
        self.spotify.loading = true;
        self.spotify.error = None;
        let request = SpotifyRequest::GoArtist(artist);
        self.spotify.last_request = Some(request.clone());
        Self::go(m, Screen::SpotifyArtist, &title);
        Effect::Spotify(request)
    }

    fn spotify_like(&mut self, song: SpotifyItem) -> Effect {
        let like = !self.spotify.liked.contains(&song.uri);
        if like {
            self.spotify.liked.insert(song.uri.clone());
        } else {
            self.spotify.liked.remove(&song.uri);
        }
        self.flash(if like {
            "Added to Liked Songs"
        } else {
            "Removed from Liked Songs"
        });
        Effect::Spotify(SpotifyRequest::Like(song, like))
    }

    /// A Spotify menu row chosen; None for rows that aren't Spotify's.
    pub(crate) fn spotify_menu_action(
        &mut self,
        m: &mut AppModel,
        source_key: &str,
        menu_key: &str,
    ) -> Option<Effect> {
        if !menu_key.starts_with("spotify_") {
            return None;
        }
        let song = if menu_key.starts_with("spotify_np_") {
            self.spotify.playing.clone()
        } else {
            self.spotify_song(source_key).cloned()
        };
        Self::close_modal(m);
        Some(match (menu_key, song) {
            ("spotify_shuffle_toggle" | "spotify_repeat", _) => self.spotify_select(m, menu_key),
            ("spotify_ctx_queue", Some(song)) => {
                self.flash("Added to the queue");
                Effect::Spotify(SpotifyRequest::Queue(song))
            }
            ("spotify_ctx_like" | "spotify_np_like", Some(song)) => self.spotify_like(song),
            ("spotify_ctx_album" | "spotify_np_album", Some(song)) => {
                self.spotify_go_album(m, &song)
            }
            ("spotify_ctx_artist" | "spotify_np_artist", Some(song)) => {
                self.spotify_go_artist(m, &song)
            }
            _ => Effect::None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reborn_core::spotify::SpotifyKind;

    fn song(name: &str, album: &str, artist: &str) -> SpotifyItem {
        SpotifyItem {
            kind: SpotifyKind::Track,
            uri: format!("spotify:track:{name}"),
            id: name.into(),
            name: name.into(),
            extra: album.into(),
            artist: artist.into(),
            album_id: album.into(),
            artist_id: artist.into(),
            ..Default::default()
        }
    }

    #[test]
    fn holding_select_on_a_song_offers_queue_like_and_go_to() {
        let mut ui = Ui::default();
        let mut m = AppModel {
            screen: Screen::SpotifyList,
            ..Default::default()
        };
        ui.spotify.items = vec![song("a", "Blonde", "Frank")];
        let keys = |ui: &Ui, m: &AppModel| -> Vec<String> {
            ui.spotify_song_rows(m, "spotify_item:0")
                .unwrap()
                .into_iter()
                .map(|r| r.label)
                .collect()
        };
        assert_eq!(
            keys(&ui, &m),
            [
                "Add to Queue",
                "Add to Liked Songs",
                "Go to Album",
                "Go to Artist"
            ]
        );
        // Like: the row turns to Remove, and Spotify is asked.
        m.navigation.context_key = Some("spotify_item:0".into());
        let effect = ui.spotify_menu_action(&mut m, "spotify_item:0", "spotify_ctx_like");
        assert!(matches!(
            effect,
            Some(Effect::Spotify(SpotifyRequest::Like(_, true)))
        ));
        assert_eq!(keys(&ui, &m)[1], "Remove from Liked Songs");
        // Go to Album opens the album's songs.
        let effect = ui.spotify_menu_action(&mut m, "spotify_item:0", "spotify_ctx_album");
        assert!(matches!(
            effect,
            Some(Effect::Spotify(SpotifyRequest::Open(0)))
        ));
        assert_eq!(m.screen, Screen::SpotifyTracks);
        assert_eq!(
            ui.spotify.opened.as_ref().unwrap().uri,
            "spotify:album:Blonde"
        );
    }

    #[test]
    fn a_letter_jump_goes_to_the_next_and_back_to_this_letters_first_row() {
        let letters = ['A', 'A', 'B', 'D', 'D', 'D'];
        assert_eq!(crate::actions::letter_jump_in(&letters, 0, true), Some(2));
        assert_eq!(crate::actions::letter_jump_in(&letters, 4, false), Some(3));
        assert_eq!(crate::actions::letter_jump_in(&letters, 3, false), Some(2));
        assert_eq!(crate::actions::letter_jump_in(&letters, 5, true), Some(5));
    }
}
