use super::moves::Move;
use super::{ChessError, Color, Piece, PieceType, Position};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::str::FromStr;

/// Castling rights for both players
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CastlingRights {
    pub white_kingside: bool,
    pub white_queenside: bool,
    pub black_kingside: bool,
    pub black_queenside: bool,
}

impl CastlingRights {
    /// Create new castling rights with all castling available
    pub fn new() -> Self {
        Self {
            white_kingside: true,
            white_queenside: true,
            black_kingside: true,
            black_queenside: true,
        }
    }

    /// Create castling rights from FEN notation (e.g., "KQkq", "Kq", "-")
    pub fn from_fen(fen: &str) -> Result<Self, ChessError> {
        if fen == "-" {
            return Ok(Self {
                white_kingside: false,
                white_queenside: false,
                black_kingside: false,
                black_queenside: false,
            });
        }

        let mut rights = Self {
            white_kingside: false,
            white_queenside: false,
            black_kingside: false,
            black_queenside: false,
        };

        for c in fen.chars() {
            match c {
                'K' => rights.white_kingside = true,
                'Q' => rights.white_queenside = true,
                'k' => rights.black_kingside = true,
                'q' => rights.black_queenside = true,
                _ => {
                    return Err(ChessError::InvalidFen(format!(
                        "Invalid castling rights character '{c}' (valid: K, Q, k, q, or - for none)"
                    )))
                }
            }
        }

        Ok(rights)
    }

    /// Convert to FEN notation
    pub fn to_fen(&self) -> String {
        let mut result = String::new();

        if self.white_kingside {
            result.push('K');
        }
        if self.white_queenside {
            result.push('Q');
        }
        if self.black_kingside {
            result.push('k');
        }
        if self.black_queenside {
            result.push('q');
        }

        if result.is_empty() {
            "-".to_string()
        } else {
            result
        }
    }

    /// Remove castling rights for a color (when king moves)
    pub fn remove_all_for_color(&mut self, color: Color) {
        match color {
            Color::White => {
                self.white_kingside = false;
                self.white_queenside = false;
            }
            Color::Black => {
                self.black_kingside = false;
                self.black_queenside = false;
            }
        }
    }

    /// Remove castling rights for a specific rook (when rook moves)
    pub fn remove_rook_rights(&mut self, rook_position: Position) {
        match (rook_position.file, rook_position.rank) {
            (0, 0) => self.white_queenside = false, // a1 rook
            (7, 0) => self.white_kingside = false,  // h1 rook
            (0, 7) => self.black_queenside = false, // a8 rook
            (7, 7) => self.black_kingside = false,  // h8 rook
            _ => {}                                 // Not a corner rook
        }
    }
}

impl Default for CastlingRights {
    fn default() -> Self {
        Self::new()
    }
}

/// Represents a chess board with piece positions and game state
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Board {
    /// 8x8 array representing the chess board squares
    /// squares[rank][file] where rank 0 = rank 1, file 0 = file a
    squares: [[Option<Piece>; 8]; 8],

    /// Current player to move (White or Black)
    active_color: Color,

    /// Move counter (increments after Black's move)
    fullmove_number: u16,

    /// Halfmove counter for 50-move rule (resets on pawn moves and captures)
    halfmove_clock: u16,

    /// Castling rights for both players
    pub(super) castling_rights: CastlingRights,

    /// En passant target square (if available)
    pub(super) en_passant_target: Option<Position>,
}

impl Board {
    /// Create a new board with the standard starting position
    pub fn new() -> Self {
        let mut board = Self {
            squares: [[None; 8]; 8],
            active_color: Color::White,
            fullmove_number: 1,
            halfmove_clock: 0,
            castling_rights: CastlingRights::new(),
            en_passant_target: None,
        };

        // Set up starting position
        board.setup_starting_position();
        board
    }

