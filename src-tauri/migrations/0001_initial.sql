-- SPDX-License-Identifier: GPL-3.0-or-later
-- CHESSLAB initial schema (migration 0001).
-- Reconciles docs/SPEC.md Part 6.2 verbatim with docs/DECISIONS.md ADR-013.
-- Contains 21 tables and 10 indexes. Do NOT add PRAGMA statements here.

CREATE TABLE settings (
  key TEXT PRIMARY KEY,
  value TEXT NOT NULL
);

CREATE TABLE identities (
  id INTEGER PRIMARY KEY,
  platform TEXT NOT NULL,
  username TEXT NOT NULL COLLATE NOCASE,
  UNIQUE(platform, username)
);

CREATE TABLE import_batches (
  id INTEGER PRIMARY KEY,
  source TEXT NOT NULL,
  file_name TEXT,
  created_at TEXT NOT NULL,
  found INTEGER DEFAULT 0,
  imported INTEGER DEFAULT 0,
  duplicates INTEGER DEFAULT 0,
  possible_variants INTEGER NOT NULL DEFAULT 0,
  unsupported_variants INTEGER NOT NULL DEFAULT 0,
  failed INTEGER DEFAULT 0,
  errors_json TEXT
);

CREATE TABLE games (
  id INTEGER PRIMARY KEY,
  uuid TEXT NOT NULL UNIQUE,
  original_pgn TEXT NOT NULL,
  normalized_pgn TEXT NOT NULL,
  start_fen TEXT NOT NULL,
  white TEXT,
  black TEXT,
  white_elo INTEGER,
  black_elo INTEGER,
  played_date TEXT,
  utc_time TEXT,
  result TEXT NOT NULL CHECK (result IN ('1-0','0-1','1/2-1/2','*')),
  termination TEXT,
  user_color TEXT CHECK (user_color IN ('white','black')),
  platform TEXT,
  site_link TEXT,
  time_control TEXT,
  base_seconds INTEGER,
  increment_seconds INTEGER,
  eco TEXT,
  opening_name TEXT,
  ply_count INTEGER NOT NULL,
  import_source TEXT NOT NULL,
  batch_id INTEGER REFERENCES import_batches(id),
  moves_hash TEXT NOT NULL,
  identity_hash TEXT NOT NULL,
  content_hash TEXT NOT NULL,
  version_group_id TEXT,
  is_primary INTEGER NOT NULL DEFAULT 1,
  analysis_status TEXT NOT NULL DEFAULT 'none'
    CHECK (analysis_status IN ('none','queued','partial','complete','failed')),
  current_run_id INTEGER,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  deleted_at TEXT,
  UNIQUE(identity_hash, content_hash)
);

CREATE TABLE game_tags (
  game_id INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE,
  name TEXT NOT NULL,
  value TEXT NOT NULL,
  PRIMARY KEY (game_id, name)
);

CREATE TABLE moves (
  game_id INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE,
  ply INTEGER NOT NULL,
  san TEXT NOT NULL,
  uci TEXT NOT NULL,
  fen_before TEXT NOT NULL,
  position_key TEXT NOT NULL,
  clock_after_ms INTEGER,
  time_spent_ms INTEGER,
  comment TEXT,
  nags TEXT,
  foreign_eval TEXT,
  material_white INTEGER,
  material_black INTEGER,
  PRIMARY KEY (game_id, ply)
);

CREATE TABLE engine_evals (
  cache_key TEXT PRIMARY KEY,
  fen TEXT NOT NULL,
  engine_name TEXT NOT NULL,
  engine_sha256 TEXT NOT NULL,
  limit_type TEXT NOT NULL,
  limit_value INTEGER NOT NULL,
  multipv INTEGER NOT NULL,
  searchmoves TEXT,
  tb_set TEXT,
  threads INTEGER,
  hash_mb INTEGER,
  depth INTEGER,
  nodes INTEGER,
  lines_json TEXT NOT NULL,
  bestmove TEXT,
  created_at TEXT NOT NULL
);

CREATE TABLE analysis_runs (
  id INTEGER PRIMARY KEY,
  game_id INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE,
  profile TEXT NOT NULL,
  settings_json TEXT NOT NULL,
  engine_name TEXT NOT NULL,
  classifier_version INTEGER NOT NULL,
  status TEXT NOT NULL CHECK (status IN ('running','paused','partial','complete','failed')),
  white_accuracy REAL,
  black_accuracy REAL,
  white_acpl REAL,
  black_acpl REAL,
  repertoire_deviation_json TEXT,
  started_at TEXT NOT NULL,
  finished_at TEXT
);

CREATE TABLE move_analysis (
  run_id INTEGER NOT NULL REFERENCES analysis_runs(id) ON DELETE CASCADE,
  ply INTEGER NOT NULL,
  eval_before_key TEXT,
  eval_played_key TEXT,
  before_cp_white INTEGER,
  before_mate_white INTEGER,
  after_cp_white INTEGER,
  after_mate_white INTEGER,
  best_uci TEXT,
  loss REAL,
  cpl INTEGER,
  move_accuracy REAL,
  classification TEXT,
  phase TEXT CHECK (phase IN ('opening','middlegame','endgame')),
  is_critical INTEGER DEFAULT 0,
  depth INTEGER,
  nodes INTEGER,
  alternatives_json TEXT,
  tags_json TEXT,
  explanation_json TEXT,
  PRIMARY KEY (run_id, ply)
);

