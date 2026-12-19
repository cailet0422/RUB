use super::*;
use std::net::TcpListener;
use std::time::Duration;

fn with_session(origin: &str) -> Req {
    Req {
        origin: Some(media_url(origin).unwrap().origin()),
        cookies: vec![("/movie".into(), "fixture=one".into())],
        ..Req::default()
    }
}

#[test]
fn media_credentials_are_scoped_to_origin_and_path() {
    let req = with_session("https://example.test/movie");
    let good = media_url("https://example.test:443/movie/segment.ts").unwrap();
    let cookie = req.cookie_for(&good).unwrap();
    assert!(cookie.is_sensitive());
    assert_eq!(cookie, "fixture=one");
    for target in [
        "https://example.test/movies/part.ts",
        "https://example.test/movie/../other/part.ts",
        "https://example.test:8443/movie",
        "https://cdn.example.test/movie",
        "http://example.test/movie",
    ] {
        assert!(req.cookie_for(&media_url(target).unwrap()).is_none());
    }
    assert!(media_url("file:///movie").is_none());
    assert!(media_url("https://user@example.test/movie").is_none());
    assert!(media_url("https://rub.invalid/settings").is_none());
    assert!(media_url("https://RUB.INVALID./").is_none());
    assert!(media_url("http://addon.rub-extension.invalid/test").is_none());
    assert!(Req::default().cookie_for(&good).is_none());
}

fn serve(listener: TcpListener, responses: [String; 2]) -> std::thread::JoinHandle<Vec<String>> {
    std::thread::spawn(move || {
        let mut seen = Vec::new();
        for response in responses {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut request = String::new();
            for line in BufReader::new(&socket).lines() {
                let line = line.unwrap();
                if line.is_empty() {
                    break;
                }
                request.push_str(&line.to_ascii_lowercase());
                request.push('\n');
            }
            seen.push(request);
            write!(socket, "HTTP/1.1 {response}").unwrap();
        }
        seen
    })
}

#[test]
fn redirected_hls_uses_final_playlist_base_without_forwarding_credentials() {
    let first = TcpListener::bind("127.0.0.1:0").unwrap();
    let second = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", first.local_addr().unwrap());
    let cdn = format!("http://{}", second.local_addr().unwrap());
    let redirect = |url: String| {
        format!("302 Found\r\nConnection: close\r\nLocation: {url}\r\nContent-Length: 0\r\n\r\n")
    };
    let ok = |body: &str| {
        format!(
            "200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
    };
    let first = serve(
        first,
        [redirect(format!("{cdn}/media/index.m3u8")), ok("video")],
    );
    let second = serve(
        second,
        [
            ok("#EXTM3U\n#EXTINF:1,\nchild.ts\n"),
            redirect(format!("{origin}/movie/final.ts")),
        ],
    );
    let agent = ureq::Agent::config_builder()
        .proxy(None)
        .timeout_global(Some(Duration::from_secs(5)))
        .build()
        .into();
    let req = with_session(&origin);
    let playlist = get_playlist(&agent, &format!("{origin}/movie/master.m3u8"), &req).unwrap();
    let child = &playlist.segments[0].url;
    assert_eq!(child, &format!("{cdn}/media/child.ts"));
    assert_eq!(get_bytes(&agent, child, &req, None, 32).unwrap(), b"video");
    let first = first.join().unwrap();
    let second = second.join().unwrap();
    assert!(first[0].contains("cookie: fixture=one"));
    for request in [&first[1], &second[0], &second[1]] {
        assert!(!request.contains("cookie:"));
        assert!(!request.contains("referer:"));
    }
}
