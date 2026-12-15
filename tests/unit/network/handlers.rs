//! Unit tests for server message dispatch and chess invite/accept/decline/move/sync handling

use mate::chess::{Board, Color, Move as ChessMove};
use mate::messages::chess::{
    generate_game_id, hash_board_state, GameAccept, GameDecline, GameInvite, Move,
};
use mate::messages::Message;
use mate::network::{dispatch, HandlerError};
use mate::storage::models::{GameStatus, PlayerColor};
use mate::Database;
use std::sync::Arc;

fn test_db() -> Arc<Database> {
    let temp_dir = tempfile::TempDir::new().expect("temp dir");
    let db_path = temp_dir.path().join("handlers.sqlite");
    let database =
        Database::new_with_path("test-peer-handlers", &db_path).expect("create test database");
    // Keep DB files alive for the duration of each test process section.
    std::mem::forget(temp_dir);
    Arc::new(database)
}

fn seed_pending_invite(db: &Database, peer_id: &str, suggested: Option<Color>) -> String {
    let game_id = generate_game_id();
    let invite = Message::new_game_invite(game_id.clone(), suggested);
    dispatch(db, peer_id, invite)
        .expect("invite dispatch")
        .expect("invite reply");
    game_id
}

fn seed_active_game(db: &Database, peer_id: &str) -> String {
    let game_id = seed_pending_invite(db, peer_id, Some(Color::White));
    let accept = Message::new_game_accept(game_id.clone(), Color::White);
    dispatch(db, peer_id, accept)
        .expect("accept dispatch")
        .expect("accept reply");
    game_id
}

fn sample_move(game_id: String) -> Message {
    let mut board = Board::new();
    let mv = ChessMove::from_str_with_color("e2e4", board.active_color()).unwrap();
    board.make_move(mv).unwrap();
    let board_hash = hash_board_state(&board);
    Message::new_move(game_id, 1, "e2e4".to_string(), board_hash)
}

#[test]
fn dispatch_ping_echoes() {
    let db = test_db();
    let ping = Message::new_ping(42, "hello".to_string());

    let result = dispatch(db.as_ref(), "peer-a", ping).expect("dispatch should succeed");
    let response = result.expect("Ping should produce a reply");

    assert!(response.is_ping());
    assert_eq!(response.get_nonce(), 42);
    assert_eq!(response.get_payload(), "hello");
}

#[test]
fn dispatch_pong_returns_no_reply() {
    let db = test_db();
    let pong = Message::new_pong(7, "unexpected".to_string());

    let result = dispatch(db.as_ref(), "peer-a", pong).expect("dispatch should succeed");
    assert!(
        result.is_none(),
        "unexpected Pong should not produce a reply"
    );
}

#[test]
fn dispatch_valid_game_invite_echoes_and_persists_pending() {
    let db = test_db();
    let game_id = generate_game_id();
    let invite = Message::new_game_invite(game_id.clone(), Some(Color::White));

    let result = dispatch(db.as_ref(), "peer-a", invite).expect("dispatch should succeed");
    let response = result.expect("GameInvite should produce a reply");

    match response {
        Message::GameInvite(echo) => {
            assert_eq!(echo.game_id, game_id);
            assert_eq!(echo.suggested_color, Some(Color::White));
        }
        other => panic!("expected GameInvite echo, got {other:?}"),
    }

    let game = db.get_game(&game_id).expect("pending game should exist");
    assert_eq!(game.id, game_id);
    assert_eq!(game.opponent_peer_id, "peer-a");
    assert_eq!(game.my_color, PlayerColor::White);
    assert_eq!(game.status, GameStatus::Pending);

    let messages = db.get_messages_for_game(&game_id).expect("messages");
    let invite_msg = messages
        .iter()
        .find(|m| m.message_type == "GameInvite")
        .expect("GameInvite message row");
    assert_eq!(invite_msg.sender_peer_id, "peer-a");
    let parsed: GameInvite =
        serde_json::from_str(&invite_msg.content).expect("parse stored invite");
    assert_eq!(parsed.game_id, game_id);
    assert_eq!(parsed.suggested_color, Some(Color::White));
}

#[test]
fn dispatch_game_invite_with_reply_to_stamps_dial_address() {
    let db = test_db();
    let game_id = generate_game_id();
    let invite = Message::GameInvite(
        GameInvite::new(game_id.clone(), Some(Color::Black)).with_reply_to("127.0.0.1:9000"),
    );

    let result = dispatch(db.as_ref(), "peer-a", invite).expect("dispatch should succeed");
    assert!(matches!(result, Some(Message::GameInvite(_))));

    let game = db.get_game(&game_id).expect("pending game should exist");
    assert_eq!(game.opponent_peer_id, "peer-a");
    assert_eq!(
        game.metadata,
        Some(serde_json::json!({ "dial_address": "127.0.0.1:9000" }))
    );
}

#[test]
fn dispatch_game_invite_without_reply_to_leaves_metadata_none() {
    let db = test_db();
    let game_id = generate_game_id();
    let invite = Message::new_game_invite(game_id.clone(), Some(Color::White));

    dispatch(db.as_ref(), "peer-a", invite)
        .expect("dispatch")
        .expect("reply");

    let game = db.get_game(&game_id).expect("pending game should exist");
    assert!(game.metadata.is_none());
}

