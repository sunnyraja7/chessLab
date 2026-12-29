// SPDX-License-Identifier: GPL-3.0-or-later

import type * as cg from "@lichess-org/chessground/types";
import { Chess } from "chess.js";
import {
  type ChangeEvent,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { ScreenStateView } from "../../components/ScreenStateView";
import type { AppError } from "../../lib/generated/AppError";
import type { ColorSide } from "../../lib/generated/ColorSide";
import type { DeviationBy } from "../../lib/generated/DeviationBy";
import type { GameListItem } from "../../lib/generated/GameListItem";
import type { GameRepertoireComparison } from "../../lib/generated/GameRepertoireComparison";
import type { Repertoire } from "../../lib/generated/Repertoire";
import type { RepertoireImportReportDto } from "../../lib/generated/RepertoireImportReportDto";
import type { RepertoireLineStats } from "../../lib/generated/RepertoireLineStats";
import type { RepertoireStats } from "../../lib/generated/RepertoireStats";
import type { RepertoireTreeEdge } from "../../lib/generated/RepertoireTreeEdge";
import type { RepertoireTreeNode } from "../../lib/generated/RepertoireTreeNode";
import {
  libraryQueryGames,
  repertoireCompareGame,
  repertoireCreate,
  repertoireDelete,
  repertoireDeleteMove,
  repertoireImportPgn,
  repertoireList,
  repertoirePlayMove,
  repertoireRename,
  repertoireSetNote,
  repertoireSetPreferred,
  repertoireStats,
  repertoireTree,
} from "../../lib/ipc";
import {
  type BoardMoveEvent,
  type BoardOrientation,
  ChessBoard,
  STARTING_FEN,
} from "../board";

const WEAK_LINE_MIN_GAMES = 5;

interface HistoryEntry {
  fen: string;
  positionKey: string;
  lastMove: readonly [cg.Key, cg.Key] | null;
  label: string;
}

function positionKeyFromFen(fen: string): string {
  const parts = fen.trim().split(/\s+/);
  return parts.slice(0, 4).join(" ");
}

function parseLastMoveFromUci(uci: string): readonly [cg.Key, cg.Key] | null {
  const trimmed = uci.trim().toLowerCase();
  if (trimmed.length < 4) {
    return null;
  }
  return [trimmed.slice(0, 2) as cg.Key, trimmed.slice(2, 4) as cg.Key];
}

function formatPct(value: number | null): string {
  if (value === null || !Number.isFinite(value)) {
    return "—";
  }
  return `${value.toFixed(1)}%`;
}

function formatDeviationBy(by: DeviationBy): string {
  if (by === "owner") {
    return "You left book";
  }
  if (by === "opponent") {
    return "Opponent left book";
  }
  return "No deviation";
}

function isConfirmedWeakLine(line: RepertoireLineStats): boolean {
  return (
    line.is_weak_line &&
    line.games >= WEAK_LINE_MIN_GAMES &&
    line.result_games >= WEAK_LINE_MIN_GAMES
  );
}

function collectTranspositionCounts(
  root: RepertoireTreeNode | null,
): Map<string, number> {
  const counts = new Map<string, number>();
  if (!root) {
    return counts;
  }
  const visit = (node: RepertoireTreeNode) => {
    counts.set(node.position_key, (counts.get(node.position_key) ?? 0) + 1);
    if (node.is_cycle) {
      return;
    }
    for (const edge of node.edges) {
      visit(edge.child);
    }
  };
  visit(root);
  return counts;
}

function findNodeByPositionKey(
  root: RepertoireTreeNode | null,
  targetKey: string,
): RepertoireTreeNode | null {
  if (!root) {
    return null;
  }
  if (root.position_key === targetKey && !root.is_cycle) {
    return root;
  }
  let cycleFallback: RepertoireTreeNode | null =
    root.position_key === targetKey ? root : null;
  for (const edge of root.edges) {
    const found = findNodeByPositionKey(edge.child, targetKey);
    if (found) {
      if (!found.is_cycle) {
        return found;
      }
      cycleFallback = cycleFallback ?? found;
    }
  }
  return cycleFallback;
}

function buildGameLabel(game: GameListItem): string {
  const white = game.white ?? "Unknown";
  const black = game.black ?? "Unknown";
  const date = game.played_date ?? "undated";
  const opening = game.eco ? ` · ${game.eco}` : "";
  return `#${game.id} ${white} vs ${black} (${date}${opening})`;
}

function navigateToGame(gameId: number, ply: number | null) {
  window.dispatchEvent(
    new CustomEvent("chesslab:navigate", {
      detail: {
        screen: "review",
        gameId,
        ...(ply !== null ? { ply } : {}),
      },
    }),
  );
}

function readLocalFileText(file: File): Promise<string> {
  if (typeof file.text === "function") {
    return file.text();
  }
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () =>
      resolve(typeof reader.result === "string" ? reader.result : "");
    reader.onerror = () => reject(new Error("Could not read selected file."));
    reader.readAsText(file);
  });
}

function countTreeEdges(root: RepertoireTreeNode | null): number {
  if (!root) {
    return 0;
  }
  let total = 0;
  const seen = new Set<string>();
  const visit = (node: RepertoireTreeNode) => {
    if (node.is_cycle || seen.has(node.position_key)) {
      return;
    }
    seen.add(node.position_key);
    for (const edge of node.edges) {
      total += 1;
      visit(edge.child);
    }
  };
  visit(root);
  return total;
}

const inputStyle = {
  backgroundColor: "var(--bg-surface-elevated)",
  border: "1px solid var(--border-strong)",
  borderRadius: "var(--radius-sm)",
  padding: "6px 10px",
  fontSize: "13px",
  color: "var(--text-primary)",
};

const badgeStyle = {
  display: "inline-flex",
  alignItems: "center",
  gap: "4px",
  padding: "2px 8px",
  borderRadius: "999px",
  fontSize: "11px",
  fontWeight: 600,
  border: "1px solid var(--border-strong)",
  backgroundColor: "var(--bg-surface-elevated)",
  color: "var(--text-secondary)",
};

const statBoxStyle = {
  backgroundColor: "var(--bg-surface-elevated)",
  border: "1px solid var(--border-subtle)",
  borderRadius: "var(--radius-sm)",
  padding: "8px 12px",
  minWidth: "105px",
  display: "flex",
  flexDirection: "column" as const,
  gap: "2px",
};

interface TreeBranchProps {
  node: RepertoireTreeNode;
  depth: number;
  currentPositionKey: string;
  transpositionCounts: Map<string, number>;
  onJump: (
    fen: string,
    positionKey: string,
    uci: string | null,
    label: string,
  ) => void;
}

