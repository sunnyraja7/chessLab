// SPDX-License-Identifier: GPL-3.0-or-later

//! Integration tests for `chesslab_lib::stats` and `chesslab_lib::patterns`.
//!
//! Validates exact numerical parity against `tests/fixtures/stats/hand_calculated_10_games.json`
//! (`< 1e-6`), empty-DB behaviour, Part 11 scope exclusions, F2 thresholds, F4
//! uninterpolated gaps, F7 time trouble, opening stats, opponent analysis, game
//! comparison, and training calendar.

use std::collections::BTreeMap;
use std::path::PathBuf;

use chesslab_lib::error::ErrorCode;
use chesslab_lib::patterns::{
    PatternStatus, PatternTrendStatus, PatternsConfig, TrendDirection, patterns_report,
    weakness_callout,
};
use chesslab_lib::stats::{
    AggregateStats, ProgressWindow, StatsFilter, TimeTroubleConfig, TimeTroubleScope,
    compare_two_games, dashboard_stats, material_chart, opening_stats, opponent_analysis,
    progress_report_at, swing_graph, time_trouble_report, training_calendar,
};
use rusqlite::{Connection, params};
use serde_json::Value;

const INITIAL_SCHEMA_SQL: &str = include_str!("../migrations/0001_initial.sql");
const START_FEN: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
const EPS: f64 = 1e-6;

fn open_temp_db() -> Connection {
    let conn = Connection::open_in_memory().expect("open in-memory SQLite");
    conn.execute_batch("PRAGMA foreign_keys = ON;")
        .expect("enable foreign_keys");
    conn.execute_batch(INITIAL_SCHEMA_SQL)
        .expect("apply 0001_initial.sql");
    conn
}

fn fixture_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../tests/fixtures/stats/hand_calculated_10_games.json")
}

fn load_fixture() -> Value {
    let text = std::fs::read_to_string(fixture_path()).expect("read hand_calculated fixture");
    serde_json::from_str(&text).expect("parse hand_calculated fixture")
}

fn assert_approx(actual: f64, expected: f64, label: &str) {
    assert!(
        (actual - expected).abs() < EPS,
        "{label}: actual={actual:.12}, expected={expected:.12}, diff={:.12}",
        (actual - expected).abs()
    );
}

fn assert_opt_approx(actual: Option<f64>, expected: Option<f64>, label: &str) {
    match (actual, expected) {
        (None, None) => {}
        (Some(a), Some(e)) => assert_approx(a, e, label),
        _ => panic!("{label}: actual={actual:?}, expected={expected:?}"),
    }
}

fn populate_fixture_db(conn: &Connection, fixture: &Value) -> BTreeMap<String, i64> {
    let mut label_to_id = BTreeMap::new();
    let games = fixture["games"].as_array().expect("fixture.games array");
    for g in games {
        let id = g["id"].as_i64().expect("game.id");
        let label = g["label"].as_str().expect("game.label");
        label_to_id.insert(label.to_string(), id);

        let user_color = g["user_color"].as_str();
        let platform = g["platform"].as_str();
        let result = g["result"].as_str().expect("game.result");
        let played_date = g["played_date"].as_str();
        let utc_time = g["utc_time"].as_str();
        let time_control = g["time_control"].as_str();
        let base_seconds = g["base_seconds"].as_i64();
        let increment_seconds = g["increment_seconds"].as_i64();
        let version_group_id = g["version_group_id"].as_str();
        let is_primary = g["is_primary"].as_i64().expect("game.is_primary");
        let deleted_at = g["deleted_at"].as_str();
        let analysis_status = g["analysis_status"].as_str().expect("game.analysis_status");
        let variant = g["variant"].as_str();
        let moves = g["moves"].as_array().expect("game.moves array");
        let ply_count = moves.last().and_then(|m| m["ply"].as_i64()).unwrap_or(0);

        conn.execute(
            "INSERT INTO games (
                id, uuid, original_pgn, normalized_pgn, start_fen,
                white, black, played_date, utc_time, result, user_color,
                platform, time_control, base_seconds, increment_seconds,
                eco, opening_name, ply_count, import_source,
                moves_hash, identity_hash, content_hash,
                version_group_id, is_primary, analysis_status, current_run_id,
                created_at, updated_at, deleted_at
            ) VALUES (
                ?1, ?2, '', '', ?3,
                ?4, ?5, ?6, ?7, ?8, ?9,
                ?10, ?11, ?12, ?13,
                ?14, ?15, ?16, 'test',
                ?17, ?18, ?19,
                ?20, ?21, ?22, NULL,
                '2026-12-26T00:00:00Z', '2026-12-26T00:00:00Z', ?23
            )",
            params![
                id,
                format!("uuid-{id}"),
                START_FEN,
                if user_color == Some("white") {
                    "Owner"
                } else {
                    "Opp"
                },
                if user_color == Some("black") {
                    "Owner"
                } else {
                    "Opp"
                },
                played_date,
                utc_time,
                result,
                user_color,
                platform,
                time_control,
                base_seconds,
                increment_seconds,
                "C50",
                "Italian Game",
                ply_count,
                format!("mh-{id}"),
                format!("ih-{id}"),
                format!("ch-{id}"),
                version_group_id,
                is_primary,
                analysis_status,
                deleted_at,
            ],
        )
        .expect("insert fixture game");

        // Record explicit standard tag on odd IDs to exercise both absent and "standard".
        if id % 2 == 1
            && let Some(v) = variant
        {
            conn.execute(
                "INSERT INTO game_tags (game_id, name, value) VALUES (?1, 'Variant', ?2)",
                params![id, v],
            )
            .expect("insert Variant tag");
        }

        let run_id = id * 10;
        let run_status = if analysis_status == "complete" {
            "complete"
        } else {
            "partial"
        };
        conn.execute(
            "INSERT INTO analysis_runs (
                id, game_id, profile, settings_json, engine_name,
                classifier_version, status, started_at, finished_at
            ) VALUES (?1, ?2, 'deep', '{}', 'Stockfish 19', 1, ?3, '2026-12-26T00:00:00Z', ?4)",
            params![
                run_id,
                id,
                run_status,
                if run_status == "complete" {
                    Some("2026-12-26T00:01:00Z")
                } else {
                    None
                }
            ],
        )
        .expect("insert analysis_run");

        conn.execute(
            "UPDATE games SET current_run_id = ?1 WHERE id = ?2",
            params![run_id, id],
        )
        .expect("link current_run_id");

        for m in moves {
            let ply = m["ply"].as_i64().expect("move.ply");
            let side = m["side"].as_str().expect("move.side");
            let phase = m["phase"].as_str().expect("move.phase");
            let best_cp_mover = m["best_cp_mover"].as_i64().expect("move.best_cp_mover") as i32;
            let played_cp_mover =
                m["played_cp_mover"].as_i64().expect("move.played_cp_mover") as i32;
            let loss = m["loss"].as_f64().expect("move.loss");
            let cpl = m["cpl"].as_i64().expect("move.cpl") as i32;
            let move_accuracy = m["move_accuracy"].as_f64().expect("move.move_accuracy");
            let classification = m["classification"].as_str().expect("move.classification");
            let clock_after_ms = m["clock_after_ms"].as_i64();
            let time_spent_ms = m["time_spent_ms"].as_i64();

            let (before_cp_white, after_cp_white) = if side == "white" {
                (best_cp_mover, played_cp_mover)
            } else {
                (-best_cp_mover, -played_cp_mover)
            };

            conn.execute(
                "INSERT INTO moves (
                    game_id, ply, san, uci, fen_before, position_key,
                    clock_after_ms, time_spent_ms
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    id,
                    ply,
                    format!("m{ply}"),
                    format!("u{ply}"),
                    START_FEN,
                    format!("pk-{id}-{ply}"),
                    clock_after_ms,
                    time_spent_ms,
                ],
            )
            .expect("insert move");

            conn.execute(
                "INSERT INTO move_analysis (
                    run_id, ply, before_cp_white, after_cp_white,
                    loss, cpl, move_accuracy, classification, phase
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    run_id,
                    ply,
                    before_cp_white,
                    after_cp_white,
                    loss,
                    cpl,
                    move_accuracy,
                    classification,
                    phase,
                ],
            )
            .expect("insert move_analysis");
        }
    }
    label_to_id
}