#[test]
fn dispatch_game_invite_color_conventions() {
    let db = test_db();

    let white_id = generate_game_id();
    dispatch(
        db.as_ref(),
        "peer-a",
        Message::new_game_invite(white_id.clone(), Some(Color::White)),
    )
    .expect("dispatch")
    .expect("reply");
    assert_eq!(db.get_game(&white_id).unwrap().my_color, PlayerColor::White);

    let black_id = generate_game_id();
    dispatch(
        db.as_ref(),
        "peer-a",
        Message::new_game_invite(black_id.clone(), Some(Color::Black)),
    )
    .expect("dispatch")
    .expect("reply");
    assert_eq!(db.get_game(&black_id).unwrap().my_color, PlayerColor::Black);

    let none_id = generate_game_id();
    dispatch(
        db.as_ref(),
        "peer-a",
        Message::new_game_invite(none_id.clone(), None),
    )
    .expect("dispatch")
    .expect("reply");
    assert_eq!(
        db.get_game(&none_id).unwrap().my_color,
        PlayerColor::White,
        "absent suggested_color uses provisional White"
    );
}

#[test]
fn dispatch_game_invite_idempotent_for_same_peer() {
    let db = test_db();
    let game_id = generate_game_id();
    let invite = Message::new_game_invite(game_id.clone(), Some(Color::Black));

    let first = dispatch(db.as_ref(), "peer-a", invite.clone()).expect("first");
    assert!(matches!(first, Some(Message::GameInvite(_))));

    let second = dispatch(db.as_ref(), "peer-a", invite).expect("second");
    assert!(
        matches!(second, Some(Message::GameInvite(_))),
        "duplicate invite from same peer should echo"
    );

    let games = db.get_games_by_status(GameStatus::Pending).expect("games");
    let matching: Vec<_> = games.into_iter().filter(|g| g.id == game_id).collect();
    assert_eq!(matching.len(), 1, "still exactly one game row");

    let messages = db.get_messages_for_game(&game_id).expect("messages");
    let invite_count = messages
        .iter()
        .filter(|m| m.message_type == "GameInvite")
        .count();
    assert_eq!(
        invite_count, 1,
        "idempotent retry should not duplicate invite message"
    );
}

#[test]
fn dispatch_game_invite_conflict_different_peer_declines() {
    let db = test_db();
    let game_id = generate_game_id();
    let invite = Message::new_game_invite(game_id.clone(), Some(Color::White));

    dispatch(db.as_ref(), "peer-a", invite.clone())
        .expect("first")
        .expect("echo");

    let conflict = dispatch(db.as_ref(), "peer-b", invite).expect("conflict dispatch");
    match conflict {
        Some(Message::GameDecline(decline)) => {
            assert_eq!(decline.game_id, game_id);
            assert!(decline.reason.is_some());
        }
        other => panic!("expected GameDecline, got {other:?}"),
    }

    let game = db.get_game(&game_id).expect("original game");
    assert_eq!(game.opponent_peer_id, "peer-a");
    assert_eq!(game.status, GameStatus::Pending);
}

#[test]
fn dispatch_game_invite_on_active_same_peer_declines() {
    let db = test_db();
    let game_id = seed_active_game(db.as_ref(), "peer-a");
    let invite = Message::new_game_invite(game_id.clone(), Some(Color::White));

    let result = dispatch(db.as_ref(), "peer-a", invite).expect("dispatch");
    match result {
        Some(Message::GameDecline(decline)) => {
            assert_eq!(decline.game_id, game_id);
            assert!(
                decline
                    .reason
                    .as_deref()
                    .is_some_and(|r| r.contains("already exists")),
                "decline should explain non-pending status, got {:?}",
                decline.reason
            );
        }
        other => panic!("expected GameDecline, got {other:?}"),
    }

    let game = db.get_game(&game_id).expect("game");
    assert_eq!(game.status, GameStatus::Active);

    let messages = db.get_messages_for_game(&game_id).expect("messages");
    let invite_count = messages
        .iter()
        .filter(|m| m.message_type == "GameInvite")
        .count();
    assert_eq!(invite_count, 1, "must not store an extra invite row");
}

#[test]
fn dispatch_invalid_game_invite_soft_rejects_with_decline() {
    let db = test_db();
    let invite = Message::new_game_invite("not-a-uuid".to_string(), None);

    let result = dispatch(db.as_ref(), "peer-a", invite).expect("validation soft-fails as Ok");
    match result {
        Some(Message::GameDecline(decline)) => {
            assert_eq!(decline.game_id, "not-a-uuid");
            assert!(
                decline
                    .reason
                    .as_deref()
                    .is_some_and(|r| r.contains("validation failed")),
                "decline should explain validation failure"
            );
        }
        other => panic!("invalid invite should GameDecline, got {other:?}"),
    }
    assert!(
        db.get_game("not-a-uuid").is_err(),
        "invalid invite must not create a game row"
    );
}