function TreeBranch({
  node,
  depth,
  currentPositionKey,
  transpositionCounts,
  onJump,
}: TreeBranchProps) {
  if (depth > 8 || node.edges.length === 0) {
    return null;
  }
  return (
    <ul
      style={{
        listStyle: "none",
        margin: "4px 0 0",
        paddingLeft: depth === 0 ? "0" : "14px",
        borderLeft: depth === 0 ? "none" : "1px solid var(--border-subtle)",
        display: "flex",
        flexDirection: "column",
        gap: "4px",
      }}
    >
      {node.edges.map((edge: RepertoireTreeEdge) => {
        const isCurrent = edge.child.position_key === currentPositionKey;
        const isTransposition =
          (transpositionCounts.get(edge.child.position_key) ?? 0) > 1;
        return (
          <li key={`${node.position_key}:${edge.mv.id}`}>
            <div
              style={{
                display: "flex",
                alignItems: "center",
                gap: "6px",
                flexWrap: "wrap",
              }}
            >
              <button
                type="button"
                className="btn btn-compact mono"
                aria-current={isCurrent ? "true" : undefined}
                style={{
                  borderColor: isCurrent
                    ? "var(--accent-border)"
                    : "var(--border-subtle)",
                  backgroundColor: isCurrent
                    ? "var(--bg-active)"
                    : "var(--bg-surface-elevated)",
                  fontWeight: edge.mv.is_preferred ? 700 : 500,
                }}
                onClick={() =>
                  onJump(
                    edge.child.fen,
                    edge.child.position_key,
                    edge.mv.uci,
                    edge.mv.san,
                  )
                }
              >
                {edge.mv.is_preferred ? "★ " : ""}
                {edge.mv.san}
              </button>
              {edge.mv.is_preferred && (
                <span
                  style={{
                    ...badgeStyle,
                    borderColor: "var(--accent-border)",
                    color: "var(--accent)",
                  }}
                >
                  Preferred
                </span>
              )}
              {isTransposition && (
                <span
                  style={{
                    ...badgeStyle,
                    borderColor: "var(--status-info-border)",
                    color: "var(--status-info)",
                  }}
                >
                  Transposition
                </span>
              )}
              {edge.child.is_cycle && (
                <span
                  style={{
                    ...badgeStyle,
                    borderColor: "var(--status-warn-border)",
                    color: "var(--status-warn)",
                  }}
                >
                  Cycle
                </span>
              )}
              {edge.mv.note && (
                <span
                  style={{
                    fontSize: "11px",
                    color: "var(--text-muted)",
                    maxWidth: "240px",
                    overflow: "hidden",
                    textOverflow: "ellipsis",
                    whiteSpace: "nowrap",
                  }}
                  title={edge.mv.note}
                >
                  Note: {edge.mv.note}
                </span>
              )}
            </div>
            {!edge.child.is_cycle && (
              <TreeBranch
                node={edge.child}
                depth={depth + 1}
                currentPositionKey={currentPositionKey}
                transpositionCounts={transpositionCounts}
                onJump={onJump}
              />
            )}
          </li>
        );
      })}
    </ul>
  );
}