fn assert_aggregate_matches(
    actual: &AggregateStats,
    expected: &Value,
    label_to_id: &BTreeMap<String, i64>,
    ctx: &str,
    check_exact_id_order: bool,
) {
    let ss = &expected["sample_sizes"];
    assert_eq!(
        actual.sample_sizes.in_scope_games,
        ss["in_scope_games"].as_u64().expect("in_scope_games") as usize,
        "{ctx}.in_scope_games"
    );
    let mut actual_ids = actual.sample_sizes.in_scope_game_ids.clone();
    let mut expected_ids: Vec<i64> = ss["in_scope_game_ids"]
        .as_array()
        .expect("in_scope_game_ids")
        .iter()
        .map(|v| v.as_i64().expect("id"))
        .collect();
    if !check_exact_id_order {
        actual_ids.sort_unstable();
        expected_ids.sort_unstable();
    }
    assert_eq!(actual_ids, expected_ids, "{ctx}.in_scope_game_ids");
    assert_eq!(
        actual.sample_sizes.result_eligible_games,
        ss["result_eligible_games"]
            .as_u64()
            .expect("result_eligible_games") as usize,
        "{ctx}.result_eligible_games"
    );
    assert_eq!(
        actual.sample_sizes.analysis_eligible_complete_games,
        ss["analysis_eligible_complete_games"]
            .as_u64()
            .expect("analysis_eligible_complete_games") as usize,
        "{ctx}.analysis_eligible_complete_games"
    );
    assert_eq!(
        actual.sample_sizes.partial_runs_in_scope,
        ss["partial_runs_in_scope"]
            .as_u64()
            .expect("partial_runs_in_scope") as usize,
        "{ctx}.partial_runs_in_scope"
    );
    assert_eq!(
        actual.sample_sizes.owner_total_moves_complete_runs,
        ss["owner_total_moves_complete_runs"]
            .as_u64()
            .expect("owner_total_moves_complete_runs") as usize,
        "{ctx}.owner_total_moves_complete_runs"
    );
    assert_eq!(
        actual.sample_sizes.owner_scored_moves_non_book_non_forced,
        ss["owner_scored_moves_non_book_non_forced"]
            .as_u64()
            .expect("owner_scored_moves_non_book_non_forced") as usize,
        "{ctx}.owner_scored_moves_non_book_non_forced"
    );
    assert_eq!(
        actual.sample_sizes.time_trouble_eligible_games,
        ss["time_trouble_eligible_games"]
            .as_u64()
            .expect("time_trouble_eligible_games") as usize,
        "{ctx}.time_trouble_eligible_games"
    );
    let expected_tt_ids: Vec<i64> = ss["time_trouble_eligible_game_ids"]
        .as_array()
        .expect("tt_ids")
        .iter()
        .map(|v| v.as_i64().expect("id"))
        .collect();
    assert_eq!(
        actual.time_trouble.eligible_game_ids, expected_tt_ids,
        "{ctx}.time_trouble.eligible_game_ids"
    );

    assert_eq!(
        actual.wins,
        expected["wins"].as_u64().unwrap() as usize,
        "{ctx}.wins"
    );
    assert_eq!(
        actual.draws,
        expected["draws"].as_u64().unwrap() as usize,
        "{ctx}.draws"
    );
    assert_eq!(
        actual.losses,
        expected["losses"].as_u64().unwrap() as usize,
        "{ctx}.losses"
    );

    assert_opt_approx(
        actual.win_pct,
        expected["win_pct"].as_f64(),
        &format!("{ctx}.win_pct"),
    );
    assert_opt_approx(
        actual.draw_pct,
        expected["draw_pct"].as_f64(),
        &format!("{ctx}.draw_pct"),
    );
    assert_opt_approx(
        actual.loss_pct,
        expected["loss_pct"].as_f64(),
        &format!("{ctx}.loss_pct"),
    );
    assert_opt_approx(
        actual.score_pct,
        expected["score_pct"].as_f64(),
        &format!("{ctx}.score_pct"),
    );
    assert_opt_approx(
        actual.analysed_pct,
        expected["analysed_pct"].as_f64(),
        &format!("{ctx}.analysed_pct"),
    );

    let exp_pga = expected["per_game_accuracy"].as_object().unwrap();
    assert_eq!(
        actual.per_game_accuracy.len(),
        exp_pga.len(),
        "{ctx}.per_game_accuracy.len"
    );
    for (label, val) in exp_pga {
        let gid = label_to_id[label];
        assert_approx(
            actual.per_game_accuracy[&gid],
            val.as_f64().unwrap(),
            &format!("{ctx}.per_game_accuracy[{label}]"),
        );
    }

    assert_opt_approx(
        actual.avg_accuracy,
        expected["avg_accuracy"].as_f64(),
        &format!("{ctx}.avg_accuracy"),
    );
    assert_opt_approx(
        actual.acpl,
        expected["acpl"].as_f64(),
        &format!("{ctx}.acpl"),
    );

    let cca = &expected["class_counts_all"];
    assert_eq!(
        actual.class_counts_all.book,
        cca["book"].as_u64().unwrap() as usize,
        "{ctx}.book"
    );
    assert_eq!(
        actual.class_counts_all.forced,
        cca["forced"].as_u64().unwrap() as usize,
        "{ctx}.forced"
    );
    assert_eq!(
        actual.class_counts_all.brilliant,
        cca["brilliant"].as_u64().unwrap() as usize,
        "{ctx}.brilliant"
    );
    assert_eq!(
        actual.class_counts_all.great,
        cca["great"].as_u64().unwrap() as usize,
        "{ctx}.great"
    );
    assert_eq!(
        actual.class_counts_all.missed_win,
        cca["missed_win"].as_u64().unwrap() as usize,
        "{ctx}.missed_win"
    );
    assert_eq!(
        actual.class_counts_all.best,
        cca["best"].as_u64().unwrap() as usize,
        "{ctx}.best"
    );
    assert_eq!(
        actual.class_counts_all.excellent,
        cca["excellent"].as_u64().unwrap() as usize,
        "{ctx}.excellent"
    );
    assert_eq!(
        actual.class_counts_all.good,
        cca["good"].as_u64().unwrap() as usize,
        "{ctx}.good"
    );
    assert_eq!(
        actual.class_counts_all.inaccuracy,
        cca["inaccuracy"].as_u64().unwrap() as usize,
        "{ctx}.inaccuracy"
    );
    assert_eq!(
        actual.class_counts_all.mistake,
        cca["mistake"].as_u64().unwrap() as usize,
        "{ctx}.mistake"
    );
    assert_eq!(
        actual.class_counts_all.blunder,
        cca["blunder"].as_u64().unwrap() as usize,
        "{ctx}.blunder"
    );

    let ccs = &expected["class_counts_scored"];
    assert_eq!(actual.class_counts_scored.book, 0, "{ctx}.scored.book");
    assert_eq!(actual.class_counts_scored.forced, 0, "{ctx}.scored.forced");
    assert_eq!(
        actual.class_counts_scored.brilliant,
        ccs["brilliant"].as_u64().unwrap() as usize
    );
    assert_eq!(
        actual.class_counts_scored.great,
        ccs["great"].as_u64().unwrap() as usize
    );
    assert_eq!(
        actual.class_counts_scored.missed_win,
        ccs["missed_win"].as_u64().unwrap() as usize
    );
    assert_eq!(
        actual.class_counts_scored.best,
        ccs["best"].as_u64().unwrap() as usize
    );
    assert_eq!(
        actual.class_counts_scored.excellent,
        ccs["excellent"].as_u64().unwrap() as usize
    );
    assert_eq!(
        actual.class_counts_scored.good,
        ccs["good"].as_u64().unwrap() as usize
    );
    assert_eq!(
        actual.class_counts_scored.inaccuracy,
        ccs["inaccuracy"].as_u64().unwrap() as usize
    );
    assert_eq!(
        actual.class_counts_scored.mistake,
        ccs["mistake"].as_u64().unwrap() as usize
    );
    assert_eq!(
        actual.class_counts_scored.blunder,
        ccs["blunder"].as_u64().unwrap() as usize
    );

    assert_opt_approx(
        actual.errors_per_game_complete,
        expected["errors_per_game_complete"].as_f64(),
        &format!("{ctx}.errors_per_game_complete"),
    );
    assert_opt_approx(
        actual.blunders_per_game_complete,
        expected["blunders_per_game_complete"].as_f64(),
        &format!("{ctx}.blunders_per_game_complete"),
    );
    assert_opt_approx(
        actual.mistakes_per_game_complete,
        expected["mistakes_per_game_complete"].as_f64(),
        &format!("{ctx}.mistakes_per_game_complete"),
    );
    assert_opt_approx(
        actual.inaccuracies_per_game_complete,
        expected["inaccuracies_per_game_complete"].as_f64(),
        &format!("{ctx}.inaccuracies_per_game_complete"),
    );

    let r100 = &expected["rates_per_100_scored_moves"];
    assert_opt_approx(
        actual.rates_per_100_scored_moves.brilliant,
        r100["brilliant"].as_f64(),
        &format!("{ctx}.r100.brilliant"),
    );
    assert_opt_approx(
        actual.rates_per_100_scored_moves.great,
        r100["great"].as_f64(),
        &format!("{ctx}.r100.great"),
    );
    assert_opt_approx(
        actual.rates_per_100_scored_moves.missed_win,
        r100["missed_win"].as_f64(),
        &format!("{ctx}.r100.missed_win"),
    );
    assert_opt_approx(
        actual.rates_per_100_scored_moves.best,
        r100["best"].as_f64(),
        &format!("{ctx}.r100.best"),
    );
    assert_opt_approx(
        actual.rates_per_100_scored_moves.excellent,
        r100["excellent"].as_f64(),
        &format!("{ctx}.r100.excellent"),
    );
    assert_opt_approx(
        actual.rates_per_100_scored_moves.good,
        r100["good"].as_f64(),
        &format!("{ctx}.r100.good"),
    );
    assert_opt_approx(
        actual.rates_per_100_scored_moves.inaccuracy,
        r100["inaccuracy"].as_f64(),
        &format!("{ctx}.r100.inaccuracy"),
    );
    assert_opt_approx(
        actual.rates_per_100_scored_moves.mistake,
        r100["mistake"].as_f64(),
        &format!("{ctx}.r100.mistake"),
    );
    assert_opt_approx(
        actual.rates_per_100_scored_moves.blunder,
        r100["blunder"].as_f64(),
        &format!("{ctx}.r100.blunder"),
    );

    for (phase_name, bucket) in [
        ("opening", &actual.phase_stats.opening),
        ("middlegame", &actual.phase_stats.middlegame),
        ("endgame", &actual.phase_stats.endgame),
    ] {
        let ep = &expected["phase_stats"][phase_name];
        assert_eq!(
            bucket.scored_move_count,
            ep["scored_move_count"].as_u64().unwrap() as usize,
            "{ctx}.phase.{phase_name}.count"
        );
        assert_opt_approx(
            bucket.accuracy,
            ep["accuracy"].as_f64(),
            &format!("{ctx}.phase.{phase_name}.accuracy"),
        );
        assert_opt_approx(
            bucket.acpl,
            ep["acpl"].as_f64(),
            &format!("{ctx}.phase.{phase_name}.acpl"),
        );
        assert_eq!(
            bucket.mistakes,
            ep["mistakes"].as_u64().unwrap() as usize,
            "{ctx}.phase.{phase_name}.mistakes"
        );
        assert_eq!(
            bucket.blunders,
            ep["blunders"].as_u64().unwrap() as usize,
            "{ctx}.phase.{phase_name}.blunders"
        );
        assert_eq!(
            bucket.missed_wins,
            ep["missed_wins"].as_u64().unwrap() as usize,
            "{ctx}.phase.{phase_name}.missed_wins"
        );
        assert_eq!(
            bucket.inaccuracies,
            ep["inaccuracies"].as_u64().unwrap() as usize,
            "{ctx}.phase.{phase_name}.inaccuracies"
        );
    }

    let ett = &expected["time_trouble"];
    for (bname, bucket) in [
        ("inside", &actual.time_trouble.inside),
        ("outside", &actual.time_trouble.outside),
    ] {
        let eb = &ett[bname];
        assert_eq!(
            bucket.all_own_clocked_moves,
            eb["all_own_clocked_moves"].as_u64().unwrap() as usize,
            "{ctx}.tt.{bname}.all"
        );
        assert_eq!(
            bucket.scored_own_clocked_moves,
            eb["scored_own_clocked_moves"].as_u64().unwrap() as usize,
            "{ctx}.tt.{bname}.scored"
        );
        assert_eq!(
            bucket.errors,
            eb["errors_mistakes_blunders_missed_wins"].as_u64().unwrap() as usize,
            "{ctx}.tt.{bname}.errors"
        );
        assert_opt_approx(
            bucket.error_rate_all_own_moves_pct,
            eb["error_rate_all_own_moves_pct"].as_f64(),
            &format!("{ctx}.tt.{bname}.err_all"),
        );
        assert_opt_approx(
            bucket.error_rate_scored_moves_pct,
            eb["error_rate_scored_moves_pct"].as_f64(),
            &format!("{ctx}.tt.{bname}.err_scored"),
        );
        assert_opt_approx(
            bucket.accuracy,
            eb["accuracy"].as_f64(),
            &format!("{ctx}.tt.{bname}.accuracy"),
        );
    }

    let exp_vfb = ett["very_fast_blunders"].as_array().unwrap();
    assert_eq!(
        actual.time_trouble.very_fast_blunders.len(),
        exp_vfb.len(),
        "{ctx}.tt.vfb.len"
    );
    for (got, exp) in actual
        .time_trouble
        .very_fast_blunders
        .iter()
        .zip(exp_vfb.iter())
    {
        assert_eq!(
            got.game_id,
            label_to_id[exp["game"].as_str().unwrap()],
            "{ctx}.tt.vfb.game_id"
        );
        assert_eq!(got.ply, exp["ply"].as_i64().unwrap(), "{ctx}.tt.vfb.ply");
        assert_eq!(
            got.time_spent_ms,
            exp["time_spent_ms"].as_i64().unwrap(),
            "{ctx}.tt.vfb.time"
        );
    }

    let exp_lt = ett["long_thinks"].as_array().unwrap();
    assert_eq!(
        actual.time_trouble.long_thinks.len(),
        exp_lt.len(),
        "{ctx}.tt.lt.len"
    );
    for (got, exp) in actual.time_trouble.long_thinks.iter().zip(exp_lt.iter()) {
        assert_eq!(
            got.game_id,
            label_to_id[exp["game"].as_str().unwrap()],
            "{ctx}.tt.lt.game_id"
        );
        assert_eq!(got.ply, exp["ply"].as_i64().unwrap(), "{ctx}.tt.lt.ply");
        assert_eq!(
            got.time_spent_ms,
            exp["time_spent_ms"].as_i64().unwrap(),
            "{ctx}.tt.lt.time"
        );
        assert_eq!(
            got.threshold_ms,
            exp["threshold_ms"].as_i64().unwrap(),
            "{ctx}.tt.lt.threshold"
        );
    }

    let etsp = &ett["time_spent_ms_by_phase"];
    assert_eq!(
        actual.time_trouble.time_spent_ms_by_phase.opening,
        etsp["opening"].as_i64().unwrap(),
        "{ctx}.tt.spent.opening"
    );
    assert_eq!(
        actual.time_trouble.time_spent_ms_by_phase.middlegame,
        etsp["middlegame"].as_i64().unwrap(),
        "{ctx}.tt.spent.middlegame"
    );
    assert_eq!(
        actual.time_trouble.time_spent_ms_by_phase.endgame,
        etsp["endgame"].as_i64().unwrap(),
        "{ctx}.tt.spent.endgame"
    );
}