#[test]
fn dispatch_game_accept_activates_and_sets_opposite_color() {
    let db = test_db();
    let game_id = seed_pending_invite(db.as_ref(), "peer-a", Some(Color::White));

    let accept = Message::new_game_accept(game_id.clone(), Color::White);
    let result = dispatch(db.as_ref(), "peer-a", accept).expect("accept dispatch");
    let response = result.expect("GameAccept should produce a reply");

    match response {
        Message::GameAccept(echo) => {
            assert_eq!(echo.game_id, game_id);
            assert_eq!(echo.accepted_color, Color::White);
        }
        other => panic!("expected GameAccept echo, got {other:?}"),
    }

    let game = db.get_game(&game_id).expect("game");
    assert_eq!(game.status, GameStatus::Active);
    assert_eq!(
        game.my_color,
        PlayerColor::Black,
        "receiver takes opposite of accepted_color"
    );

    let messages = db.get_messages_for_game(&game_id).expect("messages");
    let accept_msg = messages
        .iter()
        .find(|m| m.message_type == "GameAccept")
        .expect("GameAccept message row");
    assert_eq!(accept_msg.sender_peer_id, "peer-a");
    let parsed: GameAccept =
        serde_json::from_str(&accept_msg.content).expect("parse stored accept");
    assert_eq!(parsed.game_id, game_id);
    assert_eq!(parsed.accepted_color, Color::White);
}

#[test]
fn dispatch_game_accept_idempotent_for_same_peer() {
    let db = test_db();
    let game_id = seed_pending_invite(db.as_ref(), "peer-a", Some(Color::Black));
    let accept = Message::new_game_accept(game_id.clone(), Color::Black);

    let first = dispatch(db.as_ref(), "peer-a", accept.clone()).expect("first");
    assert!(matches!(first, Some(Message::GameAccept(_))));

    let second = dispatch(db.as_ref(), "peer-a", accept).expect("second");
    assert!(
        matches!(second, Some(Message::GameAccept(_))),
        "duplicate accept from same peer should echo"
    );

    let game = db.get_game(&game_id).expect("game");
    assert_eq!(game.status, GameStatus::Active);

    let messages = db.get_messages_for_game(&game_id).expect("messages");
    let accept_count = messages
        .iter()
        .filter(|m| m.message_type == "GameAccept")
        .count();
    assert_eq!(
        accept_count, 1,
        "idempotent retry should not duplicate accept message"
    );
}

#[test]
fn dispatch_game_accept_wrong_peer_declines() {
    let db = test_db();
    let game_id = seed_pending_invite(db.as_ref(), "peer-a", Some(Color::White));

    let result = dispatch(
        db.as_ref(),
        "peer-b",
        Message::new_game_accept(game_id.clone(), Color::White),
    )
    .expect("dispatch");
    match result {
        Some(Message::GameDecline(decline)) => {
            assert_eq!(decline.game_id, game_id);
            assert!(decline.reason.is_some());
        }
        other => panic!("expected GameDecline, got {other:?}"),
    }

    let game = db.get_game(&game_id).expect("game");
    assert_eq!(game.status, GameStatus::Pending);
}

#[test]
fn dispatch_game_accept_unknown_game_declines() {
    let db = test_db();
    let game_id = generate_game_id();

    let result = dispatch(
        db.as_ref(),
        "peer-a",
        Message::new_game_accept(game_id.clone(), Color::White),
    )
    .expect("dispatch");
    match result {
        Some(Message::GameDecline(decline)) => {
            assert_eq!(decline.game_id, game_id);
            assert!(
                decline
                    .reason
                    .as_deref()
                    .is_some_and(|r| r.contains("not found")),
                "decline should explain missing game"
            );
        }
        other => panic!("expected GameDecline, got {other:?}"),
    }
}

#[test]
fn dispatch_game_accept_non_pending_declines() {
    let db = test_db();
    let game_id = seed_pending_invite(db.as_ref(), "peer-a", Some(Color::White));
    db.update_game_status(&game_id, GameStatus::Abandoned)
        .expect("abandon");

    let result = dispatch(
        db.as_ref(),
        "peer-a",
        Message::new_game_accept(game_id.clone(), Color::White),
    )
    .expect("dispatch");
    match result {
        Some(Message::GameDecline(decline)) => {
            assert_eq!(decline.game_id, game_id);
            assert!(decline.reason.is_some());
        }
        other => panic!("expected GameDecline, got {other:?}"),
    }

    let game = db.get_game(&game_id).expect("game");
    assert_eq!(game.status, GameStatus::Abandoned);
}

#[test]
fn dispatch_invalid_game_accept_soft_rejects_with_decline() {
    let db = test_db();
    let accept = Message::new_game_accept("not-a-uuid".to_string(), Color::White);

    let result = dispatch(db.as_ref(), "peer-a", accept).expect("validation soft-fails as Ok");
    match result {
        Some(Message::GameDecline(decline)) => {
            assert_eq!(decline.game_id, "not-a-uuid");
            assert!(
                decline
                    .reason
                    .as_deref()
                    .is_some_and(|r| r.contains("validation failed")),
                "decline should explain validation failure"
            );
        }
        other => panic!("invalid accept should GameDecline, got {other:?}"),
    }
}