export function RepertoireScreen() {
  const [activeColor, setActiveColor] = useState<ColorSide>("white");
  const [repertoires, setRepertoires] = useState<Repertoire[]>([]);
  const [selectedId, setSelectedId] = useState<number | null>(null);

  const [loadingList, setLoadingList] = useState(true);
  const [loadingDetail, setLoadingDetail] = useState(false);
  const [error, setError] = useState<AppError | null>(null);
  const [actionError, setActionError] = useState<AppError | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  // Create / rename / delete state
  const [newName, setNewName] = useState("");
  const [creating, setCreating] = useState(false);
  const [editingName, setEditingName] = useState(false);
  const [renameDraft, setRenameDraft] = useState("");
  const [confirmDeleteRep, setConfirmDeleteRep] = useState(false);

  // Tree & board state
  const [treeRoot, setTreeRoot] = useState<RepertoireTreeNode | null>(null);
  const [fallbackNode, setFallbackNode] = useState<RepertoireTreeNode | null>(
    null,
  );
  const [stats, setStats] = useState<RepertoireStats | null>(null);
  const [currentFen, setCurrentFen] = useState<string>(STARTING_FEN);
  const [currentPosKey, setCurrentPosKey] = useState<string>(
    positionKeyFromFen(STARTING_FEN),
  );
  const [lastMove, setLastMove] = useState<readonly [cg.Key, cg.Key] | null>(
    null,
  );
  const [orientation, setOrientation] = useState<BoardOrientation>("white");
  const [history, setHistory] = useState<HistoryEntry[]>([
    {
      fen: STARTING_FEN,
      positionKey: positionKeyFromFen(STARTING_FEN),
      lastMove: null,
      label: "Start",
    },
  ]);

  // Note / delete-move editors
  const [noteDrafts, setNoteDrafts] = useState<Record<number, string>>({});
  const [confirmDeleteMoveId, setConfirmDeleteMoveId] = useState<number | null>(
    null,
  );
  const [selectedLineMoveId, setSelectedLineMoveId] = useState<number | null>(
    null,
  );

  // PGN import panel
  const [sideTab, setSideTab] = useState<
    "editor" | "import" | "stats" | "compare"
  >("editor");
  const [pgnText, setPgnText] = useState("");
  const [ownerNameFilter, setOwnerNameFilter] = useState("");
  const [markMainlinePreferred, setMarkMainlinePreferred] = useState(true);
  const [markGoodNagsPreferred, setMarkGoodNagsPreferred] = useState(true);
  const [importing, setImporting] = useState(false);
  const [importReport, setImportReport] =
    useState<RepertoireImportReportDto | null>(null);

  // Game comparison
  const [games, setGames] = useState<GameListItem[]>([]);
  const [loadingGames, setLoadingGames] = useState(false);
  const [selectedGameId, setSelectedGameId] = useState<number | null>(null);
  const [comparing, setComparing] = useState(false);
  const [comparison, setComparison] = useState<GameRepertoireComparison | null>(
    null,
  );

  const mountedRef = useRef(true);
  const listReqRef = useRef(0);
  const detailReqRef = useRef(0);
  const gamesReqRef = useRef(0);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const resetBoard = useCallback((color: ColorSide) => {
    const startKey = positionKeyFromFen(STARTING_FEN);
    setCurrentFen(STARTING_FEN);
    setCurrentPosKey(startKey);
    setLastMove(null);
    setOrientation(color);
    setHistory([
      {
        fen: STARTING_FEN,
        positionKey: startKey,
        lastMove: null,
        label: "Start",
      },
    ]);
  }, []);

  const loadRepertoires = useCallback(
    async (color: ColorSide, preferId?: number | null) => {
      const reqId = ++listReqRef.current;
      setLoadingList(true);
      setError(null);
      setActionError(null);
      const res = await repertoireList(color);
      if (!mountedRef.current || reqId !== listReqRef.current) {
        return;
      }
      setLoadingList(false);
      if (!res.ok) {
        setError(res.error);
        setRepertoires([]);
        setSelectedId(null);
        return;
      }
      setRepertoires(res.data);
      const targetId =
        preferId !== undefined &&
        preferId !== null &&
        res.data.some((r) => r.id === preferId)
          ? preferId
          : (res.data[0]?.id ?? null);
      setSelectedId(targetId);
    },
    [],
  );

  const loadDetail = useCallback(async (repId: number) => {
    const reqId = ++detailReqRef.current;
    setLoadingDetail(true);
    setActionError(null);
    const [treeRes, statsRes] = await Promise.all([
      repertoireTree(repId, STARTING_FEN, 16),
      repertoireStats(repId),
    ]);
    if (!mountedRef.current || reqId !== detailReqRef.current) {
      return;
    }
    setLoadingDetail(false);
    if (treeRes.ok) {
      setTreeRoot(treeRes.data);
    } else {
      setActionError(treeRes.error);
      setTreeRoot(null);
    }
    if (statsRes.ok) {
      setStats(statsRes.data);
    } else {
      setActionError(statsRes.error);
      setStats(null);
    }
  }, []);

  const loadGamesForColor = useCallback(async (color: ColorSide) => {
    const reqId = ++gamesReqRef.current;
    setLoadingGames(true);
    const res = await libraryQueryGames({
      filter: {
        search: null,
        date_from: null,
        date_to: null,
        opening: null,
        eco: null,
        result: null,
        color,
        platform: null,
        time_control: null,
        has_blunders: null,
        analysis_status: null,
        tag: null,
        include_deleted: false,
        deleted_only: false,
        primary_only: true,
      },
      sort_by: "played_date",
      sort_dir: "desc",
      page: 1,
      page_size: 100,
    });
    if (!mountedRef.current || reqId !== gamesReqRef.current) {
      return;
    }
    setLoadingGames(false);
    if (res.ok) {
      setGames(res.data.items);
      setSelectedGameId((prev) =>
        prev !== null && res.data.items.some((g) => g.id === prev)
          ? prev
          : (res.data.items[0]?.id ?? null),
      );
    } else {
      setGames([]);
      setSelectedGameId(null);
    }
  }, []);

  useEffect(() => {
    setConfirmDeleteRep(false);
    setEditingName(false);
    setImportReport(null);
    setComparison(null);
    setNotice(null);
    resetBoard(activeColor);
    void loadRepertoires(activeColor);
    void loadGamesForColor(activeColor);
  }, [activeColor, loadRepertoires, loadGamesForColor, resetBoard]);

  useEffect(() => {
    if (selectedId === null) {
      setTreeRoot(null);
      setFallbackNode(null);
      setStats(null);
      setComparison(null);
      return;
    }
    setConfirmDeleteRep(false);
    setEditingName(false);
    setFallbackNode(null);
    setComparison(null);
    setSelectedLineMoveId(null);
    void loadDetail(selectedId);
  }, [selectedId, loadDetail]);

  const selectedRep = useMemo(
    () => repertoires.find((r) => r.id === selectedId) ?? null,
    [repertoires, selectedId],
  );

  const transpositionCounts = useMemo(
    () => collectTranspositionCounts(treeRoot),
    [treeRoot],
  );

  const totalTreeEdges = useMemo(() => countTreeEdges(treeRoot), [treeRoot]);

  const currentNode = useMemo(() => {
    const inTree = findNodeByPositionKey(treeRoot, currentPosKey);
    if (inTree && (!inTree.is_cycle || inTree.edges.length > 0)) {
      return inTree;
    }
    if (fallbackNode && fallbackNode.position_key === currentPosKey) {
      return fallbackNode;
    }
    return inTree;
  }, [treeRoot, fallbackNode, currentPosKey]);

  // If the user navigated beyond the root expansion depth, fetch subtree for current FEN.
  useEffect(() => {
    if (!selectedId || !treeRoot) {
      return;
    }
    const found = findNodeByPositionKey(treeRoot, currentPosKey);
    if (found && !found.is_cycle) {
      return;
    }
    let cancelled = false;
    void repertoireTree(selectedId, currentFen, 8).then((res) => {
      if (!cancelled && mountedRef.current && res.ok) {
        setFallbackNode(res.data);
      }
    });
    return () => {
      cancelled = true;
    };
  }, [selectedId, treeRoot, currentPosKey, currentFen]);

  // Keep note drafts synchronized with visible outgoing edges.
  useEffect(() => {
    if (!currentNode) {
      return;
    }
    setNoteDrafts((prev) => {
      const next = { ...prev };
      for (const edge of currentNode.edges) {
        if (!(edge.mv.id in next)) {
          next[edge.mv.id] = edge.mv.note ?? "";
        }
      }
      return next;
    });
  }, [currentNode]);

  const currentTranspositionCount = transpositionCounts.get(currentPosKey) ?? 0;

  const sideToMove = useMemo(() => {
    try {
      return new Chess(currentFen).turn() === "b" ? "Black" : "White";
    } catch {
      return "—";
    }
  }, [currentFen]);

  const jumpToPosition = useCallback(
    (
      fen: string,
      positionKey: string,
      uci: string | null,
      label: string,
      pushHistory = true,
    ) => {
      const movePair = uci ? parseLastMoveFromUci(uci) : null;
      setCurrentFen(fen);
      setCurrentPosKey(positionKey);
      setLastMove(movePair);
      if (pushHistory) {
        setHistory((prev) => {
          const last = prev[prev.length - 1];
          if (last && last.positionKey === positionKey) {
            return prev;
          }
          return [...prev, { fen, positionKey, lastMove: movePair, label }];
        });
      }
    },
    [],
  );

  const handleStepBack = useCallback(() => {
    setHistory((prev) => {
      if (prev.length <= 1) {
        return prev;
      }
      const next = prev.slice(0, -1);
      const target = next[next.length - 1];
      if (target) {
        setCurrentFen(target.fen);
        setCurrentPosKey(target.positionKey);
        setLastMove(target.lastMove);
      }
      return next;
    });
  }, []);

  const handleCreate = async () => {
    const trimmed = newName.trim();
    if (!trimmed) {
      return;
    }
    setCreating(true);
    setActionError(null);
    setNotice(null);
    const res = await repertoireCreate(trimmed, activeColor);
    if (!mountedRef.current) {
      return;
    }
    setCreating(false);
    if (!res.ok) {
      setActionError(res.error);
      return;
    }
    setNewName("");
    setNotice(`Created ${activeColor} repertoire "${res.data.name}".`);
    await loadRepertoires(activeColor, res.data.id);
    resetBoard(activeColor);
  };

  const handleRename = async () => {
    if (!selectedRep) {
      return;
    }
    const trimmed = renameDraft.trim();
    if (!trimmed) {
      return;
    }
    setActionError(null);
    const res = await repertoireRename(selectedRep.id, trimmed);
    if (!mountedRef.current) {
      return;
    }
    if (!res.ok) {
      setActionError(res.error);
      return;
    }
    setEditingName(false);
    setNotice(`Renamed repertoire to "${trimmed}".`);
    await loadRepertoires(activeColor, selectedRep.id);
    await loadDetail(selectedRep.id);
  };

  const handleDeleteRep = async () => {
    if (!selectedRep) {
      return;
    }
    setActionError(null);
    const removedName = selectedRep.name;
    const res = await repertoireDelete(selectedRep.id);
    if (!mountedRef.current) {
      return;
    }
    if (!res.ok) {
      setActionError(res.error);
      return;
    }
    setConfirmDeleteRep(false);
    setNotice(`Deleted repertoire "${removedName}".`);
    resetBoard(activeColor);
    await loadRepertoires(activeColor);
  };

  const handlePlayBoardMove = useCallback(
    async (move: BoardMoveEvent) => {
      if (!selectedRep) {
        return;
      }
      setActionError(null);
      setNotice(null);
      const res = await repertoirePlayMove({
        repertoire_id: selectedRep.id,
        fen_before: currentFen,
        move_str: move.uci,
        is_preferred: false,
        note: null,
      });
      if (!mountedRef.current) {
        return;
      }
      if (!res.ok) {
        setActionError(res.error);
        return;
      }
      const played = res.data;
      jumpToPosition(
        played.resulting_fen,
        played.resulting_position_key,
        played.mv.uci,
        played.mv.san,
      );
      setNotice(
        `Added/selected move ${played.mv.san} at transposition key ${played.mv.position_key}.`,
      );
      await loadDetail(selectedRep.id);
    },
    [selectedRep, currentFen, jumpToPosition, loadDetail],
  );

  const handleTogglePreferred = async (
    moveId: number,
    nextPreferred: boolean,
  ) => {
    if (!selectedRep) {
      return;
    }
    setActionError(null);
    const res = await repertoireSetPreferred(moveId, nextPreferred);
    if (!mountedRef.current) {
      return;
    }
    if (!res.ok) {
      setActionError(res.error);
      return;
    }
    setNotice(
      nextPreferred ? "Marked move as preferred." : "Cleared preferred marker.",
    );
    await loadDetail(selectedRep.id);
  };

  const handleSaveNote = async (moveId: number) => {
    if (!selectedRep) {
      return;
    }
    setActionError(null);
    const draft = (noteDrafts[moveId] ?? "").trim();
    const res = await repertoireSetNote(
      moveId,
      draft.length > 0 ? draft : null,
    );
    if (!mountedRef.current) {
      return;
    }
    if (!res.ok) {
      setActionError(res.error);
      return;
    }
    setNotice(draft.length > 0 ? "Saved move note." : "Cleared move note.");
    await loadDetail(selectedRep.id);
  };

  const handleDeleteMove = async (moveId: number) => {
    if (!selectedRep) {
      return;
    }
    setActionError(null);
    const res = await repertoireDeleteMove(moveId);
    if (!mountedRef.current) {
      return;
    }
    if (!res.ok) {
      setActionError(res.error);
      return;
    }
    setConfirmDeleteMoveId(null);
    setNotice("Removed move from repertoire.");
    await loadDetail(selectedRep.id);
  };

  const handleFileChange = async (event: ChangeEvent<HTMLInputElement>) => {
    const file = event.target.files?.[0];
    if (!file) {
      return;
    }
    try {
      const content = await readLocalFileText(file);
      if (mountedRef.current) {
        setPgnText(content);
        setNotice(`Loaded ${file.name} (${content.length} chars) for import.`);
      }
    } catch (err) {
      if (mountedRef.current) {
        setNotice(
          err instanceof Error ? err.message : "Could not read selected file.",
        );
      }
    }
    event.target.value = "";
  };

  const handleImportPgn = async () => {
    if (!selectedRep || !pgnText.trim()) {
      return;
    }
    setImporting(true);
    setActionError(null);
    setImportReport(null);
    setNotice(null);
    const res = await repertoireImportPgn({
      repertoire_id: selectedRep.id,
      pgn_text: pgnText,
      game_index: null,
      owner_name_filter: ownerNameFilter.trim() || null,
      mark_mainline_owner_preferred: markMainlinePreferred,
      mark_good_nags_preferred: markGoodNagsPreferred,
    });
    if (!mountedRef.current) {
      return;
    }
    setImporting(false);
    if (!res.ok) {
      setActionError(res.error);
      return;
    }
    setImportReport(res.data);
    setNotice(
      `Imported ${res.data.games_imported} game(s), processed ${res.data.moves_processed} moves.`,
    );
    await loadDetail(selectedRep.id);
  };

  const handleCompareGame = async () => {
    if (!selectedRep || selectedGameId === null) {
      return;
    }
    setComparing(true);
    setActionError(null);
    setComparison(null);
    const res = await repertoireCompareGame(selectedGameId, selectedRep.id);
    if (!mountedRef.current) {
      return;
    }
    setComparing(false);
    if (!res.ok) {
      setActionError(res.error);
      return;
    }
    setComparison(res.data);
  };

  const selectedLine = useMemo(
    () =>
      stats?.lines.find((line) => line.move_id === selectedLineMoveId) ?? null,
    [stats, selectedLineMoveId],
  );

  const edgesHere = currentNode?.edges ?? [];

  return (
    <div className="screen">
      <header className="screen-header">
        <div>
          <h1 className="screen-title">Repertoire</h1>
          <p className="screen-subtitle">
            Build separate White and Black position-keyed opening trees, import
            PGN variations, track deviations, and spot weak lines (≥5 games
            only).
          </p>
        </div>
        <div
          role="tablist"
          aria-label="Repertoire color"
          className="licence-tabs"
          style={{ marginBottom: 0 }}
        >
          <button
            type="button"
            role="tab"
            aria-selected={activeColor === "white"}
            className="licence-tab"
            onClick={() => setActiveColor("white")}
          >
            White Repertoire
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={activeColor === "black"}
            className="licence-tab"
            onClick={() => setActiveColor("black")}
          >
            Black Repertoire
          </button>
        </div>
      </header>

      {/* Repertoire selector & CRUD toolbar */}
      <section
        className="card"
        aria-label="Repertoire selector"
        style={{
          padding: "14px 16px",
          display: "flex",
          flexDirection: "column",
          gap: "12px",
        }}
      >
        <div
          style={{
            display: "flex",
            flexWrap: "wrap",
            gap: "10px",
            alignItems: "center",
            justifyContent: "space-between",
          }}
        >
          <div
            style={{
              display: "flex",
              flexWrap: "wrap",
              gap: "8px",
              alignItems: "center",
            }}
          >
            {repertoires.map((rep) => {
              const active = rep.id === selectedId;
              return (
                <button
                  key={rep.id}
                  type="button"
                  className={`btn btn-compact ${active ? "btn-primary" : ""}`}
                  aria-pressed={active}
                  onClick={() => setSelectedId(rep.id)}
                >
                  {rep.name}
                </button>
              );
            })}
            {!loadingList && repertoires.length === 0 && (
              <span style={{ fontSize: "13px", color: "var(--text-muted)" }}>
                No {activeColor} repertoires yet.
              </span>
            )}
          </div>

          <div
            style={{
              display: "flex",
              flexWrap: "wrap",
              gap: "8px",
              alignItems: "center",
            }}
          >
            <input
              type="text"
              aria-label={`New ${activeColor} repertoire name`}
              placeholder={`New ${activeColor} repertoire…`}
              value={newName}
              onChange={(e) => setNewName(e.target.value)}
              style={{ ...inputStyle, width: "210px" }}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  void handleCreate();
                }
              }}
            />
            <button
              type="button"
              className="btn btn-primary btn-compact"
              onClick={() => void handleCreate()}
              disabled={creating || !newName.trim()}
            >
              {creating ? "Creating…" : "Create"}
            </button>
          </div>
        </div>

        {selectedRep && (
          <div
            style={{
              display: "flex",
              flexWrap: "wrap",
              gap: "8px",
              alignItems: "center",
              paddingTop: "10px",
              borderTop: "1px solid var(--border-subtle)",
            }}
          >
            {editingName ? (
              <>
                <input
                  type="text"
                  aria-label="Rename repertoire"
                  value={renameDraft}
                  onChange={(e) => setRenameDraft(e.target.value)}
                  style={{ ...inputStyle, width: "220px" }}
                />
                <button
                  type="button"
                  className="btn btn-primary btn-compact"
                  onClick={() => void handleRename()}
                  disabled={!renameDraft.trim()}
                >
                  Save name
                </button>
                <button
                  type="button"
                  className="btn btn-compact"
                  onClick={() => setEditingName(false)}
                >
                  Cancel
                </button>
              </>
            ) : (
              <>
                <span
                  style={{ fontSize: "13px", color: "var(--text-secondary)" }}
                >
                  Selected: <strong>{selectedRep.name}</strong> ({activeColor})
                  · <span className="mono">{totalTreeEdges}</span> stored moves
                </span>
                <button
                  type="button"
                  className="btn btn-compact"
                  onClick={() => {
                    setRenameDraft(selectedRep.name);
                    setEditingName(true);
                  }}
                >
                  Rename
                </button>
                {!confirmDeleteRep ? (
                  <button
                    type="button"
                    className="btn btn-compact"
                    style={{
                      borderColor: "var(--status-error-border)",
                      color: "var(--status-error)",
                    }}
                    onClick={() => setConfirmDeleteRep(true)}
                  >
                    Delete
                  </button>
                ) : (
                  <span
                    role="alert"
                    style={{
                      display: "inline-flex",
                      alignItems: "center",
                      gap: "6px",
                      fontSize: "12px",
                      color: "var(--status-error)",
                    }}
                  >
                    Delete &ldquo;{selectedRep.name}&rdquo; permanently?
                    <button
                      type="button"
                      className="btn btn-compact"
                      style={{
                        borderColor: "var(--status-error-border)",
                        backgroundColor: "var(--status-error-soft)",
                        color: "var(--status-error)",
                      }}
                      onClick={() => void handleDeleteRep()}
                    >
                      Confirm delete
                    </button>
                    <button
                      type="button"
                      className="btn btn-compact"
                      onClick={() => setConfirmDeleteRep(false)}
                    >
                      Cancel
                    </button>
                  </span>
                )}
              </>
            )}
          </div>
        )}
      </section>

      {notice && (
        <div className="inline-banner" role="status">
          <span>{notice}</span>
          <button
            type="button"
            className="btn btn-compact"
            onClick={() => setNotice(null)}
          >
            Dismiss
          </button>
        </div>
      )}

      {actionError && (
        <ScreenStateView
          kind="error"
          title="Repertoire action failed"
          message={actionError.message}
          error={actionError}
        />
      )}

      {loadingList && (
        <ScreenStateView
          kind="loading"
          title={`Loading ${activeColor} repertoires`}
          message="Fetching saved opening trees from the local database."
        />
      )}

      {!loadingList && error && (
        <ScreenStateView
          kind="error"
          title="Could not load repertoires"
          message={error.message}
          error={error}
          action={
            <button
              type="button"
              className="btn"
              onClick={() => void loadRepertoires(activeColor)}
            >
              Retry
            </button>
          }
        />
      )}

      {!loadingList && !error && !selectedRep && (
        <ScreenStateView
          kind="empty"
          title={`No ${activeColor} repertoire created yet`}
          message={`Create a ${activeColor} repertoire above to import opening PGN variations, build a transposition-aware move tree on the board, annotate key moves, and track deviations against your stored games.`}
        />
      )}

      {/* Main workspace for selected repertoire */}
      {!loadingList && !error && selectedRep && (
        <section
          aria-label="Repertoire workspace"
          style={{
            display: "grid",
            gridTemplateColumns: "minmax(280px, 440px) minmax(0, 1fr)",
            gap: "20px",
            alignItems: "start",
          }}
        >
          {/* Left: Interactive Board */}
          <div className="card" style={{ padding: "16px" }}>
            <div
              style={{
                display: "flex",
                alignItems: "center",
                justifyContent: "space-between",
                gap: "8px",
                marginBottom: "10px",
                flexWrap: "wrap",
              }}
            >
              <span style={{ fontWeight: 600, fontSize: "13px" }}>
                {sideToMove} to move
              </span>
              {currentTranspositionCount > 1 && (
                <span
                  style={{
                    ...badgeStyle,
                    borderColor: "var(--status-info-border)",
                    color: "var(--status-info)",
                  }}
                >
                  Transposition ({currentTranspositionCount} paths)
                </span>
              )}
            </div>

            <ChessBoard
              fen={currentFen}
              orientation={orientation}
              movableColor="both"
              lastMove={lastMove}
              ariaLabel={`${selectedRep.name} repertoire board`}
              onMove={(move) => void handlePlayBoardMove(move)}
            />

            <div className="btn-group" style={{ marginTop: "10px" }}>
              <button
                type="button"
                className="btn btn-compact"
                onClick={() => resetBoard(activeColor)}
              >
                Start
              </button>
              <button
                type="button"
                className="btn btn-compact"
                onClick={handleStepBack}
                disabled={history.length <= 1}
              >
                Back
              </button>
              <button
                type="button"
                className="btn btn-compact"
                onClick={() =>
                  setOrientation((prev) =>
                    prev === "white" ? "black" : "white",
                  )
                }
              >
                Flip
              </button>
            </div>

            <div
              style={{
                marginTop: "10px",
                paddingTop: "8px",
                borderTop: "1px solid var(--border-subtle)",
                fontSize: "11px",
                color: "var(--text-muted)",
              }}
            >
              <div>
                Position key (transposition-aware):{" "}
                <span className="mono">{currentPosKey}</span>
              </div>
              <div style={{ marginTop: "4px" }}>
                Path:{" "}
                <span className="mono">
                  {history.map((h) => h.label).join(" → ")}
                </span>
              </div>
            </div>
          </div>

          {/* Right: Editor / Import / Stats / Compare */}
          <div
            style={{
              display: "flex",
              flexDirection: "column",
              gap: "14px",
              minWidth: 0,
            }}
          >
            <div
              role="tablist"
              aria-label="Repertoire panels"
              className="licence-tabs"
              style={{ marginBottom: 0 }}
            >
              <button
                type="button"
                role="tab"
                aria-selected={sideTab === "editor"}
                className="licence-tab"
                onClick={() => setSideTab("editor")}
              >
                Tree Editor
              </button>
              <button
                type="button"
                role="tab"
                aria-selected={sideTab === "import"}
                className="licence-tab"
                onClick={() => setSideTab("import")}
              >
                Import PGN
              </button>
              <button
                type="button"
                role="tab"
                aria-selected={sideTab === "stats"}
                className="licence-tab"
                onClick={() => setSideTab("stats")}
              >
                Line Stats
              </button>
              <button
                type="button"
                role="tab"
                aria-selected={sideTab === "compare"}
                className="licence-tab"
                onClick={() => setSideTab("compare")}
              >
                Compare Game
              </button>
            </div>

            {loadingDetail && (
              <ScreenStateView
                kind="loading"
                title="Loading repertoire tree"
                message="Reading position-keyed moves and statistics."
              />
            )}

            {/* TREE EDITOR TAB */}
            {sideTab === "editor" && (
              <>
                <div className="card" style={{ padding: "16px" }}>
                  <h2 className="card-title">Moves at This Position</h2>
                  <p
                    className="card-text"
                    style={{ fontSize: "12px", marginBottom: "10px" }}
                  >
                    Play any legal move on the board to add it to this position
                    key. Mark preferred moves and attach notes below.
                  </p>

                  {edgesHere.length === 0 ? (
                    <p
                      style={{
                        fontSize: "13px",
                        color: "var(--text-muted)",
                        margin: 0,
                      }}
                    >
                      No saved repertoire moves from this position yet. Play a
                      move on the board or import a PGN.
                    </p>
                  ) : (
                    <div
                      style={{
                        display: "flex",
                        flexDirection: "column",
                        gap: "10px",
                      }}
                    >
                      {edgesHere.map((edge) => {
                        const mv = edge.mv;
                        const draft = noteDrafts[mv.id] ?? mv.note ?? "";
                        const confirmingDelete = confirmDeleteMoveId === mv.id;
                        return (
                          <div
                            key={mv.id}
                            style={{
                              border: "1px solid var(--border-subtle)",
                              backgroundColor: "var(--bg-surface-elevated)",
                              borderRadius: "var(--radius-sm)",
                              padding: "10px 12px",
                              display: "flex",
                              flexDirection: "column",
                              gap: "8px",
                            }}
                          >
                            <div
                              style={{
                                display: "flex",
                                alignItems: "center",
                                justifyContent: "space-between",
                                gap: "8px",
                                flexWrap: "wrap",
                              }}
                            >
                              <div
                                style={{
                                  display: "flex",
                                  alignItems: "center",
                                  gap: "8px",
                                }}
                              >
                                <button
                                  type="button"
                                  className="btn btn-compact mono"
                                  onClick={() =>
                                    jumpToPosition(
                                      edge.child.fen,
                                      edge.child.position_key,
                                      mv.uci,
                                      mv.san,
                                    )
                                  }
                                >
                                  {mv.san}
                                </button>
                                <span
                                  className="mono"
                                  style={{
                                    fontSize: "11px",
                                    color: "var(--text-muted)",
                                  }}
                                >
                                  {mv.uci}
                                </span>
                                {mv.is_preferred && (
                                  <span
                                    style={{
                                      ...badgeStyle,
                                      borderColor: "var(--accent-border)",
                                      color: "var(--accent)",
                                    }}
                                  >
                                    ★ Preferred
                                  </span>
                                )}
                              </div>

                              <div
                                style={{
                                  display: "flex",
                                  alignItems: "center",
                                  gap: "6px",
                                  flexWrap: "wrap",
                                }}
                              >
                                <button
                                  type="button"
                                  className={`btn btn-compact ${mv.is_preferred ? "btn-primary" : ""}`}
                                  aria-pressed={mv.is_preferred}
                                  onClick={() =>
                                    void handleTogglePreferred(
                                      mv.id,
                                      !mv.is_preferred,
                                    )
                                  }
                                >
                                  {mv.is_preferred
                                    ? "Unmark preferred"
                                    : "Mark preferred"}
                                </button>

                                {!confirmingDelete ? (
                                  <button
                                    type="button"
                                    className="btn btn-compact"
                                    onClick={() =>
                                      setConfirmDeleteMoveId(mv.id)
                                    }
                                  >
                                    Remove move
                                  </button>
                                ) : (
                                  <>
                                    <button
                                      type="button"
                                      className="btn btn-compact"
                                      style={{
                                        borderColor:
                                          "var(--status-error-border)",
                                        color: "var(--status-error)",
                                      }}
                                      onClick={() =>
                                        void handleDeleteMove(mv.id)
                                      }
                                    >
                                      Confirm remove
                                    </button>
                                    <button
                                      type="button"
                                      className="btn btn-compact"
                                      onClick={() =>
                                        setConfirmDeleteMoveId(null)
                                      }
                                    >
                                      Cancel
                                    </button>
                                  </>
                                )}
                              </div>
                            </div>

                            <div
                              style={{
                                display: "flex",
                                gap: "8px",
                                alignItems: "center",
                              }}
                            >
                              <input
                                type="text"
                                aria-label={`Note for ${mv.san}`}
                                placeholder="Add response or plan note…"
                                value={draft}
                                onChange={(e) =>
                                  setNoteDrafts((prev) => ({
                                    ...prev,
                                    [mv.id]: e.target.value,
                                  }))
                                }
                                style={{ ...inputStyle, flex: 1, minWidth: 0 }}
                              />
                              <button
                                type="button"
                                className="btn btn-compact"
                                onClick={() => void handleSaveNote(mv.id)}
                              >
                                Save note
                              </button>
                            </div>
                          </div>
                        );
                      })}
                    </div>
                  )}
                </div>

                <div className="card" style={{ padding: "16px" }}>
                  <h2 className="card-title">Opening Tree</h2>
                  {treeRoot && treeRoot.edges.length > 0 ? (
                    <TreeBranch
                      node={treeRoot}
                      depth={0}
                      currentPositionKey={currentPosKey}
                      transpositionCounts={transpositionCounts}
                      onJump={(fen, key, uci, label) =>
                        jumpToPosition(fen, key, uci, label)
                      }
                    />
                  ) : (
                    <p
                      style={{
                        fontSize: "13px",
                        color: "var(--text-muted)",
                        margin: 0,
                      }}
                    >
                      Tree is empty. Play a move on the board or import a PGN in
                      the Import PGN tab.
                    </p>
                  )}
                </div>
              </>
            )}

            {/* IMPORT PGN TAB */}
            {sideTab === "import" && (
              <div
                className="card"
                style={{
                  padding: "16px",
                  display: "flex",
                  flexDirection: "column",
                  gap: "12px",
                }}
              >
                <h2 className="card-title" style={{ margin: 0 }}>
                  Import Repertoire PGN
                </h2>
                <p className="card-text" style={{ fontSize: "13px" }}>
                  Paste PGN lines with variations, comments, and NAGs (!, !!),
                  or choose a local .pgn file. Transpositions merge
                  automatically by position key.
                </p>

                <div
                  style={{
                    display: "flex",
                    alignItems: "center",
                    gap: "10px",
                    flexWrap: "wrap",
                  }}
                >
                  <label
                    htmlFor="repertoire-pgn-file"
                    className="btn btn-compact"
                    style={{ cursor: "pointer" }}
                  >
                    Choose PGN file
                  </label>
                  <input
                    id="repertoire-pgn-file"
                    type="file"
                    accept=".pgn,.txt"
                    onChange={(e) => void handleFileChange(e)}
                    style={{ display: "none" }}
                  />
                  <input
                    type="text"
                    aria-label="Owner name filter"
                    placeholder="Optional owner name filter"
                    value={ownerNameFilter}
                    onChange={(e) => setOwnerNameFilter(e.target.value)}
                    style={{ ...inputStyle, width: "220px" }}
                  />
                </div>

                <textarea
                  aria-label="Repertoire PGN text"
                  rows={8}
                  placeholder={`[Event "My Repertoire"]\n1. e4 c5 (1... e5 2. Nf3) 2. Nf3 d6 *`}
                  value={pgnText}
                  onChange={(e) => setPgnText(e.target.value)}
                  style={{
                    ...inputStyle,
                    fontFamily: "var(--font-mono)",
                    fontSize: "12px",
                    resize: "vertical",
                  }}
                />

                <div
                  style={{
                    display: "flex",
                    flexWrap: "wrap",
                    gap: "14px",
                    fontSize: "12px",
                    color: "var(--text-secondary)",
                  }}
                >
                  <label
                    style={{
                      display: "inline-flex",
                      alignItems: "center",
                      gap: "6px",
                    }}
                  >
                    <input
                      type="checkbox"
                      checked={markMainlinePreferred}
                      onChange={(e) =>
                        setMarkMainlinePreferred(e.target.checked)
                      }
                    />
                    Mark mainline {activeColor} moves preferred
                  </label>
                  <label
                    style={{
                      display: "inline-flex",
                      alignItems: "center",
                      gap: "6px",
                    }}
                  >
                    <input
                      type="checkbox"
                      checked={markGoodNagsPreferred}
                      onChange={(e) =>
                        setMarkGoodNagsPreferred(e.target.checked)
                      }
                    />
                    Mark $1 / $3 moves preferred
                  </label>
                </div>

                <div className="btn-group">
                  <button
                    type="button"
                    className="btn btn-primary"
                    onClick={() => void handleImportPgn()}
                    disabled={importing || !pgnText.trim()}
                  >
                    {importing ? "Importing…" : "Import PGN into repertoire"}
                  </button>
                  <button
                    type="button"
                    className="btn"
                    onClick={() => {
                      setPgnText("");
                      setImportReport(null);
                    }}
                  >
                    Clear
                  </button>
                </div>

                {importReport && (
                  <div
                    role="status"
                    style={{
                      border: "1px solid var(--border-subtle)",
                      backgroundColor: "var(--bg-surface-elevated)",
                      borderRadius: "var(--radius-sm)",
                      padding: "12px",
                      fontSize: "13px",
                    }}
                  >
                    <dl className="diag-list">
                      <dt>Games found</dt>
                      <dd>{importReport.games_found}</dd>
                      <dt>Games imported</dt>
                      <dd>{importReport.games_imported}</dd>
                      <dt>Games skipped</dt>
                      <dd>{importReport.games_skipped}</dd>
                      <dt>Moves processed</dt>
                      <dd>{importReport.moves_processed}</dd>
                    </dl>
                    {importReport.errors.length > 0 && (
                      <div style={{ marginTop: "8px" }}>
                        <strong style={{ color: "var(--status-warn)" }}>
                          Import warnings/errors:
                        </strong>
                        <ul
                          style={{
                            margin: "4px 0 0",
                            paddingLeft: "18px",
                            fontSize: "12px",
                          }}
                        >
                          {importReport.errors.map((errItem) => (
                            <li
                              key={`${errItem.game_number}:${errItem.reason}`}
                            >
                              Game #{errItem.game_number}: {errItem.reason}
                            </li>
                          ))}
                        </ul>
                      </div>
                    )}
                  </div>
                )}
              </div>
            )}

            {/* LINE STATS TAB */}
            {sideTab === "stats" && (
              <div
                className="card"
                style={{
                  padding: "16px",
                  display: "flex",
                  flexDirection: "column",
                  gap: "14px",
                }}
              >
                <h2 className="card-title" style={{ margin: 0 }}>
                  Per-Line Repertoire Statistics
                </h2>

                {!stats ? (
                  <p className="card-text">
                    No statistics available yet for this repertoire.
                  </p>
                ) : (
                  <>
                    <div
                      style={{
                        display: "flex",
                        flexWrap: "wrap",
                        gap: "8px",
                      }}
                    >
                      <div style={statBoxStyle}>
                        <span
                          style={{
                            fontSize: "11px",
                            color: "var(--text-muted)",
                          }}
                        >
                          Total games
                        </span>
                        <span className="mono" style={{ fontWeight: 700 }}>
                          {stats.total_games}
                        </span>
                      </div>
                      <div style={statBoxStyle}>
                        <span
                          style={{
                            fontSize: "11px",
                            color: "var(--text-muted)",
                          }}
                        >
                          Finished results
                        </span>
                        <span className="mono" style={{ fontWeight: 700 }}>
                          {stats.total_result_games}
                        </span>
                      </div>
                      <div style={statBoxStyle}>
                        <span
                          style={{
                            fontSize: "11px",
                            color: "var(--text-muted)",
                          }}
                        >
                          Avg opening acc
                        </span>
                        <span className="mono" style={{ fontWeight: 700 }}>
                          {formatPct(stats.avg_opening_accuracy)}
                        </span>
                      </div>
                      <div style={statBoxStyle}>
                        <span
                          style={{
                            fontSize: "11px",
                            color: "var(--text-muted)",
                          }}
                        >
                          Weak lines (≥5g)
                        </span>
                        <span className="mono" style={{ fontWeight: 700 }}>
                          {stats.weak_line_count}
                        </span>
                      </div>
                    </div>

                    {stats.lines.length === 0 ? (
                      <p className="card-text">
                        Add moves to your repertoire and import games to see
                        per-line W/D/L %, opening accuracy, variations, and
                        deviations.
                      </p>
                    ) : (
                      <div style={{ overflowX: "auto" }}>
                        <table
                          style={{
                            width: "100%",
                            borderCollapse: "collapse",
                            fontSize: "12px",
                          }}
                        >
                          <thead>
                            <tr
                              style={{
                                textAlign: "left",
                                color: "var(--text-muted)",
                                borderBottom: "1px solid var(--border-subtle)",
                              }}
                            >
                              <th style={{ padding: "6px" }}>Move</th>
                              <th style={{ padding: "6px" }}>Games</th>
                              <th style={{ padding: "6px" }}>W / D / L</th>
                              <th style={{ padding: "6px" }}>Score</th>
                              <th style={{ padding: "6px" }}>Open Acc</th>
                              <th style={{ padding: "6px" }}>Line status</th>
                            </tr>
                          </thead>
                          <tbody>
                            {stats.lines.map((line) => {
                              const weak = isConfirmedWeakLine(line);
                              const tooLittle =
                                line.games < WEAK_LINE_MIN_GAMES;
                              const isSelected =
                                line.move_id === selectedLineMoveId;
                              return (
                                <tr
                                  key={line.move_id}
                                  style={{
                                    borderBottom:
                                      "1px solid var(--border-subtle)",
                                    backgroundColor: isSelected
                                      ? "var(--bg-active)"
                                      : "transparent",
                                  }}
                                >
                                  <td style={{ padding: "6px" }}>
                                    <button
                                      type="button"
                                      className="btn btn-compact mono"
                                      onClick={() =>
                                        setSelectedLineMoveId(line.move_id)
                                      }
                                    >
                                      {line.is_preferred ? "★ " : ""}
                                      {line.san}
                                    </button>
                                  </td>
                                  <td
                                    className="mono"
                                    style={{ padding: "6px" }}
                                  >
                                    {line.games}
                                    {line.unfinished > 0
                                      ? ` (${line.result_games} fin)`
                                      : ""}
                                  </td>
                                  <td
                                    className="mono"
                                    style={{ padding: "6px" }}
                                  >
                                    {formatPct(line.win_pct)} /{" "}
                                    {formatPct(line.draw_pct)} /{" "}
                                    {formatPct(line.loss_pct)}
                                  </td>
                                  <td
                                    className="mono"
                                    style={{ padding: "6px" }}
                                  >
                                    {formatPct(line.score_pct)}
                                  </td>
                                  <td
                                    className="mono"
                                    style={{ padding: "6px" }}
                                  >
                                    {formatPct(line.avg_opening_accuracy)}
                                  </td>
                                  <td style={{ padding: "6px" }}>
                                    {weak ? (
                                      <span
                                        style={{
                                          ...badgeStyle,
                                          borderColor:
                                            "var(--status-error-border)",
                                          backgroundColor:
                                            "var(--status-error-soft)",
                                          color: "var(--status-error)",
                                        }}
                                      >
                                        Weak line
                                      </span>
                                    ) : tooLittle ? (
                                      <span style={badgeStyle}>
                                        Too little data (&lt;5 games)
                                      </span>
                                    ) : (
                                      <span
                                        style={{
                                          ...badgeStyle,
                                          borderColor: "var(--accent-border)",
                                          color: "var(--accent)",
                                        }}
                                      >
                                        OK
                                      </span>
                                    )}
                                  </td>
                                </tr>
                              );
                            })}
                          </tbody>
                        </table>
                      </div>
                    )}

                    {selectedLine && (
                      <div
                        style={{
                          border: "1px solid var(--border-subtle)",
                          backgroundColor: "var(--bg-surface-elevated)",
                          borderRadius: "var(--radius-sm)",
                          padding: "12px",
                          fontSize: "12px",
                          display: "flex",
                          flexDirection: "column",
                          gap: "8px",
                        }}
                      >
                        <div
                          style={{
                            display: "flex",
                            justifyContent: "space-between",
                            alignItems: "center",
                            gap: "8px",
                            flexWrap: "wrap",
                          }}
                        >
                          <strong>
                            Details for{" "}
                            <span className="mono">{selectedLine.san}</span>
                          </strong>
                          <button
                            type="button"
                            className="btn btn-compact"
                            onClick={() => {
                              jumpToPosition(
                                selectedLine.fen,
                                selectedLine.position_key,
                                null,
                                selectedLine.san,
                              );
                              setSideTab("editor");
                            }}
                          >
                            Jump to position
                          </button>
                        </div>
                        {selectedLine.note && (
                          <div>Note: {selectedLine.note}</div>
                        )}
                        <div>
                          <strong>Frequent variations:</strong>{" "}
                          {selectedLine.frequent_variations.length > 0
                            ? selectedLine.frequent_variations
                                .map((v) => `${v.san} (${v.games})`)
                                .join(", ")
                            : "—"}
                        </div>
                        <div>
                          <strong>Common deviations:</strong>{" "}
                          {selectedLine.common_deviations.length > 0
                            ? selectedLine.common_deviations
                                .map(
                                  (d) =>
                                    `${d.played_san} (${formatDeviationBy(d.deviated_by)}, ${d.games})`,
                                )
                                .join(", ")
                            : "—"}
                        </div>
                      </div>
                    )}

                    <div
                      style={{
                        display: "grid",
                        gridTemplateColumns:
                          "repeat(auto-fit, minmax(220px, 1fr))",
                        gap: "12px",
                      }}
                    >
                      <div
                        style={{
                          border: "1px solid var(--border-subtle)",
                          borderRadius: "var(--radius-sm)",
                          padding: "10px 12px",
                          fontSize: "12px",
                        }}
                      >
                        <strong>Most frequent variations</strong>
                        {stats.frequent_variations.length === 0 ? (
                          <p
                            style={{
                              margin: "6px 0 0",
                              color: "var(--text-muted)",
                            }}
                          >
                            —
                          </p>
                        ) : (
                          <ul
                            style={{ margin: "6px 0 0", paddingLeft: "18px" }}
                          >
                            {stats.frequent_variations.slice(0, 8).map((v) => (
                              <li key={`${v.position_key}:${v.uci}`}>
                                <span className="mono">{v.san}</span> —{" "}
                                {v.games} game(s)
                              </li>
                            ))}
                          </ul>
                        )}
                      </div>

                      <div
                        style={{
                          border: "1px solid var(--border-subtle)",
                          borderRadius: "var(--radius-sm)",
                          padding: "10px 12px",
                          fontSize: "12px",
                        }}
                      >
                        <strong>Common deviations</strong>
                        {stats.common_deviations.length === 0 ? (
                          <p
                            style={{
                              margin: "6px 0 0",
                              color: "var(--text-muted)",
                            }}
                          >
                            —
                          </p>
                        ) : (
                          <ul
                            style={{ margin: "6px 0 0", paddingLeft: "18px" }}
                          >
                            {stats.common_deviations.slice(0, 8).map((d) => (
                              <li
                                key={`${d.position_key}:${d.played_uci}:${d.deviated_by}`}
                              >
                                <span className="mono">{d.played_san}</span> (
                                {formatDeviationBy(d.deviated_by)}, {d.games})
                                {d.expected_preferred_san.length > 0
                                  ? ` · expected ${d.expected_preferred_san.join("/")}`
                                  : ""}
                              </li>
                            ))}
                          </ul>
                        )}
                      </div>
                    </div>
                  </>
                )}
              </div>
            )}

            {/* COMPARE GAME TAB */}
            {sideTab === "compare" && (
              <div
                className="card"
                style={{
                  padding: "16px",
                  display: "flex",
                  flexDirection: "column",
                  gap: "12px",
                }}
              >
                <h2 className="card-title" style={{ margin: 0 }}>
                  Compare Game Against Repertoire
                </h2>
                <p className="card-text" style={{ fontSize: "13px" }}>
                  Select any stored {activeColor} game to find the first
                  deviation and see whether you or your opponent left the book.
                </p>

                {loadingGames ? (
                  <p style={{ fontSize: "13px", color: "var(--text-muted)" }}>
                    Loading {activeColor} games…
                  </p>
                ) : games.length === 0 ? (
                  <p style={{ fontSize: "13px", color: "var(--text-muted)" }}>
                    No in-scope {activeColor} games found in your library yet.
                  </p>
                ) : (
                  <div
                    style={{
                      display: "flex",
                      flexWrap: "wrap",
                      gap: "8px",
                      alignItems: "center",
                    }}
                  >
                    <select
                      aria-label="Game to compare"
                      value={selectedGameId ?? ""}
                      onChange={(e) =>
                        setSelectedGameId(Number(e.target.value))
                      }
                      style={{ ...inputStyle, flex: 1, minWidth: "220px" }}
                    >
                      {games.map((g) => (
                        <option key={g.id} value={g.id}>
                          {buildGameLabel(g)}
                        </option>
                      ))}
                    </select>
                    <button
                      type="button"
                      className="btn btn-primary btn-compact"
                      onClick={() => void handleCompareGame()}
                      disabled={comparing || selectedGameId === null}
                    >
                      {comparing ? "Comparing…" : "Compare game"}
                    </button>
                  </div>
                )}

                {comparison && (
                  <div
                    role="status"
                    style={{
                      border: "1px solid var(--border-subtle)",
                      backgroundColor: "var(--bg-surface-elevated)",
                      borderRadius: "var(--radius-sm)",
                      padding: "12px",
                      display: "flex",
                      flexDirection: "column",
                      gap: "10px",
                    }}
                  >
                    <dl className="diag-list">
                      <dt>Matched plies</dt>
                      <dd>{comparison.matched_plies}</dd>
                      <dt>First deviation ply</dt>
                      <dd>
                        {comparison.first_deviation_ply !== null
                          ? `Ply ${comparison.first_deviation_ply}`
                          : "None (stayed in repertoire)"}
                      </dd>
                      <dt>Deviated by</dt>
                      <dd>{formatDeviationBy(comparison.deviated_by)}</dd>
                      <dt>Played move</dt>
                      <dd>{comparison.played_san ?? "—"}</dd>
                      <dt>Expected preferred</dt>
                      <dd>
                        {comparison.expected_preferred_moves.length > 0
                          ? comparison.expected_preferred_moves
                              .map((m) => m.san)
                              .join(", ")
                          : "—"}
                      </dd>
                      <dt>All repertoire moves</dt>
                      <dd>
                        {comparison.expected_all_moves.length > 0
                          ? comparison.expected_all_moves
                              .map((m) => m.san)
                              .join(", ")
                          : "—"}
                      </dd>
                    </dl>

                    <div className="btn-group">
                      {comparison.deviation_fen &&
                        comparison.deviation_position_key && (
                          <button
                            type="button"
                            className="btn btn-compact"
                            onClick={() => {
                              jumpToPosition(
                                comparison.deviation_fen as string,
                                comparison.deviation_position_key as string,
                                null,
                                `Dev p${comparison.first_deviation_ply ?? "?"}`,
                              );
                              setSideTab("editor");
                            }}
                          >
                            Inspect deviation on board
                          </button>
                        )}
                      <button
                        type="button"
                        className="btn btn-compact"
                        onClick={() =>
                          navigateToGame(
                            comparison.game_id,
                            comparison.first_deviation_ply,
                          )
                        }
                      >
                        Open Game #{comparison.game_id} in Review
                      </button>
                    </div>
                  </div>
                )}
              </div>
            )}
          </div>
        </section>
      )}
    </div>
  );
}