#[test]
fn hand_calculated_10_games_fixture_matches_all_metrics_within_1e6() {
    let conn = open_temp_db();
    let fixture = load_fixture();
    let ref_date = fixture["reference_date"].as_str().expect("reference_date");
    let label_to_id = populate_fixture_db(&conn, &fixture);
    let filters = StatsFilter::default();
    let tt_cfg = TimeTroubleConfig::default();

    // Dashboard summary parity (G8 is soft-deleted -> total_imported=9, in_scope=7, analysed=6, pending=1, partial=1).
    let dash = dashboard_stats(&conn, &filters).expect("dashboard_stats");
    assert_eq!(dash.total_imported, 9);
    assert_eq!(dash.in_scope, 7);
    assert_eq!(dash.analysed, 6);
    assert_eq!(dash.pending, 1);
    assert_eq!(dash.partial, 1);
    assert!(dash.weakness_callout.is_none());
    assert!(dash.stats.mixed_runs_warning.is_none());
    assert_aggregate_matches(
        &dash.stats,
        &fixture["expected"]["all_time"],
        &label_to_id,
        "dashboard.all_time",
        false,
    );

    // All-time progress report.
    let all_time = progress_report_at(&conn, ProgressWindow::AllTime, &filters, ref_date, &tt_cfg)
        .expect("all_time");
    assert!(all_time.preceding.is_none());
    assert_eq!(all_time.undated_excluded_count, 0);
    assert_aggregate_matches(
        &all_time.current,
        &fixture["expected"]["all_time"],
        &label_to_id,
        "all_time",
        false,
    );

    // Last N games windows (exact recency ordering matters).
    for (key, n) in [
        ("last_2_games", 2usize),
        ("last_3_games", 3),
        ("last_10_games", 10),
        ("last_50_games", 50),
        ("last_100_games", 100),
    ] {
        let exp = &fixture["expected"]["windows_last_n_games"][key];
        let rep = progress_report_at(
            &conn,
            ProgressWindow::LastGames(n),
            &filters,
            ref_date,
            &tt_cfg,
        )
        .expect(key);
        assert_aggregate_matches(
            &rep.current,
            &exp["current"],
            &label_to_id,
            &format!("{key}.current"),
            true,
        );
        assert_aggregate_matches(
            rep.preceding.as_ref().expect("preceding"),
            &exp["preceding"],
            &label_to_id,
            &format!("{key}.preceding"),
            true,
        );
    }

    // Last N days windows.
    for (key, days) in [
        ("last_7_days", 7usize),
        ("last_30_days", 30),
        ("last_90_days", 90),
    ] {
        let exp = &fixture["expected"]["windows_last_n_days"][key];
        let rep = progress_report_at(
            &conn,
            ProgressWindow::LastDays(days),
            &filters,
            ref_date,
            &tt_cfg,
        )
        .expect(key);
        let exp_cur_range = (
            exp["current_range"][0].as_str().unwrap().to_string(),
            exp["current_range"][1].as_str().unwrap().to_string(),
        );
        let exp_prev_range = (
            exp["preceding_range"][0].as_str().unwrap().to_string(),
            exp["preceding_range"][1].as_str().unwrap().to_string(),
        );
        assert_eq!(
            rep.current_range,
            Some(exp_cur_range),
            "{key}.current_range"
        );
        assert_eq!(
            rep.preceding_range,
            Some(exp_prev_range),
            "{key}.preceding_range"
        );
        assert_eq!(
            rep.undated_excluded_count,
            exp["undated_excluded_count"].as_u64().unwrap() as usize,
            "{key}.undated_excluded_count"
        );
        assert_aggregate_matches(
            &rep.current,
            &exp["current"],
            &label_to_id,
            &format!("{key}.current"),
            false,
        );
        assert_aggregate_matches(
            rep.preceding.as_ref().expect("preceding"),
            &exp["preceding"],
            &label_to_id,
            &format!("{key}.preceding"),
            false,
        );
    }

    // Filtered progress report (platform = lichess -> G3, G5, G6).
    let lichess = progress_report_at(
        &conn,
        ProgressWindow::AllTime,
        &StatsFilter {
            platform: Some("lichess".to_string()),
            ..StatsFilter::default()
        },
        ref_date,
        &tt_cfg,
    )
    .expect("lichess filter");
    assert_eq!(
        lichess.current.sample_sizes.in_scope_game_ids,
        vec![3, 5, 6]
    );
    assert_eq!(lichess.current.wins, 0);
    assert_eq!(lichess.current.draws, 1);
    assert_eq!(lichess.current.losses, 1);

    // Filtered time control + color -> G1 (12-22), G7 (12-20), G5 (11-15) in recency order.
    let rapid_white = progress_report_at(
        &conn,
        ProgressWindow::AllTime,
        &StatsFilter {
            time_control: Some("600+0".to_string()),
            color: Some("white".to_string()),
            ..StatsFilter::default()
        },
        ref_date,
        &tt_cfg,
    )
    .expect("rapid white filter");
    assert_eq!(
        rapid_white.current.sample_sizes.in_scope_game_ids,
        vec![1, 7, 5]
    );
}

