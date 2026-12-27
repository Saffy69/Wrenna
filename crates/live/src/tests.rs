use super::*;

const LIMIT: Duration = Duration::from_secs(10);

pub(crate) async fn pair(host: &mut Host) -> (Peer, Peer) {
    let invite = Invite::parse(&host.invite().expose()).unwrap();
    timeout(LIMIT, async {
        tokio::try_join!(host.accept(), Peer::connect(&invite))
    })
    .await
    .unwrap()
    .unwrap()
}

#[tokio::test]
async fn lan_round_trip_multiple_guests_and_shutdown() {
    let mut host = Host::bind(Uuid::new_v4(), Mode::Lan).await.unwrap();
    assert_eq!(host.invite().mode(), Mode::Lan);
    let (first, guest1) = pair(&mut host).await;
    let (second, guest2) = pair(&mut host).await;
    let (mut tx1, mut rx1) = first.split();
    let (mut tx2, mut rx2) = second.split();
    let (mut writer1, mut reader1) = guest1.split();
    let (mut writer2, mut reader2) = guest2.split();

    timeout(LIMIT, async {
        writer1.send(b"first").await.unwrap();
        writer2.send(b"second").await.unwrap();
        assert_eq!(rx1.recv().await.unwrap(), b"first");
        assert_eq!(rx2.recv().await.unwrap(), b"second");
        tx2.send(b"reply").await.unwrap();
        assert_eq!(reader2.recv().await.unwrap(), b"reply");
        let payload = vec![42; 3 * 1024 * 1024];
        let ((), received) = tokio::try_join!(tx1.send(&payload), reader1.recv()).unwrap();
        assert_eq!(received, payload);
        drop(writer1);
        drop(reader1);
        assert_eq!(rx1.recv().await, Err(Error::Closed));
        drop(host);
        assert_eq!(reader2.recv().await, Err(Error::Closed));
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn invalid_guests_do_not_interrupt_accept_and_old_invites_expire() {
    let session = Uuid::new_v4();
    let mut host = Host::bind(session, Mode::Lan).await.unwrap();
    let old = host.invite().clone();
    let mut wrong_secret = old.clone();
    wrong_secret.secret = Uuid::new_v4();
    let mut wrong_session = Invite::new(Uuid::new_v4(), Mode::Lan, old.addr.clone()).unwrap();
    wrong_session.secret = old.secret;
    for invalid in [wrong_secret, wrong_session] {
        timeout(LIMIT, async {
            tokio::select! {
                _ = host.accept() => panic!("unauthorized guest admitted"),
                result = Peer::connect(&invalid) => assert!(matches!(result, Err(Error::Rejected))),
            }
        })
        .await
        .unwrap();
    }
    let (_peer, guest) = pair(&mut host).await;
    host.close().await;
    let (_tx, mut rx) = guest.split();
    assert_eq!(timeout(LIMIT, rx.recv()).await.unwrap(), Err(Error::Closed));
    let resumed = Host::bind(session, Mode::Lan).await.unwrap();
    assert_ne!(old.addr.id, resumed.invite().addr.id);
    assert!(old.secret != resumed.invite().secret);
    resumed.close().await;
}

#[tokio::test]
async fn stalled_handshake_does_not_block_loopback_guest() {
    let mut host = Host::bind(Uuid::new_v4(), Mode::Lan).await.unwrap();
    let mut invite = host.invite().clone();
    let bound = *invite.addr.ip_addrs().next().unwrap();
    let localhost = if bound.is_ipv4() {
        std::net::Ipv4Addr::LOCALHOST.into()
    } else {
        std::net::Ipv6Addr::LOCALHOST.into()
    };
    invite.addr = iroh::EndpointAddr::new(invite.addr.id)
        .with_ip_addr(std::net::SocketAddr::new(localhost, bound.port()));
    let invite = Invite::parse(&invite.expose()).unwrap();

    let stalled = bind(Mode::Lan, false).await.unwrap();
    timeout(Duration::from_secs(5), async {
        let _connection = tokio::select! {
            _ = host.accept() => panic!("guest admitted without credentials"),
            result = stalled.endpoint.connect(invite.addr.clone(), ALPN) => result.unwrap(),
        };
        let (_guest, _accepted) = tokio::try_join!(Peer::connect(&invite), host.accept()).unwrap();
        assert_eq!(host.pending.len(), 1);
    })
    .await
    .unwrap();
}
