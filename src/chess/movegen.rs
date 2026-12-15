use super::attacks::{offset, BISHOP_DIRS, KING_OFFSETS, KNIGHT_OFFSETS, ROOK_DIRS};
use super::{Board, Color, Move, Piece, PieceType, Position};
use PieceType::*;

impl Board {
    /// All moves that leave the moving side's king safe.
    pub fn legal_moves(&self) -> Vec<Move> {
        let mover = self.active_color();
        let mut moves = self.pseudo_legal_moves();
        moves.retain(|&mv| {
            let mut next = self.clone();
            next.apply_move_unchecked(mv);
            next.king_position(mover)
                .is_none_or(|king| !next.is_square_attacked(king, mover.opposite()))
        });
        moves
    }

    pub fn is_legal_move(&self, mv: Move) -> bool {
        self.legal_moves().contains(&mv)
    }

    fn pseudo_legal_moves(&self) -> Vec<Move> {
        let mut moves = Vec::with_capacity(32);
        for from in Position::all_positions() {
            let Some(piece) = self.get_piece(from) else {
                continue;
            };
            if piece.color != self.active_color() {
                continue;
            }
            let (directions, sliding): (&[(i8, i8)], bool) = match piece.piece_type {
                Knight => (&KNIGHT_OFFSETS, false),
                King => {
                    self.castling_moves(from, &mut moves);
                    (&KING_OFFSETS, false)
                }
                Rook => (&ROOK_DIRS, true),
                Bishop => (&BISHOP_DIRS, true),
                Queen => (&KING_OFFSETS, true),
                Pawn => {
                    self.pawn_moves(from, &mut moves);
                    continue;
                }
            };
            for &(df, dr) in directions {
                let mut pos = from;
                while let Some(to) = offset(pos, df, dr) {
                    let target = self.get_piece(to);
                    if target.is_some_and(|p| p.color == piece.color || p.piece_type == King) {
                        break;
                    }
                    moves.push(Move::new_unchecked(from, to, None));
                    if !sliding || target.is_some() {
                        break;
                    }
                    pos = to;
                }
            }
        }
        moves
    }

    fn pawn_moves(&self, from: Position, moves: &mut Vec<Move>) {
        let color = self.active_color();
        let (dr, start, ep_rank) = match color {
            Color::White => (1, 1, 5),
            Color::Black => (-1, 6, 2),
        };
        let mut add = |to: Position| {
            if matches!(to.rank, 0 | 7) {
                for kind in [Queen, Rook, Bishop, Knight] {
                    moves.push(Move::new_unchecked(from, to, Some(kind)));
                }
            } else {
                moves.push(Move::new_unchecked(from, to, None));
            }
        };
        let Some(one) = offset(from, 0, dr) else {
            return;
        };
        if self.get_piece(one).is_none() {
            add(one);
            if from.rank == start {
                let two = offset(one, 0, dr).unwrap();
                if self.get_piece(two).is_none() {
                    add(two);
                }
            }
        }
        for df in [-1, 1] {
            let Some(to) = offset(from, df, dr) else {
                continue;
            };
            let capture = match self.get_piece(to) {
                Some(p) => p.color != color && p.piece_type != King,
                None => {
                    to.rank == ep_rank
                        && self.en_passant_target == Some(to)
                        && self.get_piece(Position::new_unchecked(to.file, from.rank))
                            == Some(Piece::new(Pawn, color.opposite()))
                }
            };
            if capture {
                add(to);
            }
        }
    }

    fn castling_moves(&self, from: Position, moves: &mut Vec<Move>) {
        for file in [6, 2] {
            let to = Position::new_unchecked(file, from.rank);
            if self.castling_path(from, to).is_ok() {
                moves.push(Move::new_unchecked(from, to, None));
            }
        }
    }

    // Called only for a king moving two files horizontally.
    fn castling_path(&self, from: Position, to: Position) -> Result<(), &'static str> {
        let color = self.active_color();
        let rights = &self.castling_rights;
        let (rank, short, long) = match color {
            Color::White => (0, rights.white_kingside, rights.white_queenside),
            Color::Black => (7, rights.black_kingside, rights.black_queenside),
        };
        let square = |file| Position::new_unchecked(file, rank);
        if from != square(4) {
            return Err("king is off its starting square");
        }
        let (allowed, rook, through) = if to.file == 6 {
            (short, 7, 5)
        } else {
            (long, 0, 3)
        };
        if !allowed {
            return Err("rights lost");
        }
        if self.get_piece(square(rook)) != Some(Piece::new(Rook, color)) {
            return Err("rook missing");
        }
        if (rook.min(4) + 1..rook.max(4)).any(|file| self.get_piece(square(file)).is_some()) {
            return Err("path blocked");
        }
        if self.is_square_attacked(from, color.opposite()) {
            return Err("king is in check");
        }
        if self.is_square_attacked(square(through), color.opposite()) {
            return Err("king would cross an attacked square");
        }
        if self.is_square_attacked(to, color.opposite()) {
            return Err("destination is attacked");
        }
        Ok(())
    }

    /// Explain a rejected move without making another legality decision.
    pub(super) fn illegal_move_reason(&self, mv: Move, kind: PieceType) -> String {
        let Move { from, to, .. } = mv;
        if kind == King && mv.is_castling() {
            if let Err(reason) = self.castling_path(from, to) {
                let side = if to.file > from.file {
                    "kingside"
                } else {
                    "queenside"
                };
                return format!("castling {side} not available: {reason}");
            }
        }
        if self.pseudo_legal_moves().contains(&mv) {
            return "king would be in check".into();
        }
        if self.get_piece(to).is_some_and(|p| p.piece_type == King) {
            return "cannot capture the king".into();
        }
        let df = to.file as i8 - from.file as i8;
        let dr = to.rank as i8 - from.rank as i8;
        let straight = df == 0 || dr == 0;
        let diagonal = df.abs() == dr.abs();
        let ray = match kind {
            Pawn => {
                let (step, start) = if self.active_color() == Color::White {
                    (1, 1)
                } else {
                    (-1, 6)
                };
                if dr == step && df.abs() == 1 && self.get_piece(to).is_none() {
                    return format!("no piece to capture on {to}");
                }
                let push = df == 0 && (dr == step || (dr == 2 * step && from.rank == start));
                if push && self.get_piece(to).is_some() {
                    return "pawn cannot capture forward".into();
                }
                push
            }
            Bishop => diagonal,
            Rook => straight,
            Queen => straight || diagonal,
            Knight | King => false,
        };
        if ray {
            let mut pos = from;
            while let Some(next) = offset(pos, df.signum(), dr.signum()) {
                if next == to {
                    break;
                }
                if let Some(piece) = self.get_piece(next) {
                    let blocker = format!("{:?}", piece.piece_type).to_lowercase();
                    return format!("path from {from} to {to} blocked by {blocker} on {next}");
                }
                pos = next;
            }
        }
        let name = format!("{kind:?}").to_lowercase();
        format!("{name} cannot move from {from} to {to}")
    }
}