#[test]
fn empty_db_returns_none_instead_of_fake_zeros() {
    let conn = open_temp_db();
    let dash = dashboard_stats(&conn, &StatsFilter::default()).expect("empty dashboard");
    assert_eq!(dash.total_imported, 0);
    assert_eq!(dash.in_scope, 0);
    assert_eq!(dash.analysed, 0);
    assert_eq!(dash.pending, 0);
    assert_eq!(dash.partial, 0);
    assert!(dash.recent_games.is_empty());
    assert!(dash.weakness_callout.is_none());

    let s = &dash.stats;
    assert_eq!(s.win_pct, None);
    assert_eq!(s.draw_pct, None);
    assert_eq!(s.loss_pct, None);
    assert_eq!(s.score_pct, None);
    assert_eq!(s.analysed_pct, None);
    assert_eq!(s.avg_accuracy, None);
    assert_eq!(s.acpl, None);
    assert_eq!(s.errors_per_game_complete, None);
    assert_eq!(s.rates_per_100_scored_moves.blunder, None);
    assert_eq!(s.rates_per_100_scored_moves.best, None);
    assert_eq!(s.phase_stats.opening.accuracy, None);
    assert_eq!(s.phase_stats.middlegame.acpl, None);
    assert_eq!(s.phase_stats.endgame.accuracy, None);
    assert!(!s.time_trouble.has_clock_data);
    assert_eq!(s.time_trouble.inside.accuracy, None);
    assert_eq!(s.time_trouble.inside.error_rate_all_own_moves_pct, None);
    assert_eq!(s.time_trouble.outside.error_rate_scored_moves_pct, None);
}

