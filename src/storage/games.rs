use crate::storage::database::Database;
use crate::storage::errors::{Result, StorageError};
use crate::storage::models::{Game, GameResult, GameStatus, PlayerColor};
use rusqlite::{named_params, Row};

impl Database {
    /// Create a new game record with a generated ID
    pub fn create_game(
        &self,
        opponent_peer_id: String,
        my_color: PlayerColor,
        metadata: Option<serde_json::Value>,
    ) -> Result<Game> {
        self.create_game_with_id(
            self.generate_game_id(),
            opponent_peer_id,
            my_color,
            metadata,
        )
    }

    /// Create a new game record with a caller-supplied ID.
    ///
    /// Used when materializing an incoming invite that already carries the
    /// inviter's `game_id`. Duplicate IDs return
    /// [`StorageError::ConstraintViolation`].
    pub fn create_game_with_id(
        &self,
        id: String,
        opponent_peer_id: String,
        my_color: PlayerColor,
        metadata: Option<serde_json::Value>,
    ) -> Result<Game> {
        self.with_connection(|conn| {
            Self::create_game_on(conn, id, opponent_peer_id, my_color, metadata)
        })
    }

    pub(crate) fn create_game_on(
        conn: &rusqlite::Connection,
        id: String,
        opponent_peer_id: String,
        my_color: PlayerColor,
        metadata: Option<serde_json::Value>,
    ) -> Result<Game> {
        if opponent_peer_id.trim().is_empty() {
            return Err(StorageError::invalid_data(
                "game.opponent_peer_id",
                "peer ID must not be blank",
            ));
        }
        if id.is_empty() {
            return Err(StorageError::invalid_data(
                "game.id",
                "game ID must not be empty",
            ));
        }

        let now = Self::current_timestamp();

        let game = Game {
            id: id.clone(),
            opponent_peer_id,
            my_color,
            status: GameStatus::Pending,
            created_at: now,
            updated_at: now,
            completed_at: None,
            result: None,
            metadata,
        };

        // Serialize metadata outside the named_params! macro
        let serialized_metadata = game
            .metadata
            .as_ref()
            .map(|m| {
                serde_json::to_string(m)
                    .map_err(|e| StorageError::serialization_error("game metadata", e))
            })
            .transpose()?;

        conn.execute(
            r#"
                INSERT INTO games (
                    id, opponent_peer_id, my_color, status, 
                    created_at, updated_at, completed_at, result, metadata
                ) VALUES (
                    :id, :opponent_peer_id, :my_color, :status,
                    :created_at, :updated_at, :completed_at, :result, :metadata
                )
                "#,
            named_params! {
                ":id": game.id,
                ":opponent_peer_id": game.opponent_peer_id,
                ":my_color": game.my_color.as_str(),
                ":status": game.status.as_str(),
                ":created_at": game.created_at,
                ":updated_at": game.updated_at,
                ":completed_at": game.completed_at,
                ":result": game.result.as_ref().map(|r| r.as_str()),
                ":metadata": serialized_metadata,
            },
        )
        .map_err(|e| map_game_insert_error(e, &id))?;
        Ok(game)
    }

    /// Get a game by ID
    pub fn get_game(&self, game_id: &str) -> Result<Game> {
        self.with_connection(|conn| Self::get_game_on(conn, game_id))
    }

    pub(crate) fn get_game_on(conn: &rusqlite::Connection, game_id: &str) -> Result<Game> {
        conn.query_row(
            r#"
                SELECT id, opponent_peer_id, my_color, status, 
                       created_at, updated_at, completed_at, result, metadata
                FROM games 
                WHERE id = ?1
                "#,
            [game_id],
            game_from_row,
        )
        .map_err(|e| match e {
            rusqlite::Error::QueryReturnedNoRows => StorageError::game_not_found(game_id),
            _ => StorageError::ConnectionFailed(e),
        })
    }

