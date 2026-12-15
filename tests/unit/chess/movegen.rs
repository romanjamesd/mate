use mate::chess::Board;

#[test]
fn blocked_sliders_cannot_jump() {
    let board = Board::new();
    for mv in ["a1a3", "c1h6", "d1d4"] {
        assert!(!board.is_legal_move(mv.parse().unwrap()), "{mv}");
    }
}

fn check(fen: &str, legal: &[&str], illegal: &[&str]) {
    let board = Board::from_fen(fen).unwrap();
    let moves = board.legal_moves();
    for notation in legal.iter().chain(illegal) {
        let mv = notation.parse().unwrap();
        assert_eq!(
            moves.contains(&mv),
            legal.contains(notation),
            "{fen} {notation}"
        );
        assert_eq!(board.is_legal_move(mv), moves.contains(&mv));
    }
    for mv in moves {
        board.clone().make_move(mv).unwrap();
    }
}

#[test]
fn pawn_pushes_and_captures() {
    check(
        "7k/8/8/8/8/3np3/4P3/K7 w - - 0 1",
        &["e2d3"],
        &["e2e3", "e2e4", "e2f3"],
    );
    check(
        "7k/8/8/8/8/8/4P3/K7 w - - 0 1",
        &["e2e3", "e2e4"],
        &["e2d3"],
    );
}

#[test]
fn pins_and_check_evasions() {
    check(
        "k3r3/8/8/8/8/8/4R3/4K3 w - - 0 1",
        &["e2e3", "e2e8"],
        &["e2d2"],
    );
    check(
        "k3r3/8/8/1B6/8/8/8/4K3 w - - 0 1",
        &["b5e2", "b5e8", "e1d1"],
        &["b5c4", "e1e2"],
    );
    check("k3r3/8/8/8/8/8/4n3/4K3 w - - 0 1", &[], &["e1e2"]);
}

#[test]
fn castling_requires_rights_rook_clear_path_and_safe_king() {
    for fen in [
        "k7/8/8/8/8/8/8/4K2R w - - 0 1",
        "k7/8/8/8/8/8/8/4K3 w K - 0 1",
        "k7/8/8/8/8/8/8/4KB1R w K - 0 1",
        "k3r3/8/8/8/8/8/8/4K2R w K - 0 1",
        "k4r2/8/8/8/8/8/8/4K2R w K - 0 1",
        "k5r1/8/8/8/8/8/8/4K2R w K - 0 1",
    ] {
        check(fen, &[], &["e1g1"]);
    }
    check("1r2k3/8/8/8/8/8/8/R3K2R w KQ - 0 1", &["e1c1", "e1g1"], &[]);
    check("7k/8/8/8/8/8/8/RN2K3 w Q - 0 1", &[], &["e1c1"]);
}

#[test]
fn en_passant_expires_and_cannot_expose_the_king() {
    let mut board = Board::from_fen("7k/3p4/8/4P3/8/8/8/K7 b - - 0 1").unwrap();
    board.make_move("d7d5".parse().unwrap()).unwrap();
    let capture = "e5d6".parse().unwrap();
    assert!(board.is_legal_move(capture));
    for mv in ["a1a2", "h8h7"] {
        board.make_move(mv.parse().unwrap()).unwrap();
    }
    assert!(!board.is_legal_move(capture));
    check("8/8/8/K2pP2r/8/8/8/7k w - d6 0 1", &["e5e6"], &["e5d6"]);
    check("7k/8/8/4P3/8/8/8/K7 w - d6 0 1", &[], &["e5d6"]);
}

#[test]
fn promotion_choices_for_pushes_and_captures() {
    use mate::chess::{Move, PieceType::*};
    let board = Board::from_fen("1r5k/P7/8/8/8/8/8/K7 w - - 0 1").unwrap();
    for to in ["a8", "b8"] {
        for kind in [Queen, Rook, Bishop, Knight, King, Pawn] {
            let mv = Move::new_unchecked("a7".parse().unwrap(), to.parse().unwrap(), Some(kind));
            assert_eq!(board.is_legal_move(mv), !matches!(kind, King | Pawn));
        }
    }
    assert!(!board.is_legal_move("a7a8".parse().unwrap()));
}