#[test]
fn scope_guard_excludes_variants_and_honours_forced_tag_and_mixed_runs() {
    let conn = open_temp_db();
    let insert_game = |id: i64, profile: &str, cv: i64, variant: Option<&str>| {
        conn.execute(
            "INSERT INTO games (
                id, uuid, original_pgn, normalized_pgn, start_fen,
                white, black, played_date, result, user_color,
                ply_count, import_source, moves_hash, identity_hash, content_hash,
                is_primary, analysis_status, current_run_id, created_at, updated_at
            ) VALUES (
                ?1, ?2, '', '', ?3, 'Owner', 'Opp', '2026-12-20', '1-0', 'white',
                4, 'test', ?4, ?5, ?6, 1, 'complete', ?7,
                '2026-12-20T00:00:00Z', '2026-12-20T00:00:00Z'
            )",
            params![
                id,
                format!("u-{id}"),
                START_FEN,
                format!("m-{id}"),
                format!("i-{id}"),
                format!("c-{id}"),
                id * 10
            ],
        )
        .unwrap();
        if let Some(v) = variant {
            conn.execute(
                "INSERT INTO game_tags (game_id, name, value) VALUES (?1, 'Variant', ?2)",
                params![id, v],
            )
            .unwrap();
        }
        conn.execute(
            "INSERT INTO analysis_runs (
                id, game_id, profile, settings_json, engine_name,
                classifier_version, status, started_at, finished_at
            ) VALUES (?1, ?2, ?3, '{}', 'Stockfish 19', ?4, 'complete', '2026-12-20T00:00:00Z', '2026-12-20T00:01:00Z')",
            params![id * 10, id, profile, cv],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO moves (game_id, ply, san, uci, fen_before, position_key)
             VALUES (?1, 1, 'e4', 'e2e4', ?2, 'k1'), (?1, 3, 'Nf3', 'g1f3', ?2, 'k3')",
            params![id, START_FEN],
        )
        .unwrap();
        // Ply 1 is tagged "forced" with classification = 'best' -> must count as forced, not best!
        conn.execute(
            "INSERT INTO move_analysis (
                run_id, ply, before_cp_white, after_cp_white, loss, cpl,
                move_accuracy, classification, phase, tags_json
            ) VALUES (?1, 1, 20, 20, 0.0, 0, 99.9999, 'best', 'opening', '[\"forced\"]'),
                     (?1, 3, 20, 20, 0.0, 0, 99.9999, 'best', 'opening', '[]')",
            params![id * 10],
        )
        .unwrap();
    };

    insert_game(1, "quick", 1, None);
    insert_game(2, "deep", 2, Some("Standard"));
    insert_game(3, "deep", 1, Some("Chess960"));

    let dash = dashboard_stats(&conn, &StatsFilter::default()).expect("dash");
    assert_eq!(dash.total_imported, 3);
    assert_eq!(dash.in_scope, 2);
    assert_eq!(dash.stats.sample_sizes.in_scope_game_ids, vec![2, 1]);
    assert_eq!(dash.stats.class_counts_all.forced, 2);
    assert_eq!(dash.stats.class_counts_all.best, 2);
    assert_eq!(
        dash.stats
            .sample_sizes
            .owner_scored_moves_non_book_non_forced,
        2
    );

    let warning = dash.stats.mixed_runs_warning.expect("mixed runs warning");
    assert_eq!(warning.profiles, vec!["deep", "quick"]);
    assert_eq!(warning.classifier_versions, vec![1, 2]);
}