#[test]
fn dispatch_game_decline_abandons_and_echoes() {
    let db = test_db();
    let game_id = seed_pending_invite(db.as_ref(), "peer-a", Some(Color::White));

    let decline = Message::new_game_decline(game_id.clone(), Some("busy".to_string()));
    let result = dispatch(db.as_ref(), "peer-a", decline).expect("decline dispatch");
    let response = result.expect("GameDecline should produce a reply");

    match response {
        Message::GameDecline(echo) => {
            assert_eq!(echo.game_id, game_id);
            assert_eq!(echo.reason.as_deref(), Some("busy"));
        }
        other => panic!("expected GameDecline echo, got {other:?}"),
    }

    let game = db.get_game(&game_id).expect("game");
    assert_eq!(game.status, GameStatus::Abandoned);

    let messages = db.get_messages_for_game(&game_id).expect("messages");
    let decline_msg = messages
        .iter()
        .find(|m| m.message_type == "GameDecline")
        .expect("GameDecline message row");
    assert_eq!(decline_msg.sender_peer_id, "peer-a");
    let parsed: GameDecline =
        serde_json::from_str(&decline_msg.content).expect("parse stored decline");
    assert_eq!(parsed.game_id, game_id);
    assert_eq!(parsed.reason.as_deref(), Some("busy"));
}

#[test]
fn dispatch_game_decline_idempotent_for_same_peer() {
    let db = test_db();
    let game_id = seed_pending_invite(db.as_ref(), "peer-a", Some(Color::Black));
    let decline = Message::new_game_decline(game_id.clone(), Some("nope".to_string()));

    let first = dispatch(db.as_ref(), "peer-a", decline.clone()).expect("first");
    assert!(matches!(first, Some(Message::GameDecline(_))));

    let second = dispatch(db.as_ref(), "peer-a", decline).expect("second");
    assert!(
        matches!(second, Some(Message::GameDecline(_))),
        "duplicate decline from same peer should echo"
    );

    let game = db.get_game(&game_id).expect("game");
    assert_eq!(game.status, GameStatus::Abandoned);

    let messages = db.get_messages_for_game(&game_id).expect("messages");
    let decline_count = messages
        .iter()
        .filter(|m| m.message_type == "GameDecline")
        .count();
    assert_eq!(
        decline_count, 1,
        "idempotent retry should not duplicate decline message"
    );
}

#[test]
fn dispatch_game_decline_wrong_peer_soft_declines() {
    let db = test_db();
    let game_id = seed_pending_invite(db.as_ref(), "peer-a", Some(Color::White));

    let result = dispatch(
        db.as_ref(),
        "peer-b",
        Message::new_game_decline(game_id.clone(), Some("busy".to_string())),
    )
    .expect("dispatch");
    match result {
        Some(Message::GameDecline(decline)) => {
            assert_eq!(decline.game_id, game_id);
            assert!(decline.reason.is_some());
        }
        other => panic!("expected GameDecline, got {other:?}"),
    }

    let game = db.get_game(&game_id).expect("game");
    assert_eq!(game.status, GameStatus::Pending);
}

#[test]
fn dispatch_game_decline_unknown_game_soft_declines() {
    let db = test_db();
    let game_id = generate_game_id();

    let result = dispatch(
        db.as_ref(),
        "peer-a",
        Message::new_game_decline(game_id.clone(), None),
    )
    .expect("dispatch");
    match result {
        Some(Message::GameDecline(decline)) => {
            assert_eq!(decline.game_id, game_id);
            assert!(
                decline
                    .reason
                    .as_deref()
                    .is_some_and(|r| r.contains("not found")),
                "decline should explain missing game"
            );
        }
        other => panic!("expected GameDecline, got {other:?}"),
    }
}

#[test]
fn dispatch_game_decline_on_active_soft_declines() {
    let db = test_db();
    let game_id = seed_active_game(db.as_ref(), "peer-a");

    let result = dispatch(
        db.as_ref(),
        "peer-a",
        Message::new_game_decline(game_id.clone(), Some("too late".to_string())),
    )
    .expect("dispatch");
    match result {
        Some(Message::GameDecline(decline)) => {
            assert_eq!(decline.game_id, game_id);
            assert!(
                decline
                    .reason
                    .as_deref()
                    .is_some_and(|r| r.contains("not pending")),
                "decline should explain non-pending status, got {:?}",
                decline.reason
            );
        }
        other => panic!("expected GameDecline, got {other:?}"),
    }

    let game = db.get_game(&game_id).expect("game");
    assert_eq!(game.status, GameStatus::Active);
}

#[test]
fn dispatch_invalid_game_decline_soft_rejects_with_decline() {
    let db = test_db();
    let decline = Message::new_game_decline("not-a-uuid".to_string(), Some("busy".to_string()));

    let result = dispatch(db.as_ref(), "peer-a", decline).expect("validation soft-fails as Ok");
    match result {
        Some(Message::GameDecline(echo)) => {
            assert_eq!(echo.game_id, "not-a-uuid");
            assert!(
                echo.reason
                    .as_deref()
                    .is_some_and(|r| r.contains("validation failed")),
                "decline should explain validation failure"
            );
        }
        other => panic!("invalid decline should GameDecline, got {other:?}"),
    }
}

