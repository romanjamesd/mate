use crate::chess::{BoardOutcome, Color};
use crate::storage::models::GameResult;
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameOutcome {
    Board(BoardOutcome),
    FivefoldRepetition,
}

impl GameOutcome {
    pub fn result_for(&self, me: Color) -> GameResult {
        match self {
            Self::Board(BoardOutcome::Checkmate { winner }) if *winner == me => GameResult::Win,
            Self::Board(BoardOutcome::Checkmate { .. }) => GameResult::Loss,
            _ => GameResult::Draw,
        }
    }
}

impl fmt::Display for GameOutcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Board(BoardOutcome::Checkmate { winner }) => {
                write!(f, "Checkmate — {winner:?} won")
            }
            Self::Board(BoardOutcome::Stalemate) => f.write_str("Stalemate — draw"),
            Self::Board(BoardOutcome::InsufficientMaterial) => {
                f.write_str("Draw by insufficient material")
            }
            Self::Board(BoardOutcome::SeventyFiveMoveRule) => f.write_str("Draw by 75-move rule"),
            Self::FivefoldRepetition => f.write_str("Draw by fivefold repetition"),
        }
    }
}