    /// Get the piece at the specified position, if any
    pub fn get_piece(&self, pos: Position) -> Option<Piece> {
        // Validate position bounds
        if pos.file > 7 || pos.rank > 7 {
            return None;
        }

        self.squares[pos.rank as usize][pos.file as usize]
    }

    /// Set a piece at the specified position
    pub fn set_piece(&mut self, pos: Position, piece: Option<Piece>) -> Result<(), ChessError> {
        // Validate position bounds
        if pos.file > 7 || pos.rank > 7 {
            let file = pos.file;
            let rank = pos.rank;
            return Err(ChessError::InvalidPosition(format!(
                "Position {pos}({file},{rank}) is out of bounds"
            )));
        }

        self.squares[pos.rank as usize][pos.file as usize] = piece;
        Ok(())
    }

    /// Get the current active color (player to move)
    pub fn active_color(&self) -> Color {
        self.active_color
    }

    /// Get the current fullmove number
    pub fn fullmove_number(&self) -> u16 {
        self.fullmove_number
    }

    /// Get the current halfmove clock
    pub fn halfmove_clock(&self) -> u16 {
        self.halfmove_clock
    }

    /// Set up the standard chess starting position
    fn setup_starting_position(&mut self) {
        // Clear the board first
        self.squares = [[None; 8]; 8];

        // Set up white pieces (rank 0 and 1)
        let white_back_rank = [
            PieceType::Rook,
            PieceType::Knight,
            PieceType::Bishop,
            PieceType::Queen,
            PieceType::King,
            PieceType::Bishop,
            PieceType::Knight,
            PieceType::Rook,
        ];

        for (file, &piece_type) in white_back_rank.iter().enumerate() {
            self.squares[0][file] = Some(Piece::new(piece_type, Color::White));
        }

        // White pawns on rank 1
        for file in 0..8 {
            self.squares[1][file] = Some(Piece::new(PieceType::Pawn, Color::White));
        }

        // Set up black pieces (rank 6 and 7)
        let black_back_rank = [
            PieceType::Rook,
            PieceType::Knight,
            PieceType::Bishop,
            PieceType::Queen,
            PieceType::King,
            PieceType::Bishop,
            PieceType::Knight,
            PieceType::Rook,
        ];

        for (file, &piece_type) in black_back_rank.iter().enumerate() {
            self.squares[7][file] = Some(Piece::new(piece_type, Color::Black));
        }

        // Black pawns on rank 6
        for file in 0..8 {
            self.squares[6][file] = Some(Piece::new(PieceType::Pawn, Color::Black));
        }
    }