#[test]
fn dispatch_move_ack_and_sync_response_return_no_reply() {
    let db = test_db();
    let game_id = generate_game_id();
    let board = Board::new();
    let board_hash = hash_board_state(&board);

    let no_reply = [
        Message::MoveAck(crate::common::test_data::move_ack(game_id.clone(), 1)),
        Message::new_sync_response(game_id, board.to_fen(), Vec::new(), board_hash),
    ];

    for message in no_reply {
        let message_type = message.message_type();
        let result = dispatch(db.as_ref(), "peer-a", message);
        assert!(
            result.is_ok(),
            "{message_type} dispatch should not error: {result:?}"
        );
        assert!(
            result.unwrap().is_none(),
            "{message_type} should return no reply"
        );
    }
}

#[test]
fn dispatch_sync_request_empty_history() {
    let db = test_db();
    let game_id = seed_active_game(db.as_ref(), "peer-a");
    let starting = Board::new();

    let result = dispatch(
        db.as_ref(),
        "peer-a",
        Message::new_sync_request(game_id.clone()),
    )
    .expect("sync dispatch");
    let response = result.expect("SyncRequest should produce a reply");

    match response {
        Message::SyncResponse(resp) => {
            assert_eq!(resp.game_id, game_id);
            assert_eq!(resp.board_state, starting.to_fen());
            assert!(resp.move_history.is_empty());
            assert_eq!(resp.board_state_hash, hash_board_state(&starting));
        }
        other => panic!("expected SyncResponse, got {other:?}"),
    }
}

#[test]
fn dispatch_sync_request_with_moves() {
    let db = test_db();
    let game_id = seed_active_game(db.as_ref(), "peer-a");
    let mv = sample_move(game_id.clone());
    dispatch(db.as_ref(), "peer-a", mv)
        .expect("move dispatch")
        .expect("move reply");

    let mut expected_board = Board::new();
    let expected_move =
        ChessMove::from_str_with_color("e2e4", expected_board.active_color()).expect("parse e2e4");
    expected_board.make_move(expected_move).expect("apply e2e4");

    let result = dispatch(
        db.as_ref(),
        "peer-a",
        Message::new_sync_request(game_id.clone()),
    )
    .expect("sync dispatch");
    let response = result.expect("SyncRequest should produce a reply");

    match response {
        Message::SyncResponse(resp) => {
            assert_eq!(resp.game_id, game_id);
            assert_eq!(resp.move_history, vec!["e2e4".to_string()]);
            assert_eq!(resp.board_state, expected_board.to_fen());
            assert_eq!(resp.board_state_hash, hash_board_state(&expected_board));
        }
        other => panic!("expected SyncResponse, got {other:?}"),
    }
}

#[test]
fn dispatch_sync_request_unknown_game_declines() {
    let db = test_db();
    let game_id = generate_game_id();

    let result = dispatch(
        db.as_ref(),
        "peer-a",
        Message::new_sync_request(game_id.clone()),
    )
    .expect("dispatch");
    match result {
        Some(Message::GameDecline(decline)) => {
            assert_eq!(decline.game_id, game_id);
            assert!(decline.reason.is_some());
        }
        other => panic!("expected GameDecline, got {other:?}"),
    }
}

#[test]
fn dispatch_sync_request_wrong_peer_declines() {
    let db = test_db();
    let game_id = seed_active_game(db.as_ref(), "peer-a");

    let result = dispatch(
        db.as_ref(),
        "peer-b",
        Message::new_sync_request(game_id.clone()),
    )
    .expect("dispatch");
    match result {
        Some(Message::GameDecline(decline)) => {
            assert_eq!(decline.game_id, game_id);
            assert!(decline.reason.is_some());
        }
        other => panic!("expected GameDecline, got {other:?}"),
    }
}

#[test]
fn dispatch_invalid_sync_request_soft_rejects_with_decline() {
    let db = test_db();
    let req = Message::new_sync_request("not-a-uuid".to_string());

    let result = dispatch(db.as_ref(), "peer-a", req).expect("validation soft-fails as Ok");
    match result {
        Some(Message::GameDecline(decline)) => {
            assert_eq!(decline.game_id, "not-a-uuid");
            assert!(
                decline
                    .reason
                    .as_deref()
                    .is_some_and(|r| r.contains("validation failed")),
                "decline should explain validation failure"
            );
        }
        other => panic!("invalid SyncRequest should GameDecline, got {other:?}"),
    }
}

