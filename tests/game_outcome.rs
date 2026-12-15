use mate::chess::BoardOutcome;
use mate::game::{commit_move, CommitOutcome, GameOps, GameOutcome, MoveActor, MoveProcessor};
use mate::storage::{models::GameResult, Database, GameStatus, PlayerColor};

fn active(db: &Database, id: &str, color: PlayerColor, peer: &str) {
    db.create_game_with_id(id.into(), peer.into(), color, None)
        .unwrap();
    db.update_game_status(id, GameStatus::Active).unwrap();
}

fn play(line: &str) -> (tempfile::TempDir, Database, Database, String) {
    let dir = tempfile::tempdir().unwrap();
    let white = Database::new_with_path("white", &dir.path().join("white.sqlite")).unwrap();
    let black = Database::new_with_path("black", &dir.path().join("black.sqlite")).unwrap();
    let id = uuid::Uuid::new_v4().to_string();
    active(&white, &id, PlayerColor::White, "black");
    active(&black, &id, PlayerColor::Black, "white");
    for (i, notation) in line.split_whitespace().enumerate() {
        let (sender, receiver, peer_id) = if i % 2 == 0 {
            (&white, &black, "white")
        } else {
            (&black, &white, "black")
        };
        let processor = MoveProcessor::new(sender);
        let prepared = processor.prepare_move(&id, notation).unwrap();
        let remote = commit_move(
            receiver,
            &id,
            &prepared.move_message,
            MoveActor::Opponent { peer_id },
        )
        .unwrap();
        assert_eq!(
            processor.commit_local_move(&prepared, peer_id).unwrap(),
            remote
        );
        if let CommitOutcome::Committed { outcome: Some(_) } = remote {
            assert_eq!(
                commit_move(
                    receiver,
                    &id,
                    &prepared.move_message,
                    MoveActor::Opponent { peer_id }
                )
                .unwrap(),
                CommitOutcome::AlreadyCommitted
            );
        }
        let state = GameOps::new(sender).reconstruct_game_state(&id).unwrap();
        assert_eq!(
            remote,
            CommitOutcome::Committed {
                outcome: state.outcome
            }
        );
        assert_eq!(prepared.is_check, state.in_check);
        assert_eq!(
            prepared.is_checkmate,
            matches!(
                state.outcome,
                Some(GameOutcome::Board(BoardOutcome::Checkmate { .. }))
            )
        );
    }
    (dir, white, black, id)
}

#[test]
fn opening_moves() {
    let (_dir, white, _, id) = play("");
    let moves = MoveProcessor::new(&white).get_legal_moves(&id).unwrap();
    assert_eq!(moves.len(), 20);
    assert!(moves.contains(&"e2e4".to_string()));
}

#[test]
fn mate_completes_both_games() {
    let (_dir, white, black, id) = play("f2f3 e7e5 g2g4 d8h4");
    for (db, result) in [(&white, GameResult::Loss), (&black, GameResult::Win)] {
        let state = GameOps::new(db).reconstruct_game_state(&id).unwrap();
        assert_eq!(state.game.status, GameStatus::Completed);
        assert_eq!(state.game.result, Some(result));
        assert!(state.in_check);
        assert!(!state.your_turn);
        let processor = MoveProcessor::new(db);
        assert!(processor.prepare_move(&id, "a2a3").is_err());
        let history = processor.get_move_history_with_analysis(&id).unwrap();
        assert!(history[3].is_check && history[3].is_checkmate);
    }
}

#[test]
fn stalemate_draws_for_both_players() {
    let (_dir, white, black, id) = play(
        "e2e3 a7a5 d1h5 a8a6 h5a5 h7h5 a5c7 a6h6 h2h4 f7f6 c7d7 e8f7 \
         d7b7 d8d3 b7b8 d3h7 b8c8 f7g6 c8e6",
    );
    for db in [&white, &black] {
        let state = GameOps::new(db).reconstruct_game_state(&id).unwrap();
        assert_eq!(
            state.outcome,
            Some(GameOutcome::Board(BoardOutcome::Stalemate))
        );
        let game = state.game;
        assert_eq!(game.result, Some(GameResult::Draw));
        assert_eq!(game.status, GameStatus::Completed);
    }
}

#[test]
fn fivefold_counts_initial_position() {
    let (_dir, white, black, id) = play(&"g1f3 g8f6 f3g1 f6g8 ".repeat(4));
    for db in [&white, &black] {
        let state = GameOps::new(db).reconstruct_game_state(&id).unwrap();
        assert_eq!(state.outcome, Some(GameOutcome::FivefoldRepetition));
        assert_eq!(db.get_game(&id).unwrap().result, Some(GameResult::Draw));
        assert!(MoveProcessor::new(db)
            .get_legal_moves(&id)
            .unwrap()
            .is_empty());
    }
}

#[test]
fn en_passant_and_ordinary_capture() {
    let (_dir, white, _, id) = play("e2e4 a7a6 e4e5 d7d5 e5d6 c7d6");
    let history = MoveProcessor::new(&white)
        .get_move_history_with_analysis(&id)
        .unwrap();
    assert!(history[4].is_capture && history[5].is_capture);
    assert!(!history[3].is_capture);
}

#[test]
fn stale_active_status_cannot_extend_a_draw() {
    let (_dir, white, black, id) = play(&"g1f3 g8f6 f3g1 f6g8 ".repeat(4));
    for db in [&white, &black] {
        db.update_game_status(&id, GameStatus::Active).unwrap();
    }
    let processor = MoveProcessor::new(&white);
    assert!(processor
        .prepare_move(&id, "e2e4")
        .unwrap_err()
        .to_string()
        .contains("game is over"));
    assert!(processor.validate_move(&id, "e2e4", false).is_err());
    assert!(
        !GameOps::new(&white)
            .reconstruct_game_state(&id)
            .unwrap()
            .your_turn
    );
    let mut board = GameOps::new(&black)
        .reconstruct_game_state(&id)
        .unwrap()
        .board;
    board.make_move("e2e4".parse().unwrap()).unwrap();
    let mv = mate::messages::chess::Move::new(
        id.clone(),
        17,
        "e2e4".into(),
        mate::messages::chess::hash_board_state(&board),
    );
    let err = commit_move(&black, &id, &mv, MoveActor::Opponent { peer_id: "white" }).unwrap_err();
    assert_eq!(err.decline_reason(), "game is over");
    assert_eq!(black.get_moves_for_game(&id).unwrap().len(), 16);
}

#[test]
fn replay_special_moves_tracks_current_position() {
    for line in [
        "e2e4 e7e5 g1f3 g8f6 f1c4 f8c5 O-O O-O",
        "a2a4 h7h5 a4a5 h5h4 a5a6 h4h3 a6b7 h3g2 b7a8q",
        "e2e4 a7a6 e4e5 d7d5 e5d6",
    ] {
        let (_dir, white, _, id) = play(line);
        let history =
            mate::game::rebuild_chronology(&id, &white.get_moves_for_game(&id).unwrap()).unwrap();
        assert_eq!(history.repetition_count(), 1);
        assert_eq!(history.repetition_keys.len(), history.history.len() + 1);
        assert_eq!(
            history.repetition_keys.last(),
            Some(&history.board.repetition_key())
        );
    }
}