CREATE TABLE motifs (
  id INTEGER PRIMARY KEY,
  run_id INTEGER NOT NULL REFERENCES analysis_runs(id) ON DELETE CASCADE,
  ply INTEGER NOT NULL,
  tag TEXT NOT NULL,
  direction TEXT CHECK (direction IN ('allowed','missed')),
  confidence TEXT NOT NULL CHECK (confidence IN ('confirmed','possible')),
  evidence_json TEXT NOT NULL
);

CREATE TABLE analysis_jobs (
  id INTEGER PRIMARY KEY,
  game_id INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE,
  profile_json TEXT NOT NULL,
  priority INTEGER NOT NULL DEFAULT 0,
  status TEXT NOT NULL CHECK (status IN ('queued','running','paused','done','failed','cancelled')),
  next_ply INTEGER NOT NULL DEFAULT 0,
  attempts INTEGER NOT NULL DEFAULT 0,
  last_error TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE UNIQUE INDEX one_active_job ON analysis_jobs(game_id)
  WHERE status IN ('queued','running','paused');

CREATE TABLE notes (
  id INTEGER PRIMARY KEY,
  game_id INTEGER REFERENCES games(id) ON DELETE CASCADE,
  ply INTEGER,
  fen TEXT,
  body TEXT NOT NULL,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE TABLE bookmarks (
  id INTEGER PRIMARY KEY,
  game_id INTEGER REFERENCES games(id) ON DELETE SET NULL,
  ply INTEGER,
  fen TEXT NOT NULL,
  title TEXT,
  created_at TEXT NOT NULL
);

CREATE TABLE user_variations (
  id INTEGER PRIMARY KEY,
  game_id INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE,
  from_ply INTEGER NOT NULL,
  moves_uci TEXT NOT NULL,
  comment TEXT,
  origin TEXT NOT NULL CHECK (origin IN ('user','engine')),
  created_at TEXT NOT NULL
);

CREATE TABLE journal_entries (
  id INTEGER PRIMARY KEY,
  game_id INTEGER REFERENCES games(id) ON DELETE SET NULL,
  body TEXT NOT NULL,
  created_at TEXT NOT NULL
);

CREATE TABLE repertoires (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL,
  color TEXT NOT NULL CHECK (color IN ('white','black')),
  created_at TEXT NOT NULL
);

CREATE TABLE repertoire_moves (
  id INTEGER PRIMARY KEY,
  repertoire_id INTEGER NOT NULL REFERENCES repertoires(id) ON DELETE CASCADE,
  position_key TEXT NOT NULL,
  fen TEXT NOT NULL,
  uci TEXT NOT NULL,
  san TEXT NOT NULL,
  is_preferred INTEGER NOT NULL DEFAULT 0,
  note TEXT,
  UNIQUE(repertoire_id, position_key, uci)
);

CREATE TABLE puzzles (
  id INTEGER PRIMARY KEY,
  fen TEXT NOT NULL,
  side TEXT NOT NULL CHECK (side IN ('white','black')),
  solution_json TEXT NOT NULL,
  accepted_json TEXT NOT NULL,
  explanation_json TEXT,
  themes TEXT,
  difficulty INTEGER CHECK (difficulty IS NULL OR difficulty BETWEEN 1 AND 5),
  source_game_id INTEGER REFERENCES games(id) ON DELETE SET NULL,
  source_ply INTEGER,
  status TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active','suspended','invalid')),
  ease REAL NOT NULL DEFAULT 2.5,
  interval_days INTEGER NOT NULL DEFAULT 0,
  repetitions INTEGER NOT NULL DEFAULT 0,
  lapses INTEGER NOT NULL DEFAULT 0,
  due_date TEXT,
  created_at TEXT NOT NULL,
  UNIQUE(fen, solution_json)
);

CREATE TABLE puzzle_attempts (
  id INTEGER PRIMARY KEY,
  puzzle_id INTEGER NOT NULL REFERENCES puzzles(id) ON DELETE CASCADE,
  solved INTEGER NOT NULL,
  used_hint INTEGER NOT NULL DEFAULT 0,
  duration_ms INTEGER,
  attempted_at TEXT NOT NULL
);

CREATE TABLE activity_log (
  id INTEGER PRIMARY KEY,
  kind TEXT NOT NULL,
  ref_id INTEGER,
  at TEXT NOT NULL
);

CREATE TABLE screenshot_sessions (
  id INTEGER PRIMARY KEY,
  status TEXT NOT NULL,
  images_json TEXT NOT NULL,
  detections_json TEXT,
  corrections_json TEXT,
  game_id INTEGER REFERENCES games(id) ON DELETE SET NULL,
  created_at TEXT NOT NULL
);

CREATE INDEX idx_games_date ON games(played_date) WHERE deleted_at IS NULL;
CREATE INDEX idx_games_filters ON games(user_color, result, eco, analysis_status);
CREATE INDEX idx_games_moves_hash ON games(moves_hash);
CREATE INDEX idx_moves_position ON moves(position_key);
CREATE INDEX idx_runs_game ON analysis_runs(game_id);
CREATE INDEX idx_ma_class ON move_analysis(classification);
CREATE INDEX idx_motifs_tag ON motifs(tag, confidence);
CREATE INDEX idx_puzzles_due ON puzzles(status, due_date);
CREATE INDEX idx_activity_at ON activity_log(at);
