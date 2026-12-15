use super::{Board, Color, Piece, PieceType, Position};

pub(super) const KNIGHT_OFFSETS: [(i8, i8); 8] = [
    (1, 2),
    (2, 1),
    (2, -1),
    (1, -2),
    (-1, -2),
    (-2, -1),
    (-2, 1),
    (-1, 2),
];
pub(super) const KING_OFFSETS: [(i8, i8); 8] = [
    (0, 1),
    (1, 1),
    (1, 0),
    (1, -1),
    (0, -1),
    (-1, -1),
    (-1, 0),
    (-1, 1),
];
pub(super) const ROOK_DIRS: [(i8, i8); 4] = [(0, 1), (1, 0), (0, -1), (-1, 0)];
pub(super) const BISHOP_DIRS: [(i8, i8); 4] = [(1, 1), (1, -1), (-1, -1), (-1, 1)];

pub(super) fn offset(pos: Position, df: i8, dr: i8) -> Option<Position> {
    let file = pos.file.checked_add_signed(df)?;
    let rank = pos.rank.checked_add_signed(dr)?;
    (file < 8 && rank < 8).then(|| Position::new_unchecked(file, rank))
}

impl Board {
    pub fn king_position(&self, color: Color) -> Option<Position> {
        let king = Piece::new(PieceType::King, color);
        Position::all_positions().find(|&pos| self.get_piece(pos) == Some(king))
    }

    /// Includes attacks by pinned pieces, regardless of whose turn it is.
    pub fn is_square_attacked(&self, sq: Position, by: Color) -> bool {
        use PieceType::{Bishop, King, Knight, Pawn, Queen, Rook};

        let attacks_from = |offsets: &[(i8, i8)], kind| {
            offsets.iter().any(|&(df, dr)| {
                offset(sq, df, dr).and_then(|pos| self.get_piece(pos)) == Some(Piece::new(kind, by))
            })
        };
        // Trace pawn captures backwards from the target.
        let dr = match by {
            Color::White => -1,
            Color::Black => 1,
        };
        if attacks_from(&KNIGHT_OFFSETS, Knight)
            || attacks_from(&KING_OFFSETS, King)
            || attacks_from(&[(-1, dr), (1, dr)], Pawn)
        {
            return true;
        }

        for (directions, slider) in [(ROOK_DIRS, Rook), (BISHOP_DIRS, Bishop)] {
            for (df, dr) in directions {
                let mut pos = sq;
                while let Some(next) = offset(pos, df, dr) {
                    if let Some(piece) = self.get_piece(next) {
                        if piece.color == by
                            && (piece.piece_type == slider || piece.piece_type == Queen)
                        {
                            return true;
                        }
                        break;
                    }
                    pos = next;
                }
            }
        }
        false
    }

    /// Returns false if the active side has no king.
    pub fn is_in_check(&self) -> bool {
        let active = self.active_color();
        self.king_position(active)
            .is_some_and(|king| self.is_square_attacked(king, active.opposite()))
    }
}
