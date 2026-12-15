use super::{Board, Color, PieceType, Position};

/// Terminal results determined without game history.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoardOutcome {
    Checkmate { winner: Color },
    Stalemate,
    InsufficientMaterial,
    SeventyFiveMoveRule,
}

impl Board {
    /// Automatic results only. A mating move takes precedence over the clock.
    pub fn outcome(&self) -> Option<BoardOutcome> {
        use BoardOutcome::*;

        if self.legal_moves().is_empty() {
            return Some(if self.is_in_check() {
                Checkmate {
                    winner: self.active_color().opposite(),
                }
            } else {
                Stalemate
            });
        }
        if self.has_insufficient_material() {
            return Some(InsufficientMaterial);
        }
        (self.halfmove_clock() >= 150).then_some(SeventyFiveMoveRule)
    }

    fn has_insufficient_material(&self) -> bool {
        let mut knight = false;
        let mut bishop_color = None;
        for pos in Position::all_positions() {
            let Some(piece) = self.get_piece(pos) else {
                continue;
            };
            match piece.piece_type {
                PieceType::King => continue,
                PieceType::Knight if !knight && bishop_color.is_none() => knight = true,
                PieceType::Bishop if !knight => {
                    let color = (pos.file + pos.rank) % 2;
                    if bishop_color.is_some_and(|previous| previous != color) {
                        return false;
                    }
                    bishop_color = Some(color);
                }
                _ => return false,
            }
        }
        true
    }

    /// Whether the clock has reached the threshold for a fifty-move claim.
    pub fn is_fifty_move_claimable(&self) -> bool {
        self.halfmove_clock() >= 100
    }

    /// First four FEN fields. Keeping an en-passant target even when no
    /// legal capture exists can cause repetitions to be undercounted.
    pub fn repetition_key(&self) -> String {
        self.fen_position()
    }
}
