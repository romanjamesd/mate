use mate::chess::{Board, Move};

fn perft(board: &Board, depth: u32) -> u64 {
    match depth {
        0 => 1,
        1 => board.legal_moves().len() as u64,
        _ => divide(board, depth).map(|(_, count)| count).sum(),
    }
}

fn divide(board: &Board, depth: u32) -> impl Iterator<Item = (Move, u64)> + '_ {
    board.legal_moves().into_iter().map(move |mv| {
        let mut next = board.clone();
        next.make_move(mv).unwrap();
        (mv, perft(&next, depth - 1))
    })
}

fn check(board: Board, counts: &[u64]) {
    for (index, &expected) in counts.iter().enumerate() {
        let depth = index as u32 + 1;
        assert_eq!(
            perft(&board, depth),
            expected,
            "depth {depth}: {:?}",
            divide(&board, depth).collect::<Vec<_>>()
        );
    }
}

#[test]
fn perft_start() {
    check(Board::new(), &[20, 400, 8902, 197281]);
}
#[test]
fn perft_kiwipete() {
    check(
        Board::from_fen("r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1")
            .unwrap(),
        &[48, 2039, 97862],
    );
}
#[test]
fn perft_position_3() {
    check(
        Board::from_fen("8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1").unwrap(),
        &[14, 191, 2812, 43238],
    );
}
#[test]
fn perft_position_4() {
    check(
        Board::from_fen("r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1")
            .unwrap(),
        &[6, 264, 9467],
    );
}
#[test]
fn perft_position_5() {
    check(
        Board::from_fen("rnbq1k1r/pp1Pbppp/2p5/8/2B5/8/PPP1NnPP/RNBQK2R w KQ - 1 8").unwrap(),
        &[44, 1486, 62379],
    );
}
