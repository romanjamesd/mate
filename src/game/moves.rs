use super::GameOutcome;
use crate::chess::{Board, BoardOutcome, ChessError, Move as ChessMove};
use crate::game::chronology::{commit_move, CommitOutcome, MoveActor, MoveCommitError};
use crate::game::ops::{load_chronology, GameOps, GameOpsError};
use crate::messages::chess::Move as MoveMessage;
use crate::storage::{models::GameStatus, Database};

/// Move processing result type
pub type MoveResult<T> = Result<T, MoveProcessingError>;

/// Errors that can occur during move processing
#[derive(Debug)]
pub enum MoveProcessingError {
    /// Game operations error
    GameOps(GameOpsError),
    /// Chess engine validation error
    Chess(ChessError),
    /// Invalid move format or content
    InvalidMove(String),
    /// Game is not in a state that allows moves
    InvalidGameState(String),
    /// Authoritative commit rejection or persistence failure
    Commit(MoveCommitError),
    /// Database transaction error
    TransactionError(String),
    /// Board state verification error
    BoardStateError(String),
    /// Move history inconsistency
    HistoryError(String),
}

impl std::fmt::Display for MoveProcessingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MoveProcessingError::Commit(e) => write!(f, "Move commit error: {e}"),
            MoveProcessingError::GameOps(e) => write!(f, "Game operations error: {}", e),
            MoveProcessingError::Chess(e) => write!(f, "Chess validation error: {}", e),
            MoveProcessingError::InvalidMove(e) => write!(f, "Invalid move: {}", e),
            MoveProcessingError::InvalidGameState(e) => write!(f, "Invalid game state: {}", e),
            MoveProcessingError::TransactionError(e) => write!(f, "Transaction error: {}", e),
            MoveProcessingError::BoardStateError(e) => write!(f, "Board state error: {}", e),
            MoveProcessingError::HistoryError(e) => write!(f, "Move history error: {}", e),
        }
    }
}

impl std::error::Error for MoveProcessingError {}

impl From<GameOpsError> for MoveProcessingError {
    fn from(err: GameOpsError) -> Self {
        MoveProcessingError::GameOps(err)
    }
}

impl From<ChessError> for MoveProcessingError {
    fn from(err: ChessError) -> Self {
        MoveProcessingError::Chess(err)
    }
}

impl From<MoveCommitError> for MoveProcessingError {
    fn from(err: MoveCommitError) -> Self {
        Self::Commit(err)
    }
}

/// Move processing result with detailed information
#[derive(Debug, Clone)]
pub struct MoveProcessingResult {
    pub game_id: String,
    pub move_notation: String,
    pub board_state_hash: String,
    pub move_number: u32,
    pub is_capture: bool,
    pub is_check: bool,
    pub is_checkmate: bool,
    pub updated_board: Board,
}

/// Validated move ready to send / commit — no DB write yet.
#[derive(Debug, Clone)]
pub struct PreparedMove {
    pub game_id: String,
    pub move_message: MoveMessage,
    pub ply: u32,
    pub updated_board: Board,
    pub is_capture: bool,
    pub is_check: bool,
    pub is_checkmate: bool,
}

/// Transaction-safe move processor
pub struct MoveProcessor<'a> {
    game_ops: GameOps<'a>,
}

impl<'a> MoveProcessor<'a> {
    /// Create a new move processor
    pub fn new(database: &'a Database) -> Self {
        Self {
            game_ops: GameOps::new(database),
        }
    }

    /// Validate, parse, and build a wire `Move` without persisting.
    pub fn prepare_move(&self, game_id: &str, move_notation: &str) -> MoveResult<PreparedMove> {
        let loaded = load_chronology(self.game_ops.database, game_id)?;
        self.validate_move_preconditions(&loaded.game, move_notation, loaded.chronology.outcome())?;
        let board = &loaded.chronology.board;
        if !self.game_ops.is_your_turn(&loaded.game, board)? {
            return Err(MoveProcessingError::InvalidGameState(
                "It's not your turn to move".to_string(),
            ));
        }
        let ply = loaded.chronology.next_ply().map_err(GameOpsError::from)?;
        let chess_move = self.parse_and_validate_move(move_notation, board)?;
        let mut updated_board = board.clone();
        updated_board.make_move(chess_move)?;

        let board_hash = crate::messages::chess::hash_board_state(&updated_board);
        let move_message = MoveMessage::new(
            game_id.to_string(),
            ply,
            move_notation.to_string(),
            board_hash,
        );

        let move_info = self.analyze_move(board, &updated_board, chess_move)?;

        Ok(PreparedMove {
            game_id: game_id.to_string(),
            move_message,
            ply,
            updated_board,
            is_capture: move_info.is_capture,
            is_check: move_info.is_check,
            is_checkmate: move_info.is_checkmate,
        })
    }

    /// Revalidate and atomically persist a prepared local payload.
    /// Wire callers must first verify a correlated ACK from the opponent.
    pub fn commit_local_move(
        &self,
        prepared: &PreparedMove,
        self_peer_id: &str,
    ) -> Result<CommitOutcome, MoveCommitError> {
        commit_move(
            self.game_ops.database,
            &prepared.game_id,
            &prepared.move_message,
            MoveActor::Local { self_peer_id },
        )
    }