#[test]
fn dispatch_move_acks_and_persists() {
    let db = test_db();
    let game_id = seed_active_game(db.as_ref(), "peer-a");
    let mv = sample_move(game_id.clone());

    let result = dispatch(db.as_ref(), "peer-a", mv.clone()).expect("move dispatch");
    let response = result.expect("Move should produce a reply");

    match response {
        Message::MoveAck(ack) => {
            assert_eq!(ack.game_id, game_id);
            let Message::Move(ref payload) = mv else {
                panic!("expected Move");
            };
            assert_eq!(ack, mate::messages::chess::MoveAck::for_move(payload));
        }
        other => panic!("expected MoveAck, got {other:?}"),
    }

    let messages = db.get_messages_for_game(&game_id).expect("messages");
    let move_msg = messages
        .iter()
        .find(|m| m.message_type == "Move")
        .expect("Move message row");
    assert_eq!(move_msg.sender_peer_id, "peer-a");
    let parsed: Move = serde_json::from_str(&move_msg.content).expect("parse stored move");
    assert_eq!(parsed.game_id, game_id);
    assert_eq!(parsed.chess_move, "e2e4");
}

#[test]
fn dispatch_move_idempotent_for_identical_payload() {
    let db = test_db();
    let game_id = seed_active_game(db.as_ref(), "peer-a");
    let mv = sample_move(game_id.clone());

    let first = dispatch(db.as_ref(), "peer-a", mv.clone()).expect("first");
    assert!(matches!(first, Some(Message::MoveAck(_))));

    let second = dispatch(db.as_ref(), "peer-a", mv).expect("second");
    assert!(
        matches!(second, Some(Message::MoveAck(_))),
        "identical Move retry should MoveAck"
    );

    assert_eq!(
        serde_json::to_string(&first.unwrap()).unwrap(),
        serde_json::to_string(&second.unwrap()).unwrap()
    );

    let messages = db.get_messages_for_game(&game_id).expect("messages");
    let move_count = messages.iter().filter(|m| m.message_type == "Move").count();
    assert_eq!(
        move_count, 1,
        "idempotent retry should not duplicate identical Move"
    );
}

#[test]
fn dispatch_move_unknown_game_declines() {
    let db = test_db();
    let game_id = generate_game_id();
    let mv = sample_move(game_id.clone());

    let result = dispatch(db.as_ref(), "peer-a", mv).expect("dispatch");
    match result {
        Some(Message::GameDecline(decline)) => {
            assert_eq!(decline.game_id, game_id);
            assert!(
                decline
                    .reason
                    .as_deref()
                    .is_some_and(|r| r.contains("not found")),
                "decline should explain missing game"
            );
        }
        other => panic!("expected GameDecline, got {other:?}"),
    }
}

#[test]
fn dispatch_move_wrong_peer_declines() {
    let db = test_db();
    let game_id = seed_active_game(db.as_ref(), "peer-a");
    let mv = sample_move(game_id.clone());

    let result = dispatch(db.as_ref(), "peer-b", mv).expect("dispatch");
    match result {
        Some(Message::GameDecline(decline)) => {
            assert_eq!(decline.game_id, game_id);
            assert!(decline.reason.is_some());
        }
        other => panic!("expected GameDecline, got {other:?}"),
    }

    let messages = db.get_messages_for_game(&game_id).expect("messages");
    assert!(
        messages.iter().all(|m| m.message_type != "Move"),
        "wrong peer must not store a Move"
    );
}

#[test]
fn dispatch_move_pending_game_declines() {
    let db = test_db();
    let game_id = seed_pending_invite(db.as_ref(), "peer-a", Some(Color::White));
    let mv = sample_move(game_id.clone());

    let result = dispatch(db.as_ref(), "peer-a", mv).expect("dispatch");
    match result {
        Some(Message::GameDecline(decline)) => {
            assert_eq!(decline.game_id, game_id);
            assert!(
                decline
                    .reason
                    .as_deref()
                    .is_some_and(|r| r.contains("not active")),
                "decline should explain non-active status"
            );
        }
        other => panic!("expected GameDecline, got {other:?}"),
    }

    let messages = db.get_messages_for_game(&game_id).expect("messages");
    assert!(
        messages.iter().all(|m| m.message_type != "Move"),
        "pending game must not store a Move"
    );
}

#[test]
fn dispatch_invalid_move_soft_rejects_with_decline() {
    let db = test_db();
    let mv = Message::new_move(
        "not-a-uuid".to_string(),
        1,
        "e2e4".to_string(),
        hash_board_state(&Board::new()),
    );

    let result = dispatch(db.as_ref(), "peer-a", mv).expect("validation soft-fails as Ok");
    match result {
        Some(Message::GameDecline(decline)) => {
            assert_eq!(decline.game_id, "not-a-uuid");
            assert!(
                decline
                    .reason
                    .as_deref()
                    .is_some_and(|r| r.contains("validation failed")),
                "decline should explain validation failure"
            );
        }
        other => panic!("invalid Move should GameDecline, got {other:?}"),
    }
}

#[test]
fn handler_error_display_covers_variants() {
    let validation = Message::new_game_invite("bad".to_string(), None)
        .validate()
        .expect_err("invalid game id");
    let wrapped = HandlerError::from(validation);
    assert!(wrapped.to_string().contains("validation failed"));
}

