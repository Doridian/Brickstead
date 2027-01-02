//! Whoever isn't let in, or is sent off, hears why.

use super::*;

/// Browsers forget what they have yet to read once they're hung up on. But
/// who never hangs up isn't waited for.
#[test]
fn whoever_is_sent_away_has_a_moment_to_read_why() {
    let mut h = host(Some(Accept::Keys));
    h.door.set_password(Some("open sesame".into()));
    let knowing = |name: &str, password: &str| Login {
        password: Some(password.into()),
        ..login(name)
    };
    let guests = [
        (login("Ann"), Verdict::NeedsPassword),
        (knowing("Bob", "sesame"), Verdict::WrongPassword),
        (
            knowing("Cat", "open sesame"),
            Verdict::Refused("the server is full".into()),
        ),
    ];
    h.server.max_players = 0;
    for (guest, why) in guests {
        let target = h.target();
        let asked = h.rt.spawn(async move {
            let mut r = reach(&target).await.unwrap();
            let (key, name) = (&guest.identity, &guest.name);
            let mut proof = r.knock.prove(&r.hello, key, name, None);
            let password = guest.password.as_deref();
            proof.password = password.map(|p| r.knock.knows(&r.hello, &proof.key, p));
            say(&mut r.send, &proof).await.unwrap();
            r
        });
        let since = Instant::now();
        // (On a busy machine it's a while till the game hears of them.)
        while !h.serve_requests() {
            assert!(since.elapsed() < ANSWERED, "{why:?}: never asked");
            std::thread::sleep(Duration::from_millis(2));
        }
        let answered = Instant::now();
        while !asked.is_finished() || answered.elapsed() < FAREWELL / 4 {
            h.serve_requests();
            std::thread::sleep(Duration::from_millis(2));
        }
        let mut r = h.rt.block_on(asked).unwrap();
        h.rt.block_on(async {
            let now = tokio::time::timeout(Duration::ZERO, r.connection.closed()).await;
            assert!(now.is_err(), "hung up on before {why:?} was read");
            assert_eq!(hear(&mut r.recv).await.unwrap(), Some(why));
            let end = tokio::time::timeout(2 * FAREWELL, r.connection.closed()).await;
            assert!(end.is_ok(), "still there");
        });
    }
    // (The last one's turn ends just before they're hung up on.)
    assert!(h.door.from.lock().unwrap().is_empty());
}

/// Nor are those of another version, who hear that first of all.
#[test]
fn other_versions_have_a_moment_to_read_ours() {
    let h = host(Some(Accept::Keys));
    h.rt.block_on(async {
        let config = ClientConfig::builder().with_bind_default();
        let config = config.with_no_cert_validation().build();
        let endpoint = wtransport::Endpoint::client(config).unwrap();
        let connection = endpoint.connect(&h.target().url).await.unwrap();
        let (mut send, mut recv) = connection.open_bi().await.unwrap().await.unwrap();
        let mut old = auth::prelude();
        old[4] ^= 1;
        send.write_all(&old).await.unwrap();
        let gone = tokio::time::timeout(FAREWELL / 4, connection.closed()).await;
        assert!(gone.is_err(), "hung up on before it was read");
        let mut ours = [0; auth::PRELUDE];
        recv.read_exact(&mut ours).await.unwrap();
        assert_eq!(ours, auth::prelude());
    });
}

#[test]
fn whoever_is_kicked_has_a_moment_to_read_why() {
    let mut h = host(Some(Accept::Keys));
    let mut r = h.join_barely("Slow");
    h.server.close("that's all");
    h.server.tick();
    h.rt.block_on(async {
        let gone = tokio::time::timeout(FAREWELL / 4, r.connection.closed()).await;
        assert!(gone.is_err(), "hung up on before it was read");
        while hear_any(&mut r.recv).await != ServerMsg::Kicked("that's all".into()) {}
    });
}

async fn hear_any(recv: &mut RecvStream) -> ServerMsg {
    let body = read_frame(recv, ServerMsg::most).await.unwrap();
    protocol::from_wire(&body.expect("more to come")).unwrap()
}

/// However long the game takes over something else, and not let in when
/// it's done with that.
#[test]
fn whoever_the_game_is_too_busy_for_is_told_so() {
    let mut h = host(Some(Accept::Keys));
    let since = Instant::now();
    let err = h.rt.block_on(connect(&h.target(), &login("Ann")));
    let err = err.err().unwrap().to_string();
    assert!(err.contains("too busy"), "{err}");
    assert!(since.elapsed() < HANDSHAKE_TIME, "{:?}", since.elapsed());
    h.serve_requests();
    assert_eq!(h.server.players(), 0);
    // And when it's over.
    drop(std::mem::replace(&mut h.requests, mpsc::channel().1));
    let err = h.rt.block_on(connect(&h.target(), &login("Ann")));
    let err = err.err().unwrap().to_string();
    assert!(err.contains("stopping"), "{err}");
}