    /// Create a board from a FEN (Forsyth-Edwards Notation) string
    /// FEN format: piece_placement active_color castling_rights en_passant halfmove fullmove
    /// Example: "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1"
    pub fn from_fen(fen: &str) -> Result<Board, ChessError> {
        // Handle empty or whitespace-only FEN strings
        let fen = fen.trim();
        if fen.is_empty() {
            return Err(ChessError::InvalidFen(
                "FEN string cannot be empty".to_string(),
            ));
        }

        // Step 4.2: Split and validate FEN fields
        let parts: Vec<&str> = fen.split_whitespace().collect();

        // Validate exactly 6 fields are present
        if parts.len() != 6 {
            let found_count = parts.len();
            return Err(ChessError::InvalidFen(format!(
                "FEN must have exactly 6 fields (piece_placement active_color castling_rights en_passant halfmove fullmove), found {found_count}"
            )));
        }

        // Extract each field into named variables
        let [piece_placement, active_color, castling_rights, en_passant, halfmove_str, fullmove_str] =
            parts.as_slice()
        else {
            unreachable!()
        };

        // Validate that no field is empty
        if piece_placement.is_empty() {
            return Err(ChessError::InvalidFen(
                "Piece placement field cannot be empty".to_string(),
            ));
        }
        if active_color.is_empty() {
            return Err(ChessError::InvalidFen(
                "Active color field cannot be empty".to_string(),
            ));
        }
        if castling_rights.is_empty() {
            return Err(ChessError::InvalidFen(
                "Castling rights field cannot be empty".to_string(),
            ));
        }
        if en_passant.is_empty() {
            return Err(ChessError::InvalidFen(
                "En passant field cannot be empty".to_string(),
            ));
        }
        if halfmove_str.is_empty() {
            return Err(ChessError::InvalidFen(
                "Halfmove clock field cannot be empty".to_string(),
            ));
        }
        if fullmove_str.is_empty() {
            return Err(ChessError::InvalidFen(
                "Fullmove number field cannot be empty".to_string(),
            ));
        }

        // Step 4.3: Parse Piece Placement (Field 1)
        let ranks: Vec<&str> = piece_placement.split('/').collect();
        if ranks.len() != 8 {
            let found_ranks = ranks.len();
            return Err(ChessError::InvalidFen(format!(
                "Piece placement must have exactly 8 ranks separated by '/', found {found_ranks}"
            )));
        }

        // Initialize empty board
        let mut squares = [[None; 8]; 8];

        // Parse each rank (iterate from rank 8 to rank 1)
        for (rank_idx, rank_str) in ranks.iter().enumerate() {
            let board_rank = 7 - rank_idx; // FEN rank 8 = board_rank 7
            let fen_rank_number = 8 - rank_idx; // For error messages

            if rank_str.is_empty() {
                return Err(ChessError::InvalidFen(format!(
                    "Rank {fen_rank_number} cannot be empty"
                )));
            }

            let mut file = 0;

            for c in rank_str.chars() {
                if file >= 8 {
                    let position = file + 1;
                    return Err(ChessError::InvalidFen(format!(
                        "Rank {fen_rank_number} has more than 8 squares (found character '{c}' at position {position})"
                    )));
                }

                if c.is_ascii_digit() {
                    // Skip empty squares
                    let empty_squares = c.to_digit(10).unwrap() as usize;
                    if empty_squares == 0 || empty_squares > 8 {
                        return Err(ChessError::InvalidFen(format!(
                            "Invalid empty square count '{c}' in rank {fen_rank_number} (must be 1-8)"
                        )));
                    }
                    if file + empty_squares > 8 {
                        let current_position = file + 1;
                        return Err(ChessError::InvalidFen(format!(
                            "Empty square count '{c}' in rank {fen_rank_number} would exceed 8 squares (current position: {current_position})"
                        )));
                    }
                    file += empty_squares;
                } else {
                    // Place piece - validate character first
                    if !c.is_ascii_alphabetic() {
                        let position = file + 1;
                        return Err(ChessError::InvalidFen(format!(
                            "Invalid character '{c}' in rank {fen_rank_number} at position {position} (expected piece letter or digit 1-8)"
                        )));
                    }
                    let piece = Self::char_to_piece(c).map_err(|_| {
                        let position = file + 1;
                        ChessError::InvalidFen(format!(
                            "Invalid piece character '{c}' in rank {fen_rank_number} at position {position} (valid pieces: KQRBNPkqrbnp)"
                        ))
                    })?;
                    squares[board_rank][file] = Some(piece);
                    file += 1;
                }
            }

            // Validate that we have exactly 8 squares per rank
            if file != 8 {
                return Err(ChessError::InvalidFen(format!(
                    "Rank {fen_rank_number} must represent exactly 8 squares, found {file} (check piece placement and empty square counts)"
                )));
            }
        }

        // Step 4.4: Parse Active Color (Field 2)
        let parsed_active_color = match *active_color {
            "w" => Color::White,
            "b" => Color::Black,
            _ => {
                return Err(ChessError::InvalidFen(format!(
                    "Invalid active color '{active_color}' (must be 'w' for White or 'b' for Black)"
                )))
            }
        };

        // Step 4.5: Parse Castling Rights (Field 3)
        // Validate castling rights format more thoroughly
        if *castling_rights != "-" {
            // Check for invalid characters
            for c in castling_rights.chars() {
                if !"KQkq".contains(c) {
                    return Err(ChessError::InvalidFen(format!(
                        "Invalid character '{c}' in castling rights '{castling_rights}' (valid characters: K, Q, k, q, or '-' for none)"
                    )));
                }
            }

            // Check for duplicate characters
            let mut seen_chars = std::collections::HashSet::new();
            for c in castling_rights.chars() {
                if !seen_chars.insert(c) {
                    return Err(ChessError::InvalidFen(format!(
                        "Duplicate character '{c}' in castling rights '{castling_rights}'"
                    )));
                }
            }

            // Check if castling rights are in conventional order
            let chars: Vec<char> = castling_rights.chars().collect();
            let expected_order = ['K', 'Q', 'k', 'q'];
            let mut last_valid_index = -1i32;

            for &c in &chars {
                if let Some(pos) = expected_order.iter().position(|&x| x == c) {
                    if (pos as i32) < last_valid_index {
                        return Err(ChessError::InvalidFen(format!(
                            "Castling rights '{castling_rights}' not in conventional order (expected order: KQkq)"
                        )));
                    }
                    last_valid_index = pos as i32;
                }
            }
        } else if castling_rights.len() != 1 {
            return Err(ChessError::InvalidFen(format!(
                "Invalid castling rights '{castling_rights}' (use '-' for no castling rights)"
            )));
        }

        // Step 4.6: Parse En Passant Target (Field 4)
        if *en_passant != "-" {
            // Validate it's a valid square notation (e.g., "e3", "d6")
            if en_passant.len() != 2 {
                return Err(ChessError::InvalidFen(format!(
                    "Invalid en passant target '{en_passant}' (must be 2 characters like 'e3' or '-' for none)"
                )));
            }
            let file_char = en_passant.chars().nth(0).unwrap();
            let rank_char = en_passant.chars().nth(1).unwrap();

            if !('a'..='h').contains(&file_char) {
                return Err(ChessError::InvalidFen(format!(
                    "Invalid file '{file_char}' in en passant target '{en_passant}' (must be a-h)"
                )));
            }
            if !('1'..='8').contains(&rank_char) {
                return Err(ChessError::InvalidFen(format!(
                    "Invalid rank '{rank_char}' in en passant target '{en_passant}' (must be 1-8)"
                )));
            }

            // Additional validation: en passant target should be on rank 3 or 6
            let rank_num = rank_char.to_digit(10).unwrap() as u8;
            if rank_num != 3 && rank_num != 6 {
                return Err(ChessError::InvalidFen(format!(
                    "Invalid en passant target '{en_passant}' (en passant squares must be on rank 3 or 6)"
                )));
            }
        } else if en_passant.len() != 1 {
            return Err(ChessError::InvalidFen(format!(
                "Invalid en passant field '{en_passant}' (use '-' for no en passant)"
            )));
        }

        // Step 4.7: Parse Halfmove Clock (Field 5)
        let halfmove_clock = halfmove_str.parse::<u16>().map_err(|e| {
            ChessError::InvalidFen(format!(
                "Invalid halfmove clock '{halfmove_str}' (expected 0 through 65535): {e}"
            ))
        })?;

        // Step 4.8: Parse Fullmove Number (Field 6)
        let fullmove_number = fullmove_str.parse::<u16>().map_err(|e| {
            ChessError::InvalidFen(format!(
                "Invalid fullmove number '{fullmove_str}' (must be a positive integer): {e}"
            ))
        })?;

        if fullmove_number == 0 {
            return Err(ChessError::InvalidFen(
                "Fullmove number must be at least 1".to_string(),
            ));
        }

        // Validate reasonable range for fullmove number
        if fullmove_number > 9999 {
            return Err(ChessError::InvalidFen(format!(
                "Fullmove number {fullmove_number} is unusually high (games rarely exceed 200 moves)"
            )));
        }

        // Step 4.9: Create and Return Board
        Ok(Board {
            squares,
            active_color: parsed_active_color,
            halfmove_clock,
            fullmove_number,
            castling_rights: CastlingRights::from_fen(castling_rights)?,
            en_passant_target: if *en_passant == "-" {
                None
            } else {
                Some(
                    Position::from_str(en_passant)
                        .map_err(|e| ChessError::InvalidFen(e.to_string()))?,
                )
            },
        })
    }