/// Ensure the old stringly catch-all is gone and dispatch is typed.
#[test]
fn old_catch_all_log_replaced_by_typed_dispatch() {
    let server_src = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/network/server.rs"
    ));
    let handlers_src = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/network/handlers.rs"
    ));

    assert!(
        !server_src.contains("no specific handler"),
        "server loop should no longer use the old catch-all log string"
    );
    assert!(
        !server_src.contains("message.message_type()"),
        "server loop should dispatch via typed handlers, not stringly message_type match"
    );
    assert!(
        server_src.contains("handlers::dispatch"),
        "server loop should call handlers::dispatch"
    );
    assert!(
        handlers_src.contains("handle_sync_request"),
        "handlers module should implement SyncRequest"
    );
    assert!(
        !handlers_src.contains("handler not yet implemented"),
        "handlers module should no longer have stub-not-implemented wording"
    );
}

fn assert_move_ack(response: Option<Message>, mv: &Move) {
    match response {
        Some(Message::MoveAck(ack)) => {
            assert_eq!(ack, mate::messages::chess::MoveAck::for_move(mv))
        }
        other => panic!("expected correlated ACK, got {other:?}"),
    }
}

fn move_snapshot(db: &Database, game_id: &str) -> serde_json::Value {
    serde_json::json!({
        "game": db.get_game(game_id).unwrap(),
        "messages": db.get_messages_for_game(game_id).unwrap(),
    })
}

fn assert_declined_unchanged(db: &Database, peer: &str, mv: Move, reason: &str) {
    let before = move_snapshot(db, &mv.game_id);
    let response = dispatch(db, peer, Message::Move(mv.clone())).unwrap();
    match response {
        Some(Message::GameDecline(decline)) => {
            assert_eq!(decline.game_id, mv.game_id);
            assert_eq!(decline.reason.as_deref(), Some(reason));
        }
        other => panic!("expected decline, got {other:?}"),
    }
    assert_eq!(move_snapshot(db, &mv.game_id), before);
}

#[test]
fn dispatch_move_retries_are_historical_authenticated_and_leave_activity_unchanged() {
    use crate::common::test_helpers::{next_move, play};
    let db = test_db();
    let id = seed_active_game(&db, "peer-a");
    let first = next_move(&db, &id, "e2e4");
    assert_move_ack(
        dispatch(&db, "peer-a", Message::Move(first.clone())).unwrap(),
        &first,
    );
    // An old activity timestamp makes an accidental touch on retry observable.
    db.with_connection(|conn| {
        conn.execute("UPDATE games SET updated_at = 1 WHERE id = ?1", [&id])?;
        Ok(())
    })
    .unwrap();
    let before = move_snapshot(&db, &id);
    assert_move_ack(
        dispatch(&db, "peer-a", Message::Move(first.clone())).unwrap(),
        &first,
    );
    assert_eq!(move_snapshot(&db, &id), before);
    play(&db, &id, &["e7e5", "g1f3", "g8f6"], "test-peer-handlers");
    for completed in [false, true] {
        if completed {
            db.update_game_result(&id, mate::storage::models::GameResult::Draw)
                .unwrap();
        }
        db.with_connection(|conn| {
            conn.execute("UPDATE games SET updated_at = 1 WHERE id = ?1", [&id])?;
            Ok(())
        })
        .unwrap();
        let before = move_snapshot(&db, &id);
        assert_move_ack(
            dispatch(&db, "peer-a", Message::Move(first.clone())).unwrap(),
            &first,
        );
        assert_eq!(move_snapshot(&db, &id), before);
        assert_declined_unchanged(
            &db,
            "intruder",
            first.clone(),
            "peer is not the game opponent",
        );
    }
    assert_eq!(db.get_moves_for_game(&id).unwrap().len(), 4);
}

#[test]
fn dispatch_move_declines_illegal_knight_move_without_writes() {
    let db = test_db();
    let id = seed_active_game(&db, "peer-a");
    let mut mv = crate::common::test_helpers::next_move(&db, &id, "e2e4");
    mv.chess_move = "g1g3".into();
    assert_declined_unchanged(&db, "peer-a", mv, "illegal move g1g3");
}

#[test]
fn dispatch_move_acks_checkmate_and_identical_retry() {
    use crate::common::test_helpers::{next_move, play};
    use mate::storage::models::GameResult;

    let db = test_db();
    let id = seed_active_game(&db, "peer-a");
    play(
        &db,
        &id,
        &["e2e4", "e7e5", "d1h5", "b8c6", "f1c4", "g8f6"],
        "test-peer-handlers",
    );
    let mate = next_move(&db, &id, "h5f7");
    let send = || dispatch(&db, "peer-a", Message::Move(mate.clone())).unwrap();
    assert_move_ack(send(), &mate);
    let game = db.get_game(&id).unwrap();
    assert_eq!(game.status, GameStatus::Completed);
    assert_eq!(game.result, Some(GameResult::Loss));

    let before = move_snapshot(&db, &id);
    assert_move_ack(send(), &mate);
    assert_eq!(move_snapshot(&db, &id), before);
}