#[test]
fn time_trouble_report_handles_daily_missing_clocks_and_fixed_long_think() {
    let conn = open_temp_db();
    let fixture = load_fixture();
    populate_fixture_db(&conn, &fixture);

    // G4 is daily (1/86400).
    let g4 = time_trouble_report(
        &conn,
        &TimeTroubleScope::Game(4),
        &TimeTroubleConfig::default(),
    )
    .expect("g4");
    assert!(g4.is_daily_excluded);
    assert!(!g4.has_clock_data);
    assert_eq!(g4.inside.accuracy, None);

    // G5 has no clocks.
    let g5 = time_trouble_report(
        &conn,
        &TimeTroubleScope::Game(5),
        &TimeTroubleConfig::default(),
    )
    .expect("g5");
    assert!(!g5.is_daily_excluded);
    assert!(!g5.has_clock_data);
    assert_eq!(g5.message.as_deref(), Some("No clock data for this game"));
    assert_eq!(g5.outside.error_rate_all_own_moves_pct, None);

    // G1 with fixed 30s long-think threshold.
    let cfg_30s = TimeTroubleConfig::with_fixed_long_think_ms(30_000);
    let g1 = time_trouble_report(&conn, &TimeTroubleScope::Game(1), &cfg_30s).expect("g1");
    assert!(g1.has_clock_data);
    assert!(g1.has_complete_analysis);
    assert_eq!(g1.threshold_ms, Some(60_000));
    assert_eq!(g1.very_fast_blunders.len(), 1);
    assert_eq!(g1.very_fast_blunders[0].ply, 17);
    assert_eq!(g1.long_thinks.len(), 5); // plies 5, 7, 9, 11, 13 (>= 30_000ms)
    assert!(g1.long_thinks.iter().all(|lt| lt.threshold_ms == 30_000));

    // G2 tests 20s minimum TT floor (180+2 -> 18s < 20s -> 20_000ms).
    let g2 = time_trouble_report(
        &conn,
        &TimeTroubleScope::Game(2),
        &TimeTroubleConfig::default(),
    )
    .expect("g2");
    assert_eq!(g2.threshold_ms, Some(20_000));
    assert_eq!(g2.inside.all_own_clocked_moves, 2);
    assert_eq!(g2.outside.all_own_clocked_moves, 5);
    assert_eq!(g2.time_spent_ms_by_phase.endgame, 85_000); // null anomaly ply 11 skipped

    // G7 is partial -> has clocks but analysis rates/accuracy remain None.
    let g7 = time_trouble_report(
        &conn,
        &TimeTroubleScope::Game(7),
        &TimeTroubleConfig::default(),
    )
    .expect("g7");
    assert!(g7.has_clock_data);
    assert!(!g7.has_complete_analysis);
    assert_eq!(g7.inside.accuracy, None);
    assert_eq!(g7.outside.error_rate_all_own_moves_pct, None);
}