    /// Prepare then commit — convenience for DB-only callers (e.g. tests).
    pub fn process_move(
        &self,
        game_id: &str,
        move_notation: &str,
    ) -> MoveResult<MoveProcessingResult> {
        let prepared = self.prepare_move(game_id, move_notation)?;
        self.commit_local_move(&prepared, "self")?;

        Ok(MoveProcessingResult {
            game_id: prepared.game_id,
            move_notation: prepared.move_message.chess_move.clone(),
            board_state_hash: prepared.move_message.board_state_hash.clone(),
            move_number: prepared.ply,
            is_capture: prepared.is_capture,
            is_check: prepared.is_check,
            is_checkmate: prepared.is_checkmate,
            updated_board: prepared.updated_board,
        })
    }

    /// Validate a move without applying it
    pub fn validate_move(
        &self,
        game_id: &str,
        move_notation: &str,
        validate_turn: bool,
    ) -> MoveResult<bool> {
        let game_state = self.game_ops.reconstruct_game_state(game_id)?;
        self.validate_move_preconditions(&game_state.game, move_notation, game_state.outcome)?;

        // Check turn if requested
        if validate_turn && !game_state.your_turn {
            return Ok(false);
        }

        // Try to parse and apply the move
        match self.parse_and_validate_move(move_notation, &game_state.board) {
            Ok(chess_move) => {
                let mut test_board = game_state.board.clone();
                match test_board.make_move(chess_move) {
                    Ok(()) => Ok(true),
                    Err(_) => Ok(false),
                }
            }
            Err(_) => Ok(false),
        }
    }

    /// Get all legal moves for current position
    pub fn get_legal_moves(&self, game_id: &str) -> MoveResult<Vec<String>> {
        let state = self.game_ops.reconstruct_game_state(game_id)?;
        if state.outcome.is_some() || state.game.status != GameStatus::Active {
            return Ok(Vec::new());
        }
        Ok(state
            .board
            .legal_moves()
            .iter()
            .map(ToString::to_string)
            .collect())
    }

    /// Get move history with analysis
    pub fn get_move_history_with_analysis(
        &self,
        game_id: &str,
    ) -> MoveResult<Vec<MoveHistoryEntry>> {
        let loaded = load_chronology(self.game_ops.database, game_id)?;
        self.analyze_history(&loaded)
    }

    /// Keep the displayed result and annotations on the same database snapshot.
    pub fn state_with_history(
        &self,
        game_id: &str,
    ) -> MoveResult<(super::GameState, Vec<MoveHistoryEntry>)> {
        let loaded = load_chronology(self.game_ops.database, game_id)?;
        let history = self.analyze_history(&loaded)?;
        Ok((self.game_ops.state_from_chronology(loaded)?, history))
    }

    fn analyze_history(
        &self,
        loaded: &super::ops::LoadedChronology,
    ) -> MoveResult<Vec<MoveHistoryEntry>> {
        let mut history = Vec::new();
        let mut board = Board::new();
        for ((move_message, &chess_move), row) in loaded
            .chronology
            .moves
            .iter()
            .zip(&loaded.chronology.history)
            .zip(&loaded.rows)
        {
            let old_board = board.clone();
            board.make_move(chess_move)?;
            let info = self.analyze_move(&old_board, &board, chess_move)?;
            history.push(MoveHistoryEntry {
                move_number: move_message.ply,
                notation: move_message.chess_move.clone(),
                timestamp: row.created_at,
                is_capture: info.is_capture,
                is_check: info.is_check,
                is_checkmate: info.is_checkmate,
                board_hash: move_message.board_state_hash.clone(),
            });
        }

        Ok(history)
    }

    /// Validate move preconditions
    fn validate_move_preconditions(
        &self,
        game: &crate::storage::Game,
        move_notation: &str,
        outcome: Option<GameOutcome>,
    ) -> MoveResult<()> {
        if game.status != GameStatus::Active {
            return Err(MoveProcessingError::InvalidGameState(format!(
                "Game is not active (status: {:?})",
                game.status
            )));
        }

        if let Some(outcome) = outcome {
            return Err(MoveProcessingError::InvalidGameState(format!(
                "game is over: {outcome}"
            )));
        }

        // Basic move notation validation
        if move_notation.trim().is_empty() {
            return Err(MoveProcessingError::InvalidMove(
                "Move notation cannot be empty".to_string(),
            ));
        }

        // Security validation
        crate::messages::chess::security::validate_secure_chess_move(move_notation, &game.id)
            .map_err(|e| {
                MoveProcessingError::InvalidMove(format!("Security validation failed: {e}"))
            })?;

        Ok(())
    }

    /// Parse and validate move notation
    fn parse_and_validate_move(&self, move_notation: &str, board: &Board) -> MoveResult<ChessMove> {
        ChessMove::from_str_with_color(move_notation, board.active_color()).map_err(|e| {
            MoveProcessingError::InvalidMove(format!("Failed to parse move '{move_notation}': {e}"))
        })
    }

    /// Analyze move characteristics
    fn analyze_move(
        &self,
        old_board: &Board,
        new_board: &Board,
        chess_move: ChessMove,
    ) -> MoveResult<MoveAnalysis> {
        let is_check = new_board.is_in_check();
        Ok(MoveAnalysis {
            is_capture: old_board.is_capture(chess_move),
            is_check,
            is_checkmate: is_check
                && matches!(new_board.outcome(), Some(BoardOutcome::Checkmate { .. })),
        })
    }
}

/// Move analysis result
#[derive(Debug, Clone)]
struct MoveAnalysis {
    is_capture: bool,
    is_check: bool,
    is_checkmate: bool,
}

/// Move history entry with analysis
#[derive(Debug, Clone)]
pub struct MoveHistoryEntry {
    pub move_number: u32,
    pub notation: String,
    pub timestamp: i64,
    pub is_capture: bool,
    pub is_check: bool,
    pub is_checkmate: bool,
    pub board_hash: String,
}