#[test]
fn dispatch_move_rejects_conflicts_gaps_wrong_turn_hash_and_application() {
    use crate::common::test_helpers::next_move;
    let db = test_db();
    let id = seed_active_game(&db, "peer-a");
    let first = next_move(&db, &id, "e2e4");
    let mut bad = first.clone();
    bad.ply = 3;
    assert_declined_unchanged(&db, "peer-a", bad, "ply gap: expected 1, got 3");
    let mut bad = first.clone();
    bad.board_state_hash = "0".repeat(64);
    assert_declined_unchanged(&db, "peer-a", bad, "board hash mismatch");
    let mut bad = first.clone();
    bad.chess_move = "e3e4".into();
    assert_declined_unchanged(&db, "peer-a", bad, "illegal move e3e4");
    let mut bad = first.clone();
    bad.chess_move = "invalid".into();
    // Format validation is handled by dispatch before invoking the commit core.
    let before = move_snapshot(&db, &id);
    assert!(matches!(
        dispatch(&db, "peer-a", Message::Move(bad)).unwrap(),
        Some(Message::GameDecline(_))
    ));
    assert_eq!(move_snapshot(&db, &id), before);
    assert_move_ack(
        dispatch(&db, "peer-a", Message::Move(first.clone())).unwrap(),
        &first,
    );
    let mut conflict = first.clone();
    conflict.chess_move = "d2d4".into();
    assert_declined_unchanged(&db, "peer-a", conflict, "move conflict at ply 1");
    let mut conflict = first.clone();
    conflict.board_state_hash = "0".repeat(64);
    assert_declined_unchanged(&db, "peer-a", conflict, "move conflict at ply 1");
    let second = next_move(&db, &id, "e7e5");
    assert_declined_unchanged(&db, "peer-a", second, "not your turn");
    // Same payload with a different stored sender must not be acknowledged.
    db.with_connection(|conn| {
        conn.execute("UPDATE messages SET sender_peer_id = 'self' WHERE game_id = ?1 AND message_type = 'Move'", [&id])?;
        Ok(())
    }).unwrap();
    assert_declined_unchanged(&db, "peer-a", first, "move conflict at ply 1");
}

#[test]
fn dispatch_move_rejects_inactive_games_without_changes() {
    for status in [
        GameStatus::Pending,
        GameStatus::Abandoned,
        GameStatus::Completed,
    ] {
        let db = test_db();
        let id = seed_active_game(&db, "peer-a");
        db.update_game_status(&id, status.clone()).unwrap();
        let mv = crate::common::test_helpers::next_move(&db, &id, "e2e4");
        assert_declined_unchanged(
            &db,
            "peer-a",
            mv,
            &format!("game is not active (status: {status:?})"),
        );
    }
}

#[test]
fn dispatch_move_and_sync_fail_closed_on_corrupt_history() {
    for corrupt_ply in [None, Some(2)] {
        let db = test_db();
        let id = seed_active_game(&db, "peer-a");
        let first = crate::common::test_helpers::next_move(&db, &id, "e2e4");
        mate::game::store_game_move_message(&db, &first, "remote", "peer-a").unwrap();
        db.with_connection(|conn| {
            conn.execute_batch("PRAGMA ignore_check_constraints = ON")?;
            conn.execute(
                "UPDATE messages SET ply = ?1 WHERE game_id = ?2 AND message_type = 'Move'",
                rusqlite::params![corrupt_ply, id],
            )?;
            conn.execute_batch("PRAGMA ignore_check_constraints = OFF")?;
            Ok(())
        })
        .unwrap();
        assert_declined_unchanged(&db, "peer-a", first, "stored move history is invalid");
        let before = move_snapshot(&db, &id);
        match dispatch(&db, "peer-a", Message::new_sync_request(id.clone())).unwrap() {
            Some(Message::GameDecline(decline)) => assert!(decline
                .reason
                .unwrap()
                .starts_with("failed to rebuild board:")),
            other => panic!("expected decline, got {other:?}"),
        }
        assert_eq!(move_snapshot(&db, &id), before);
    }
}

#[test]
fn dispatch_move_persistence_failures_roll_back_and_retry_can_commit() {
    for trigger in [
        "CREATE TRIGGER fail_move BEFORE INSERT ON messages WHEN NEW.message_type = 'Move' BEGIN SELECT RAISE(ABORT, 'private insert failure'); END",
        "CREATE TRIGGER fail_move BEFORE UPDATE ON games BEGIN SELECT RAISE(ABORT, 'private update failure'); END",
    ] {
        let db = test_db();
        let id = seed_active_game(&db, "peer-a");
        let mv = crate::common::test_helpers::next_move(&db, &id, "e2e4");
        db.with_connection(|conn| { conn.execute_batch(trigger)?; Ok(()) }).unwrap();
        assert_declined_unchanged(&db, "peer-a", mv.clone(), "failed to persist move");
        db.with_connection(|conn| { conn.execute_batch("DROP TRIGGER fail_move")?; Ok(()) }).unwrap();
        assert_move_ack(dispatch(&db, "peer-a", Message::Move(mv.clone())).unwrap(), &mv);
        assert_eq!(db.get_moves_for_game(&id).unwrap().len(), 1);
    }
}