    /// Converts the current board state to FEN notation
    /// Returns a string in standard FEN format with 6 space-separated fields
    pub fn to_fen(&self) -> String {
        let position = self.fen_position();
        let halfmove = self.halfmove_clock;
        let fullmove = self.fullmove_number;
        format!("{position} {halfmove} {fullmove}")
    }

    pub(super) fn fen_position(&self) -> String {
        let piece_placement = self.generate_piece_placement();
        let active_color = match self.active_color {
            Color::White => "w",
            Color::Black => "b",
        };
        let castling_rights = self.castling_rights.to_fen();
        let en_passant = match self.en_passant_target {
            Some(pos) => pos.to_string(),
            None => "-".to_string(),
        };
        format!("{piece_placement} {active_color} {castling_rights} {en_passant}")
    }

    /// Generate the piece placement portion of FEN notation
    /// Iterates through ranks 8 down to 1, converting pieces to FEN characters
    /// and optimizing consecutive empty squares into numbers
    fn generate_piece_placement(&self) -> String {
        let mut ranks = Vec::with_capacity(8);

        // Iterate through ranks 8 down to 1 (board indices 7 down to 0)
        for rank_idx in (0..8).rev() {
            let mut rank_string = String::new();
            let mut empty_count = 0;

            // Iterate through files a-h (columns 0-7)
            for file_idx in 0..8 {
                match self.squares[rank_idx][file_idx] {
                    Some(piece) => {
                        // If we have accumulated empty squares, add the count first
                        if empty_count > 0 {
                            rank_string.push_str(&empty_count.to_string());
                            empty_count = 0;
                        }
                        // Add the piece character
                        rank_string.push(self.piece_to_fen_char(&piece));
                    }
                    None => {
                        // Count consecutive empty squares
                        empty_count += 1;
                    }
                }
            }

            // Add any remaining empty squares at the end of the rank
            if empty_count > 0 {
                rank_string.push_str(&empty_count.to_string());
            }

            ranks.push(rank_string);
        }

        ranks.join("/")
    }