    /// Update activity without changing lifecycle fields.
    pub(crate) fn touch_game_on(conn: &rusqlite::Connection, game_id: &str) -> Result<()> {
        let changed = conn.execute(
            "UPDATE games SET updated_at = ?1 WHERE id = ?2",
            (Self::current_timestamp(), game_id),
        )?;
        if changed == 0 {
            return Err(StorageError::game_not_found(game_id));
        }
        Ok(())
    }

    /// Update game status
    pub fn update_game_status(&self, game_id: &str, status: GameStatus) -> Result<()> {
        let now = Self::current_timestamp();
        let completed_at = if matches!(status, GameStatus::Completed | GameStatus::Abandoned) {
            Some(now)
        } else {
            None
        };

        self.with_connection(|conn| {
            let rows_affected = conn.execute(
                r#"
                UPDATE games 
                SET status = ?1, updated_at = ?2, completed_at = ?3
                WHERE id = ?4
                "#,
                (status.as_str(), now, completed_at, game_id),
            )?;

            if rows_affected == 0 {
                return Err(StorageError::game_not_found(game_id));
            }

            Ok(())
        })
    }

    /// Update the local player's color for a game (e.g. finalize at accept time)
    pub fn update_game_color(&self, game_id: &str, my_color: PlayerColor) -> Result<()> {
        let now = Self::current_timestamp();

        self.with_connection(|conn| {
            let rows_affected = conn.execute(
                r#"
                UPDATE games 
                SET my_color = ?1, updated_at = ?2
                WHERE id = ?3
                "#,
                (my_color.as_str(), now, game_id),
            )?;

            if rows_affected == 0 {
                return Err(StorageError::game_not_found(game_id));
            }

            Ok(())
        })
    }

    /// Update the opponent peer ID, rejecting blank identities.
    pub fn update_opponent_peer_id(&self, game_id: &str, opponent_peer_id: &str) -> Result<()> {
        if opponent_peer_id.trim().is_empty() {
            return Err(StorageError::invalid_data(
                "game.opponent_peer_id",
                "peer ID must not be blank",
            ));
        }
        let now = Self::current_timestamp();

        self.with_connection(|conn| {
            let rows_affected = conn.execute(
                r#"
                UPDATE games 
                SET opponent_peer_id = ?1, updated_at = ?2
                WHERE id = ?3
                "#,
                (opponent_peer_id, now, game_id),
            )?;

            if rows_affected == 0 {
                return Err(StorageError::game_not_found(game_id));
            }

            Ok(())
        })
    }

    /// Update game result
    pub fn update_game_result(&self, game_id: &str, result: GameResult) -> Result<()> {
        self.with_connection(|conn| Self::update_game_result_on(conn, game_id, result))
    }

    pub(crate) fn update_game_result_on(
        conn: &rusqlite::Connection,
        game_id: &str,
        result: GameResult,
    ) -> Result<()> {
        let now = Self::current_timestamp();
        let rows_affected = conn.execute(
            r#"
                UPDATE games
                SET result = ?1, updated_at = ?2, status = ?3, completed_at = ?4
                WHERE id = ?5
                "#,
            (
                result.as_str(),
                now,
                GameStatus::Completed.as_str(),
                now,
                game_id,
            ),
        )?;

        if rows_affected == 0 {
            return Err(StorageError::game_not_found(game_id));
        }

        Ok(())
    }

    /// Get all games for a specific opponent
    pub fn get_games_with_opponent(&self, opponent_peer_id: &str) -> Result<Vec<Game>> {
        self.with_connection(|conn| {
            let mut stmt = conn.prepare(
                r#"
                SELECT id, opponent_peer_id, my_color, status, 
                       created_at, updated_at, completed_at, result, metadata
                FROM games 
                WHERE opponent_peer_id = ?1
                ORDER BY created_at DESC
                "#,
            )?;

            let game_iter = stmt.query_map([opponent_peer_id], game_from_row)?;
            let games = game_iter.collect::<std::result::Result<Vec<_>, _>>()?;
            Ok(games)
        })
    }