#[test]
fn patterns_detector_enforces_f2_thresholds_confirmed_only_and_trends() {
    let conn = open_temp_db();
    let cfg = PatternsConfig::default();

    let insert_analysed_game = |id: i64, day: &str, white_win: bool| {
        conn.execute(
            "INSERT INTO games (
                id, uuid, original_pgn, normalized_pgn, start_fen,
                white, black, played_date, result, user_color,
                ply_count, import_source, moves_hash, identity_hash, content_hash,
                is_primary, analysis_status, current_run_id, created_at, updated_at
            ) VALUES (
                ?1, ?2, '', '', ?3, 'Owner', 'Opp', ?4, ?5, 'white',
                4, 'test', ?6, ?7, ?8, 1, 'complete', ?9,
                '2026-12-26T00:00:00Z', '2026-12-26T00:00:00Z'
            )",
            params![
                id,
                format!("pu-{id}"),
                START_FEN,
                day,
                if white_win { "1-0" } else { "0-1" },
                format!("pm-{id}"),
                format!("pi-{id}"),
                format!("pc-{id}"),
                id * 10
            ],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO analysis_runs (
                id, game_id, profile, settings_json, engine_name,
                classifier_version, status, started_at, finished_at
            ) VALUES (?1, ?2, 'deep', '{}', 'Stockfish 19', 1, 'complete', '2026-12-26T00:00:00Z', '2026-12-26T00:01:00Z')",
            params![id * 10, id],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO moves (game_id, ply, san, uci, fen_before, position_key)
             VALUES (?1, 1, 'e4', 'e2e4', ?2, 'p1'),
                    (?1, 2, 'e5', 'e7e5', ?2, 'p2'),
                    (?1, 3, 'Qh5', 'd1h5', ?2, 'p3')",
            params![id, START_FEN],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO move_analysis (
                run_id, ply, before_cp_white, after_cp_white, loss, cpl,
                move_accuracy, classification, phase
            ) VALUES (?1, 1, 20, 20, 0.0, 0, 99.9999, 'best', 'opening'),
                     (?1, 3, 50, -300, 0.25, 350, 30.0, 'blunder', 'middlegame')",
            params![id * 10],
        )
        .unwrap();
    };

    // 19 analysed games with 5 confirmed knight_fork occurrences across 3 games -> too_little_data.
    for i in 1..=19 {
        let day = format!("2026-11-{:02}", i);
        insert_analysed_game(i, &day, true);
    }
    for (run_id, ply) in [(10, 3), (10, 1), (20, 3), (20, 1), (30, 3)] {
        conn.execute(
            "INSERT INTO motifs (run_id, ply, tag, direction, confidence, evidence_json)
             VALUES (?1, ?2, 'knight_fork', 'allowed', 'confirmed', '{\"sq\":\"c7\"}')",
            params![run_id, ply],
        )
        .unwrap();
    }
    // Possible motifs must be ignored completely.
    conn.execute(
        "INSERT INTO motifs (run_id, ply, tag, direction, confidence, evidence_json)
         VALUES (40, 3, 'pin', 'allowed', 'possible', '{}')",
        [],
    )
    .unwrap();
    // Opponent-ply motif must be ignored.
    conn.execute(
        "INSERT INTO motifs (run_id, ply, tag, direction, confidence, evidence_json)
         VALUES (40, 2, 'skewer', 'missed', 'confirmed', '{}')",
        [],
    )
    .unwrap();
    // Duplicate same (run_id, ply) motif should not double-count expected points lost.
    conn.execute(
        "INSERT INTO motifs (run_id, ply, tag, direction, confidence, evidence_json)
         VALUES (30, 3, 'knight_fork', 'allowed', 'confirmed', '{\"dup\":true}')",
        [],
    )
    .unwrap();

    let below = patterns_report(&conn, &StatsFilter::default(), &cfg).expect("below");
    assert_eq!(below.analysed_games, 19);
    assert_eq!(below.overall_status, PatternStatus::TooLittleData);
    assert_eq!(below.trend_status, PatternTrendStatus::TooLittleData);
    assert!(below.weakest_pattern.is_none());
    assert_eq!(below.patterns.len(), 1); // pin (possible) and skewer (opponent ply) excluded!
    let kf = &below.patterns[0];
    assert_eq!(kf.tag, "knight_fork");
    assert_eq!(kf.status, PatternStatus::TooLittleData);
    assert_eq!(kf.count, 6);
    assert_eq!(kf.games_affected, 3);
    // Deduplicated losses across (10,3)=0.25, (10,1)=0.0, (20,3)=0.25, (20,1)=0.0, (30,3)=0.25 => 0.75.
    assert_approx(kf.total_expected_points_lost, 0.75, "dedup loss");
    assert_approx(
        kf.rate_per_100_scored_moves.unwrap(),
        (6.0 / 38.0) * 100.0,
        "kf rate",
    );
    assert!(
        weakness_callout(&conn, &StatsFilter::default())
            .unwrap()
            .is_none()
    );

    // Add 20th game -> crosses analysed_games >= 20 -> Weakness!
    insert_analysed_game(20, "2026-11-20", true);
    let at_20 = patterns_report(&conn, &StatsFilter::default(), &cfg).expect("at_20");
    assert_eq!(at_20.analysed_games, 20);
    assert_eq!(at_20.patterns[0].status, PatternStatus::Weakness);
    assert_eq!(at_20.trend_status, PatternTrendStatus::TooLittleData);
    assert_eq!(at_20.weakest_pattern.as_ref().unwrap().tag, "knight_fork");
    assert_eq!(at_20.patterns[0].evidence.len(), 6);
    assert_approx(
        at_20.patterns[0].evidence[0].loss.unwrap(),
        0.25,
        "top evidence loss",
    );

    // Add games 21..=39 -> still < 40 -> trend still TooLittleData.
    for i in 21..=39 {
        let day = format!("2026-12-{:02}", i - 20);
        insert_analysed_game(i, &day, true);
    }
    let at_39 = patterns_report(&conn, &StatsFilter::default(), &cfg).expect("at_39");
    assert_eq!(at_39.trend_status, PatternTrendStatus::TooLittleData);

    // Add game 40 -> 20 recent vs 20 older -> trend Available! (All 6 occurrences in older half -> Improving).
    insert_analysed_game(40, "2026-12-20", true);
    let at_40 = patterns_report(&conn, &StatsFilter::default(), &cfg).expect("at_40");
    assert_eq!(at_40.trend_status, PatternTrendStatus::Available);
    assert_eq!(at_40.trend_games_per_side, 20);
    let trend = &at_40.patterns[0].trend;
    assert_eq!(trend.status, PatternTrendStatus::Available);
    assert_eq!(trend.recent_count, 0);
    assert_eq!(trend.older_count, 6);
    assert_eq!(trend.direction, Some(TrendDirection::Improving));
    assert_approx(trend.recent_rate_per_100.unwrap(), 0.0, "recent rate");
    assert_approx(
        trend.older_rate_per_100.unwrap(),
        (6.0 / 40.0) * 100.0,
        "older rate",
    );
}

#[test]
fn swing_graph_preserves_gaps_and_marks_critical_moments() {
    let conn = open_temp_db();
    conn.execute(
        "INSERT INTO games (
            id, uuid, original_pgn, normalized_pgn, start_fen,
            result, user_color, ply_count, import_source,
            moves_hash, identity_hash, content_hash, is_primary,
            analysis_status, current_run_id, created_at, updated_at
        ) VALUES (
            1, 'sg-1', '', '', '8/8/8/8/8/8/8/K6k b - - 0 1',
            '*', 'black', 4, 'test', 'm', 'i', 'c', 1,
            'partial', 100, '2026-12-26T00:00:00Z', '2026-12-26T00:00:00Z'
        )",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO analysis_runs (
            id, game_id, profile, settings_json, engine_name,
            classifier_version, status, started_at
        ) VALUES (100, 1, 'deep', '{}', 'Stockfish 19', 1, 'partial', '2026-12-26T00:00:00Z')",
        [],
    )
    .unwrap();
    for (ply, san, uci) in [
        (1, "Kf2", "h1g1"),
        (2, "Ka2", "a1a2"),
        (3, "Kg2", "g1g2"),
        (4, "Kb2", "a2b2"),
    ] {
        conn.execute(
            "INSERT INTO moves (game_id, ply, san, uci, fen_before, position_key)
             VALUES (1, ?1, ?2, ?3, '8/8/8/8/8/8/8/K6k b - - 0 1', 'pk')",
            params![ply, san, uci],
        )
        .unwrap();
    }
    // Ply 1: Black moves first (start_fen side='b'), large swing crossing equal->losing.
    // Ply 2: missing row (gap -> must remain None!).
    // Ply 3: mate score for White (+2 -> 100.0).
    // Ply 4: blunder marker.
    conn.execute(
        "INSERT INTO move_analysis (
            run_id, ply, before_cp_white, after_cp_white, after_mate_white,
            loss, cpl, classification
        ) VALUES (100, 1, 0, -250, NULL, 0.21, 250, 'good'),
                 (100, 3, 200, NULL, 2, 0.0, 0, 'best'),
                 (100, 4, 0, 350, NULL, 0.30, 350, 'blunder')",
        [],
    )
    .unwrap();

    let sg = swing_graph(&conn, 1, None).expect("swing_graph");
    assert!(sg.is_partial);
    assert!(sg.has_gaps);
    assert_eq!(sg.points.len(), 4);
    assert!(sg.points[0].is_owner_move); // Black moved on ply 1!
    assert!(!sg.points[1].is_owner_move);
    assert!(sg.points[0].crossed_band);
    assert!(sg.points[0].is_critical);
    assert_eq!(sg.points[0].marker.as_deref(), Some("critical"));

    // Gap strictly preserved as None.
    assert_eq!(sg.points[1].win_chance_white, None);
    assert!(!sg.points[1].is_critical);
    assert_eq!(sg.points[1].marker, None);

    // Mate > 0 for White = 100.0.
    assert_approx(sg.points[2].win_chance_white.unwrap(), 100.0, "mate white");
    // Blunder marker takes precedence over critical.
    assert_eq!(sg.points[3].marker.as_deref(), Some("blunder"));

    // Wrong run_id returns NotFound.
    let err = swing_graph(&conn, 1, Some(999)).expect_err("wrong run");
    assert_eq!(err.code, ErrorCode::NotFound);
}