    /// Convert a piece to its FEN character representation
    /// White pieces: uppercase letters (PRNBQK)
    /// Black pieces: lowercase letters (prnbqk)
    fn piece_to_fen_char(&self, piece: &Piece) -> char {
        let base_char = match piece.piece_type {
            PieceType::Pawn => 'P',
            PieceType::Rook => 'R',
            PieceType::Knight => 'N',
            PieceType::Bishop => 'B',
            PieceType::Queen => 'Q',
            PieceType::King => 'K',
        };

        match piece.color {
            Color::White => base_char,
            Color::Black => base_char.to_ascii_lowercase(),
        }
    }

    /// Helper function to convert FEN piece character to Piece
    fn char_to_piece(c: char) -> Result<Piece, ChessError> {
        let (piece_type, color) = match c {
            'K' => (PieceType::King, Color::White),
            'Q' => (PieceType::Queen, Color::White),
            'R' => (PieceType::Rook, Color::White),
            'B' => (PieceType::Bishop, Color::White),
            'N' => (PieceType::Knight, Color::White),
            'P' => (PieceType::Pawn, Color::White),
            'k' => (PieceType::King, Color::Black),
            'q' => (PieceType::Queen, Color::Black),
            'r' => (PieceType::Rook, Color::Black),
            'b' => (PieceType::Bishop, Color::Black),
            'n' => (PieceType::Knight, Color::Black),
            'p' => (PieceType::Pawn, Color::Black),
            _ => {
                return Err(ChessError::InvalidFen(format!(
                    "Invalid piece character '{c}'"
                )))
            }
        };
        Ok(Piece::new(piece_type, color))
    }

