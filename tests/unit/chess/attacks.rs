use mate::chess::{
    Board,
    Color::{Black, White},
};

#[test]
fn check_depends_on_the_active_king() {
    let board = Board::from_fen("k3R3/8/8/8/8/8/8/4K3 b - - 0 1").unwrap();
    assert_eq!(board.king_position(Black), Some("a8".parse().unwrap()));
    assert!(board.is_in_check());
    let board = Board::from_fen("k3R3/8/8/8/8/8/8/4K3 w - - 0 1").unwrap();
    assert!(!board.is_in_check());
    let empty = Board::from_fen("8/8/8/8/8/8/8/8 w - - 0 1").unwrap();
    assert_eq!(empty.king_position(White), None);
    assert!(!empty.is_in_check());
}

#[test]
fn attacks_from_each_piece() {
    for (placement, by, attacked, safe) in [
        ("8/8/8/8/3P4/8/8/8", White, ["c5", "e5"], ["d5", "c3"]),
        ("8/8/8/8/3p4/8/8/8", Black, ["c3", "e3"], ["d3", "e5"]),
        ("8/8/8/8/3N4/8/8/8", White, ["b5", "e2"], ["d5", "f6"]),
        ("8/8/8/8/3k4/8/8/8", Black, ["c4", "e5"], ["d4", "f6"]),
        ("8/8/8/8/3R4/8/8/8", White, ["d8", "a4"], ["a1", "h8"]),
        ("8/8/8/8/3b4/8/8/8", Black, ["a1", "h8"], ["d1", "h4"]),
        ("8/8/8/8/3Q4/8/8/8", White, ["g1", "h4"], ["b5", "d4"]),
    ] {
        let board = Board::from_fen(&format!("{placement} w - - 0 1")).unwrap();
        for square in attacked {
            let pos = square.parse().unwrap();
            assert!(board.is_square_attacked(pos, by), "{placement} {square}");
            assert!(!board.is_square_attacked(pos, by.opposite()));
        }
        for square in safe {
            assert!(
                !board.is_square_attacked(square.parse().unwrap(), by),
                "{placement} {square}"
            );
        }
    }
}

#[test]
fn rays_stop_at_the_first_piece_of_either_color() {
    let board = Board::from_fen("r6b/8/k4P2/8/8/8/8/8 w - - 0 1").unwrap();
    for square in ["a1", "b2"] {
        assert!(!board.is_square_attacked(square.parse().unwrap(), Black));
    }
    for square in ["a6", "f6"] {
        assert!(board.is_square_attacked(square.parse().unwrap(), Black));
    }
}

#[test]
fn pinned_knight_still_attacks() {
    let board = Board::from_fen("4k3/4n3/8/8/8/8/8/K3R3 w - - 0 1").unwrap();
    assert!(board.is_square_attacked("f5".parse().unwrap(), Black));
}