#[test]
fn material_chart_openings_opponent_compare_and_calendar_work() {
    let conn = open_temp_db();
    let fixture = load_fixture();
    populate_fixture_db(&conn, &fixture);

    // Update material points on G3 (black) and G1 (white) for material_chart.
    conn.execute(
        "UPDATE moves SET material_white = 39, material_black = 39 WHERE game_id = 3 AND ply = 1",
        [],
    )
    .unwrap();
    conn.execute(
        "UPDATE moves SET material_white = 36, material_black = 39 WHERE game_id = 3 AND ply = 2",
        [],
    )
    .unwrap();
    let mc = material_chart(&conn, 3).expect("material_chart");
    assert_eq!(mc.perspective, "black");
    assert_eq!(mc.points[0].balance, Some(0));
    assert_eq!(mc.points[1].balance, Some(3)); // Black up a minor piece (+3)
    assert_eq!(mc.points[2].balance, None); // missing preserved as None

    // Opening stats across fixture.
    let openings = opening_stats(&conn, &StatsFilter::default()).expect("opening_stats");
    assert_eq!(openings.openings.len(), 1);
    assert_eq!(openings.openings[0].eco.as_deref(), Some("C50"));
    assert_eq!(openings.openings[0].games, 7);
    assert_eq!(openings.openings[0].result_games, 6);
    assert_eq!(openings.openings[0].analysed_games, 6);

    // Opponent analysis (case-insensitive "opp").
    let opp = opponent_analysis(&conn, "  opp ").expect("opponent_analysis");
    assert_eq!(opp.sample_size.in_scope_games, 7);
    assert_eq!(opp.as_white.games, 4); // G1, G2, G5, G7
    assert_eq!(opp.as_black.games, 3); // G3, G4, G6
    let unknown = opponent_analysis(&conn, "nobody").expect("unknown opp");
    assert_eq!(unknown.sample_size.in_scope_games, 0);
    assert_eq!(unknown.stats.win_pct, None);
    assert_eq!(
        opponent_analysis(&conn, "   ").unwrap_err().code,
        ErrorCode::InvalidInput
    );

    // Compare two games: G1 vs G2 (set distinct opening plies).
    conn.execute(
        "UPDATE moves SET uci = 'e2e4', san = 'e4' WHERE game_id IN (1, 2) AND ply = 1",
        [],
    )
    .unwrap();
    conn.execute(
        "UPDATE moves SET uci = 'e7e5', san = 'e5' WHERE game_id IN (1, 2) AND ply = 2",
        [],
    )
    .unwrap();
    conn.execute(
        "UPDATE moves SET uci = 'g1f3', san = 'Nf3' WHERE game_id = 1 AND ply = 3",
        [],
    )
    .unwrap();
    conn.execute(
        "UPDATE moves SET uci = 'f2f4', san = 'f4' WHERE game_id = 2 AND ply = 3",
        [],
    )
    .unwrap();
    let cmp = compare_two_games(&conn, 1, 2).expect("compare_two_games");
    assert!(cmp.same_start_fen);
    assert_eq!(cmp.shared_opening_plies, 2);
    let div = cmp.divergence.expect("divergence");
    assert_eq!(div.ply, 3);
    assert_eq!(div.game_a_san.as_deref(), Some("Nf3"));
    assert_eq!(div.game_b_san.as_deref(), Some("f4"));
    assert_approx(
        cmp.game_a.owner_accuracy.unwrap(),
        59.45355628393293,
        "cmp game_a acc",
    );
    assert_approx(
        cmp.game_b.owner_accuracy.unwrap(),
        38.712475787998955,
        "cmp game_b acc",
    );
    assert!(cmp.mixed_runs_warning.is_none());

    // Identical game comparison has no divergence.
    let same = compare_two_games(&conn, 1, 1).expect("self compare");
    assert!(same.divergence.is_none());

    // Training calendar from activity_log.
    for (kind, at) in [
        ("puzzle_solved", "2026-12-20T09:00:00Z"),
        ("puzzle_solved", "2026-12-20T09:05:00Z"),
        ("game_analysed", "2026-12-21T10:00:00Z"),
        ("puzzle_solved", "2026-12-25T18:00:00Z"),
        ("game_analysed", "2026-12-26T08:00:00Z"),
        ("outside_range", "2026-12-10T08:00:00Z"),
    ] {
        conn.execute(
            "INSERT INTO activity_log (kind, at) VALUES (?1, ?2)",
            params![kind, at],
        )
        .unwrap();
    }
    let cal = training_calendar(&conn, "2026-12-20", "2026-12-26").expect("training_calendar");
    assert_eq!(cal.total_events, 5);
    assert_eq!(cal.active_days, 4);
    assert_eq!(cal.longest_streak_days, 2);
    assert_eq!(cal.current_streak_days, 2);
    assert_eq!(cal.totals_by_kind["puzzle_solved"], 3);
    assert_eq!(cal.totals_by_kind["game_analysed"], 2);
    assert_eq!(
        training_calendar(&conn, "2026-12-27", "2026-12-26")
            .unwrap_err()
            .code,
        ErrorCode::InvalidInput
    );
}