    /// Display the board as ASCII art from White's perspective
    /// Shows rank 8 at the top, rank 1 at the bottom
    /// Includes coordinate labels (a-h files, 1-8 ranks)
    pub fn to_ascii(&self) -> String {
        let mut result = String::new();

        // Top file labels
        result.push_str("  a b c d e f g h\n");

        // Display each rank from 8 down to 1 (White's perspective)
        for display_rank in (0..8).rev() {
            let rank_number = display_rank + 1;

            // Left rank label
            result.push_str(&format!("{rank_number} "));

            // Display each file from a to h
            for file in 0..8 {
                let piece = self.squares[display_rank][file];
                let symbol = match piece {
                    Some(piece) => piece.to_string(),
                    None => ".".to_string(),
                };
                result.push_str(&symbol);

                // Add space between squares (except after the last square)
                if file < 7 {
                    result.push(' ');
                }
            }

            // Right rank label
            result.push_str(&format!(" {rank_number}\n"));
        }

        // Bottom file labels
        result.push_str("  a b c d e f g h");

        result
    }

    /// Apply a legal move. Rejected moves leave the board unchanged.
    pub fn make_move(&mut self, mv: Move) -> Result<(), ChessError> {
        if mv.from.file > 7 || mv.from.rank > 7 {
            return Err(ChessError::InvalidMove(format!(
                "Source position {:?} is out of bounds",
                mv.from
            )));
        }
        let source_piece = self.get_piece(mv.from).ok_or_else(|| {
            let from_pos = mv.from;
            ChessError::InvalidMove(format!("No piece at source position {from_pos}"))
        })?;

        // Ensure piece belongs to active player
        if source_piece.color != self.active_color {
            return Err(ChessError::InvalidMove(format!(
                "Cannot move {source_piece_color} piece when it's {active_color}'s turn",
                source_piece_color = source_piece.color,
                active_color = self.active_color
            )));
        }

        // Validate destination position bounds
        if mv.to.file > 7 || mv.to.rank > 7 {
            return Err(ChessError::InvalidMove(format!(
                "Destination position {to:?} is out of bounds",
                to = mv.to
            )));
        }

        // Check for friendly fire (can't capture own pieces)
        if let Some(dest_piece) = self.get_piece(mv.to) {
            if dest_piece.color == self.active_color {
                return Err(ChessError::InvalidMove(format!(
                    "Cannot capture own piece at {to}",
                    to = mv.to
                )));
            }
        }

        let is_pawn_move = source_piece.piece_type == PieceType::Pawn;

        let promotion_rank = if self.active_color == Color::White {
            7
        } else {
            0
        };
        if let Some(kind) = mv.promotion {
            if !is_pawn_move {
                return Err(ChessError::InvalidMove("Only pawns can be promoted".into()));
            }
            if mv.to.rank != promotion_rank {
                return Err(ChessError::InvalidMove(format!(
                    "Pawn promotion only allowed when reaching rank {}",
                    promotion_rank + 1
                )));
            }
            if matches!(kind, PieceType::King | PieceType::Pawn) {
                return Err(ChessError::InvalidMove(
                    "Cannot promote to a king or pawn".into(),
                ));
            }
        } else if is_pawn_move && mv.to.rank == promotion_rank {
            return Err(ChessError::InvalidMove(
                "Pawn promotion required when reaching the last rank".into(),
            ));
        }

        if !self.is_legal_move(mv) {
            return Err(ChessError::InvalidMove(
                self.illegal_move_reason(mv, source_piece.piece_type),
            ));
        }
        self.apply_move_unchecked(mv);
        Ok(())
    }

