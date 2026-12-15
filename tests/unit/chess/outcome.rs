use mate::chess::{Board, BoardOutcome::*, Color};

#[test]
fn fools_mate() {
    let mut board = Board::new();
    for mv in ["f2f3", "e7e5", "g2g4", "d8h4"] {
        board.make_move(mv.parse().unwrap()).unwrap();
    }
    assert_eq!(
        board.outcome(),
        Some(Checkmate {
            winner: Color::Black
        })
    );
}

#[test]
fn back_rank_mate_overrides_automatic_draw() {
    let board = Board::from_fen("R5k1/5ppp/8/8/8/8/8/6K1 b - - 150 80").unwrap();
    assert_eq!(
        board.outcome(),
        Some(Checkmate {
            winner: Color::White
        })
    );
}

#[test]
fn stalemate() {
    let board = Board::from_fen("7k/5Q2/6K1/8/8/8/8/8 b - - 0 1").unwrap();
    assert_eq!(board.outcome(), Some(Stalemate));
}

#[test]
fn material_draws_and_near_misses() {
    for (pieces, draw) in [
        ("7k/8/8/8/8/8/8/K7", true),
        ("7k/8/8/8/8/8/8/KN6", true),
        ("7k/8/8/8/8/8/8/K1B5", true),
        ("5b1k/8/8/8/8/8/8/K1B5", true),
        ("5b1k/8/8/8/8/4B3/8/K1B5", true),
        ("7k/8/8/8/8/8/8/KNN5", false),
        ("6bk/8/8/8/8/8/8/K1B5", false),
        ("7k/8/8/8/8/8/8/KNB5", false),
        ("7k/8/8/8/8/8/P7/K7", false),
    ] {
        let board = Board::from_fen(&format!("{pieces} w - - 0 1")).unwrap();
        assert_eq!(
            board.outcome(),
            draw.then_some(InsufficientMaterial),
            "{pieces}"
        );
    }
}

#[test]
fn claim_and_automatic_draw_thresholds() {
    for clock in [99, 100, 149, 150, 151] {
        let board = Board::from_fen(&format!("7k/8/8/8/8/8/8/KR6 w - - {clock} 80")).unwrap();
        assert_eq!(board.is_fifty_move_claimable(), clock >= 100);
        assert_eq!(
            board.outcome(),
            (clock >= 150).then_some(SeventyFiveMoveRule)
        );
    }
}

#[test]
fn quiet_move_saturates_clock() {
    let mut board = Board::from_fen("7k/8/8/8/8/8/8/KR6 w - - 65535 80").unwrap();
    board.make_move("b1b2".parse().unwrap()).unwrap();
    assert_eq!(board.halfmove_clock(), u16::MAX);
}

#[test]
fn repetition_keeps_raw_en_passant_target_and_omits_clocks() {
    let key = "4k3/8/8/8/4P3/8/8/4K2R b K e3";
    let board = Board::from_fen(&format!("{key} 0 12")).unwrap();
    assert_eq!(board.repetition_key(), key);
}
