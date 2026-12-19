use super::*;
use serde_json::json;
use std::os::unix::fs::PermissionsExt;

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("reborn-spotify-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn config() -> Config {
    Config {
        client_id: "0123456789abcdef0123456789abcdef".into(),
        redirect_uri: "https://example.github.io/Y2Reborn/spotify-callback.html".into(),
        device_name: "Y2".into(),
    }
}

/// A stand-in curl: records argv and stdin, answers a body and a status as curl's `-w` would.
fn fake_curl(root: &Path, reply: &str, status: u16) -> PathBuf {
    let script = root.join("curl");
    fs::write(root.join("reply"), format!("{reply}\n{status}")).unwrap();
    fs::write(
        &script,
        format!(
            "#!/bin/sh\necho \"$@\" > {r}/argv\ncat > {r}/stdin\ncat {r}/reply\n",
            r = root.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    script
}

fn client(root: &Path, curl: &Path) -> Client {
    Client {
        curl: curl.display().to_string(),
        ..Client::new(
            config(),
            Tokens {
                access: "ACCESSTOKEN".into(),
                refresh: "REFRESHTOKEN".into(),
                expires: u64::MAX,
                name: "Armo".into(),
            },
            tokens_path(root),
        )
    }
}

#[test]
fn config_needs_a_client_id_and_an_https_redirect() {
    let root = dir("config");
    let path = root.join("spotify.json");
    fs::write(
        &path,
        r#"{"client_id":"0123456789abcdef0123456789abcdef","redirect_uri":"https://a.b/c"}"#,
    )
    .unwrap();
    let c = config_at(&path).unwrap();
    assert_eq!(c.device_name, "Y2");
    fs::write(
        &path,
        r#"{"client_id":"short","redirect_uri":"https://a.b/c"}"#,
    )
    .unwrap();
    assert_eq!(config_at(&path), None);
    fs::write(
        &path,
        r#"{"client_id":"0123456789abcdef0123456789abcdef","redirect_uri":"http://a.b/c"}"#,
    )
    .unwrap();
    assert_eq!(config_at(&path), None);
    // A storage's Spotify/spotify.json is found.
    fs::create_dir_all(root.join("Spotify")).unwrap();
    fs::write(
        root.join(STORAGE_CONFIG),
        r#"{"client_id":"0123456789abcdef0123456789abcdef","redirect_uri":"https://a.b/c","device_name":"Pocket"}"#,
    )
    .unwrap();
    assert_eq!(
        super::config(std::slice::from_ref(&root))
            .unwrap()
            .device_name,
        "Pocket"
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn tokens_are_private_and_forgotten() {
    let root = dir("tokens");
    let path = tokens_path(&root);
    let t = Tokens {
        access: "a".into(),
        refresh: "r".into(),
        expires: 5,
        name: "n".into(),
    };
    save_tokens(&path, &t).unwrap();
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(load_tokens(&path), Some(t.clone()));
    assert_eq!(format!("{t:?}"), "Tokens { name: \"n\", .. }");
    forget_tokens(&path).unwrap();
    assert_eq!(load_tokens(&path), None);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn curl_config_quoting() {
    assert_eq!(quote(r#"a"b\c"#), r#""a\"b\\c""#);
    assert_eq!(quote("x\ny"), r#""x\ny""#);
    assert_eq!(form_encode("a b&c/ü"), "a%20b%26c%2F%C3%BC");
}

#[test]
fn the_token_travels_only_on_stdin() {
    let root = dir("stdin");
    let curl = fake_curl(&root, r#"{"display_name":"Armo"}"#, 200);
    let mut c = client(&root, &curl);
    assert_eq!(c.me().unwrap(), "Armo");
    let argv = fs::read_to_string(root.join("argv")).unwrap();
    let stdin = fs::read_to_string(root.join("stdin")).unwrap();
    assert!(!argv.contains("ACCESSTOKEN"));
    assert!(argv.contains("https://api.spotify.com/v1/me"));
    assert!(stdin.contains("header = \"Authorization: Bearer ACCESSTOKEN\""));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn errors_classify() {
    let root = dir("errors");
    let curl = fake_curl(
        &root,
        r#"{"error":{"status":403,"message":"Player command failed: Premium required"}}"#,
        403,
    );
    let mut c = client(&root, &curl);
    let e = c.pause().unwrap_err();
    assert_eq!(e.message(), "Playing needs Spotify Premium");
    fake_curl(&root, "", 401);
    // 401 twice: the renewal is refused too (fake answers 401 to it), so signed out.
    assert_eq!(c.pause().unwrap_err(), Error::SignedOut);
    // No answer at all is offline.
    fs::write(root.join("reply"), "").unwrap();
    assert!(matches!(c.me(), Err(Error::Offline(_))));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn play_sends_uris_or_a_context() {
    let root = dir("play");
    let curl = fake_curl(&root, "", 204);
    let mut c = client(&root, &curl);
    c.play("dev1", &["spotify:track:a".into()], None).unwrap();
    let stdin = fs::read_to_string(root.join("stdin")).unwrap();
    assert!(
        stdin.contains(r#"\"uris\":[\"spotify:track:a\"]"#),
        "{stdin}"
    );
    let argv = fs::read_to_string(root.join("argv")).unwrap();
    assert!(argv.contains("-X PUT"));
    assert!(argv.contains("/me/player/play?device_id=dev1"));
    c.play("dev1", &["spotify:track:b".into()], Some("spotify:album:x"))
        .unwrap();
    let stdin = fs::read_to_string(root.join("stdin")).unwrap();
    assert!(
        stdin.contains(r#"\"context_uri\":\"spotify:album:x\""#),
        "{stdin}"
    );
    assert!(stdin.contains(r#"\"uri\":\"spotify:track:b\""#), "{stdin}");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn rows_from_web_api_objects() {
    let t = json!({
        "uri":"spotify:track:1","id":"1","name":"Song","duration_ms":1000,
        "artists":[{"name":"A"},{"name":"B"}],
        "album":{"name":"Al","images":[
            {"url":"https://i/640","width":640},{"url":"https://i/300","width":300},
            {"url":"https://i/64","width":64}]}
    });
    let row = track(&t, None).unwrap();
    assert_eq!(row.summary(), "A, B · Al");
    assert_eq!(row.image, "https://i/64");
    // Local files and episodes are left out.
    assert!(track(&json!({"uri":"spotify:local:x","id":"x","name":"n"}), None).is_none());
    assert!(track(&json!(null), None).is_none());
    let p = json!({"uri":"spotify:playlist:p","id":"p","name":"Mix",
        "owner":{"display_name":"Me"},"items":{"total":12},"images":[]});
    assert_eq!(playlist(&p).unwrap().summary(), "Me · 12 songs");
    let old = json!({"uri":"spotify:playlist:p","id":"p","name":"Mix",
        "owner":{"display_name":"Me"},"tracks":{"total":1}});
    assert_eq!(playlist(&old).unwrap().extra, "1 song");
    let a = json!({"uri":"spotify:album:a","id":"a","name":"Al","total_tracks":9,
        "artists":[{"name":"A"}]});
    assert_eq!(album(&a).unwrap().summary(), "A · 9 songs");
}

#[test]
fn playlist_items_read_either_field_and_follow_pages() {
    let root = dir("pages");
    let curl = fake_curl(
        &root,
        r#"{"items":[{"item":{"uri":"spotify:track:1","id":"1","name":"One"}},
                     {"track":{"uri":"spotify:track:2","id":"2","name":"Two"}},
                     {"item":{"uri":"spotify:episode:3","id":"3","name":"Pod"}}],
            "next":null}"#,
        200,
    );
    let mut c = client(&root, &curl);
    let list = c
        .open(&SpotifyItem {
            kind: SpotifyKind::Playlist,
            id: "abc".into(),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(
        list.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(),
        ["One", "Two"]
    );
    // An id that could change the path is refused before any request.
    assert!(c
        .open(&SpotifyItem {
            kind: SpotifyKind::Album,
            id: "../me".into(),
            ..Default::default()
        })
        .is_err());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn authorize_address_and_state() {
    let url = authorize_url(&config(), "CH", "10.0.0.5-8898-xyz");
    assert!(url.starts_with("https://accounts.spotify.com/authorize?client_id=0123"));
    assert!(url.contains("code_challenge_method=S256&code_challenge=CH"));
    assert!(url.contains("state=10.0.0.5-8898-xyz"));
    assert!(url.contains("redirect_uri=https%3A%2F%2Fexample.github.io"));
    assert_eq!(
        signin::state_for(std::net::Ipv4Addr::new(10, 0, 0, 5), 8898, "n"),
        "10.0.0.5-8898-n"
    );
}

#[test]
fn sign_in_page_sends_the_phone_to_spotify_and_takes_the_code() {
    use std::io::{BufRead, BufReader, Write as _};
    let root = dir("signin");
    let curl = fake_curl(
        &root,
        r#"{"access_token":"AT","refresh_token":"RT","expires_in":3600}"#,
        200,
    );
    let s = SignIn::start_on(config(), curl.display().to_string(), 0).unwrap();
    let port: u16 = s
        .address
        .trim_end_matches('/')
        .rsplit(':')
        .next()
        .unwrap()
        .parse()
        .unwrap();
    let get = |path: &str| {
        let mut t = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(t, "GET {path} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
        let mut lines = vec![];
        for line in BufReader::new(t).lines() {
            lines.push(line.unwrap());
        }
        lines
    };
    let head = get("/");
    assert!(head[0].contains("302"));
    let location = head
        .iter()
        .find_map(|l| l.strip_prefix("Location: "))
        .unwrap()
        .to_owned();
    let state = location
        .split('&')
        .find_map(|p| p.strip_prefix("state="))
        .unwrap()
        .to_owned();
    // A wrong state is ignored.
    assert!(get("/callback?code=C&state=bad")[0].contains("404"));
    assert!(s.poll().is_none());
    let page = get(&format!("/callback?code=C&state={state}"));
    assert!(page[0].contains("200"));
    let mut tokens = None;
    for _ in 0..50 {
        if let Some(t) = s.poll() {
            tokens = Some(t);
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let tokens = tokens.unwrap().unwrap();
    assert_eq!(
        (tokens.access.as_str(), tokens.refresh.as_str()),
        ("AT", "RT")
    );
    let stdin = fs::read_to_string(root.join("stdin")).unwrap();
    assert!(stdin.contains("grant_type=authorization_code&code=C"));
    assert!(stdin.contains("code_verifier="));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn stream_turns_the_fifo_into_wav() {
    use std::io::Read as _;
    let root = dir("fifo");
    let path = root.join("spotify.pcm");
    let stream = Stream::start_at(path.clone()).unwrap();
    let mut reader = std::fs::File::from(stream.reader().try_clone_to_owned().unwrap());
    let mut head = [0u8; 44];
    reader.read_exact(&mut head).unwrap();
    assert_eq!(&head[0..4], b"RIFF");
    assert_eq!(u32::from_le_bytes(head[24..28].try_into().unwrap()), 44_100);
    // Two writers one after the other (two songs): one stream, nothing lost.
    for chunk in [&[1u8, 2, 3, 4][..], &[9, 9, 9, 9][..]] {
        let mut w = OpenOptions::new().write(true).open(&path).unwrap();
        w.write_all(chunk).unwrap();
        drop(w);
    }
    let mut data = [0u8; 8];
    reader.read_exact(&mut data).unwrap();
    assert_eq!(data, [1, 2, 3, 4, 9, 9, 9, 9]);
    drop(stream);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn speaker_link_page_takes_the_pasted_address_and_leaves_the_token() {
    use std::io::{BufRead, BufReader, Write as _};
    let root = dir("speaker");
    let curl = fake_curl(
        &root,
        r#"{"access_token":"SPEAKER","expires_in":3600}"#,
        200,
    );
    let cache = root.join("librespot");
    // SAFETY: tests touching REBORN_LIBRESPOT_DIR are this one only.
    unsafe { std::env::set_var("REBORN_LIBRESPOT_DIR", &cache) };
    let s = SignIn::start_with(None, true, curl.display().to_string(), 0).unwrap();
    assert!(s.speaker_only && s.speaker_pending() && !s.linked());
    let port: u16 = s
        .address
        .trim_end_matches('/')
        .rsplit(':')
        .next()
        .unwrap()
        .parse()
        .unwrap();
    let get = |path: &str| {
        let mut t = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(t, "GET {path} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
        BufReader::new(t)
            .lines()
            .map(|l| l.unwrap())
            .collect::<Vec<_>>()
            .join("\n")
    };
    let page = get("/");
    assert!(page.contains("Link the Y2 speaker"));
    let authorize = page
        .split("href=\"")
        .nth(1)
        .and_then(|r| r.split('"').next())
        .unwrap()
        .replace("&amp;", "&");
    assert!(authorize.contains(speaker::CLIENT_ID));
    let state = authorize
        .split('&')
        .find_map(|p| p.strip_prefix("state="))
        .unwrap()
        .to_owned();
    assert!(get("/link?url=nonsense%20here").contains("doesn"));
    assert!(!s.linked());
    let pasted = format!("http%3A%2F%2F127.0.0.1%3A8989%2Flogin%3Fcode%3DCODE%26state%3D{state}");
    assert!(get(&format!("/link?url={pasted}")).contains("Linked"));
    assert!(s.linked() && !s.speaker_pending());
    assert_eq!(
        fs::read_to_string(cache.join("link-token")).unwrap(),
        "SPEAKER"
    );
    let stdin = fs::read_to_string(root.join("stdin")).unwrap();
    assert!(stdin.contains("code=CODE"));
    assert!(stdin.contains(speaker::CLIENT_ID));
}

#[test]
fn search_reads_the_best_match_and_artists_of_any_kind() {
    let artist = serde_json::json!({
        "type": "artist", "uri": "spotify:artist:abc123", "id": "abc123", "name": "Mac DeMarco",
        "images": [{"url": "https://i.scdn.co/a", "width": 160}]
    });
    let item = any_kind(&artist).unwrap();
    assert_eq!(item.kind, SpotifyKind::Artist);
    assert_eq!(item.kind_summary(), "Artist");
    let album = serde_json::json!({
        "type": "album", "uri": "spotify:album:x1", "id": "x1", "name": "Salad Days",
        "total_tracks": 11, "artists": [{"name": "Mac DeMarco"}], "images": []
    });
    let item = any_kind(&album).unwrap();
    assert_eq!(item.kind_summary(), "Album · Mac DeMarco");
    assert!(
        any_kind(&serde_json::json!({"type": "show", "uri": "u", "id": "i", "name": "n"}))
            .is_none()
    );
}