    /// Whether a legal move captures a piece, including en passant.
    pub fn is_capture(&self, mv: Move) -> bool {
        self.get_piece(mv.to).is_some()
            || (self.en_passant_target == Some(mv.to)
                && mv.from.file != mv.to.file
                && self
                    .get_piece(mv.from)
                    .is_some_and(|piece| piece.piece_type == PieceType::Pawn))
    }

    /// Requires a pseudo-legal move. King safety is checked separately.
    pub(super) fn apply_move_unchecked(&mut self, mv: Move) {
        let piece = self
            .get_piece(mv.from)
            .expect("generated move has a source");
        let pawn = piece.piece_type == PieceType::Pawn;
        let capture = self.get_piece(mv.to).is_some();
        self.update_castling_rights(&mv, &piece);

        if piece.piece_type == PieceType::King && mv.is_castling() {
            let (corner, through) = if mv.to.file == 6 { (7, 5) } else { (0, 3) };
            let row = &mut self.squares[mv.from.rank as usize];
            row[through] = row[corner].take();
        } else if pawn && mv.from.file != mv.to.file && !capture {
            // A diagonal pawn move to an empty square is always en passant.
            self.squares[mv.from.rank as usize][mv.to.file as usize] = None;
        }

        self.squares[mv.from.rank as usize][mv.from.file as usize] = None;
        self.squares[mv.to.rank as usize][mv.to.file as usize] = Some(Piece::new(
            mv.promotion.unwrap_or(piece.piece_type),
            piece.color,
        ));

        self.en_passant_target = None;
        if pawn && mv.from.rank.abs_diff(mv.to.rank) == 2 {
            self.set_en_passant_target(&mv);
        }
        self.update_move_counters(pawn, capture);
        self.active_color = self.active_color.opposite();
    }

    fn update_move_counters(&mut self, is_pawn_move: bool, is_capture: bool) {
        // Update halfmove clock (50-move rule)
        if is_pawn_move || is_capture {
            // Reset halfmove clock on pawn moves and captures
            self.halfmove_clock = 0;
        } else {
            // Increment halfmove clock
            self.halfmove_clock = self.halfmove_clock.saturating_add(1);
        }

        // Update fullmove number (increments after Black's move)
        if self.active_color == Color::Black {
            self.fullmove_number += 1;
        }
    }

    /// Update castling rights based on the move
    fn update_castling_rights(&mut self, mv: &Move, piece: &Piece) {
        // If king moves, remove all castling rights for that color
        if piece.piece_type == PieceType::King {
            self.castling_rights.remove_all_for_color(piece.color);
        }

        // If rook moves from a corner, remove corresponding castling rights
        if piece.piece_type == PieceType::Rook {
            self.castling_rights.remove_rook_rights(mv.from);
        }

        // If a rook is captured, remove corresponding castling rights
        if let Some(captured_piece) = self.get_piece(mv.to) {
            if captured_piece.piece_type == PieceType::Rook {
                self.castling_rights.remove_rook_rights(mv.to);
            }
        }
    }

    /// Set en passant target square for a two-square pawn move
    fn set_en_passant_target(&mut self, mv: &Move) {
        // Calculate the target square (the square the pawn "jumped over")
        let target_rank = match self.active_color {
            Color::White => mv.from.rank + 1, // White pawn moving up
            Color::Black => mv.from.rank - 1, // Black pawn moving down
        };

        self.en_passant_target = Some(Position::new_unchecked(mv.to.file, target_rank));
    }

    /// Generate a hash of the current board state
    ///
    /// This method creates a consistent hash value for the board state that includes:
    /// - All piece positions (squares array)
    /// - Active color (current player to move)
    /// - Move counters (fullmove_number and halfmove_clock)
    ///
    /// Identical board positions will produce identical hash values, making this
    /// suitable for board state comparison and integrity checking.
    pub fn hash_state(&self) -> u64 {
        let mut hasher = DefaultHasher::new();

        // Hash all relevant board state components
        self.hash(&mut hasher);

        hasher.finish()
    }
}

impl Default for Board {
    fn default() -> Self {
        Self::new()
    }
}