    /// Get games by status
    pub fn get_games_by_status(&self, status: GameStatus) -> Result<Vec<Game>> {
        self.with_connection(|conn| {
            let mut stmt = conn.prepare(
                r#"
                SELECT id, opponent_peer_id, my_color, status, 
                       created_at, updated_at, completed_at, result, metadata
                FROM games 
                WHERE status = ?1
                ORDER BY created_at DESC
                "#,
            )?;

            let game_iter = stmt.query_map([status.as_str()], game_from_row)?;
            let games = game_iter.collect::<std::result::Result<Vec<_>, _>>()?;
            Ok(games)
        })
    }

    /// Get recent games (limited count)
    pub fn get_recent_games(&self, limit: u32) -> Result<Vec<Game>> {
        self.with_connection(|conn| {
            let mut stmt = conn.prepare(
                r#"
                SELECT id, opponent_peer_id, my_color, status, 
                       created_at, updated_at, completed_at, result, metadata
                FROM games 
                ORDER BY created_at DESC
                LIMIT ?1
                "#,
            )?;

            let game_iter = stmt.query_map([limit], game_from_row)?;
            let games = game_iter.collect::<std::result::Result<Vec<_>, _>>()?;
            Ok(games)
        })
    }

    /// Get all games (ordered by most recent first)
    pub fn get_all_games(&self) -> Result<Vec<Game>> {
        self.with_connection(|conn| {
            let mut stmt = conn.prepare(
                r#"
                SELECT id, opponent_peer_id, my_color, status, 
                       created_at, updated_at, completed_at, result, metadata
                FROM games 
                ORDER BY updated_at DESC
                "#,
            )?;

            let game_iter = stmt.query_map([], game_from_row)?;
            let games = game_iter.collect::<std::result::Result<Vec<_>, _>>()?;
            Ok(games)
        })
    }

    /// Delete a game and all associated messages
    pub fn delete_game(&self, game_id: &str) -> Result<()> {
        self.with_connection(|conn| {
            let rows_affected = conn.execute("DELETE FROM games WHERE id = ?1", [game_id])?;

            if rows_affected == 0 {
                return Err(StorageError::game_not_found(game_id));
            }

            Ok(())
        })
    }
}

/// Map INSERT failures so duplicate primary keys surface as ConstraintViolation
fn map_game_insert_error(err: rusqlite::Error, game_id: &str) -> StorageError {
    match err {
        rusqlite::Error::SqliteFailure(ref sqlite_err, ref msg)
            if sqlite_err.code == rusqlite::ErrorCode::ConstraintViolation =>
        {
            StorageError::constraint_violation(
                "games",
                "id",
                msg.clone()
                    .unwrap_or_else(|| format!("duplicate game id: {game_id}")),
            )
        }
        other => StorageError::ConnectionFailed(other),
    }
}

/// Convert a database row to a Game struct
pub(crate) fn game_from_row(row: &Row) -> rusqlite::Result<Game> {
    let metadata_str: Option<String> = row.get("metadata")?;
    let metadata = match metadata_str {
        Some(s) => Some(serde_json::from_str(&s).map_err(|_e| {
            rusqlite::Error::InvalidColumnType(
                0,
                "metadata".to_string(),
                rusqlite::types::Type::Text,
            )
        })?),
        None => None,
    };

    let my_color_str: String = row.get("my_color")?;
    let my_color = my_color_str.parse::<PlayerColor>().map_err(|_e| {
        rusqlite::Error::InvalidColumnType(0, "my_color".to_string(), rusqlite::types::Type::Text)
    })?;

    let status_str: String = row.get("status")?;
    let status = status_str.parse::<GameStatus>().map_err(|_e| {
        rusqlite::Error::InvalidColumnType(0, "status".to_string(), rusqlite::types::Type::Text)
    })?;

    let result_str: Option<String> = row.get("result")?;
    let result = match result_str {
        Some(s) => Some(s.parse::<GameResult>().map_err(|_e| {
            rusqlite::Error::InvalidColumnType(0, "result".to_string(), rusqlite::types::Type::Text)
        })?),
        None => None,
    };

    Ok(Game {
        id: row.get("id")?,
        opponent_peer_id: row.get("opponent_peer_id")?,
        my_color,
        status,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
        completed_at: row.get("completed_at")?,
        result,
        metadata,
    })
}
