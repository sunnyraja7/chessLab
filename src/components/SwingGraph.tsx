// SPDX-License-Identifier: GPL-3.0-or-later

import { useId, useMemo } from "react";
import {
  Area,
  AreaChart,
  CartesianGrid,
  type MouseHandlerDataParam,
  ReferenceDot,
  ReferenceLine,
  ResponsiveContainer,
  Tooltip,
  type TooltipContentProps,
  XAxis,
  YAxis,
} from "recharts";
import { formatEval } from "../features/board/EvalBar";
import {
  CLASSIFICATION_META,
  type MoveClassification,
} from "./ClassificationBadge";

export interface SwingPoint {
  ply: number;
  /** Optional SAN move leading to this ply (ply 0 may omit it). */
  san?: string;
  /** White-perspective winning chance in `[0, 100]`, or `null` for unanalysed gaps. */
  whiteWinChance: number | null;
  /** Optional White-perspective centipawn evaluation for tooltip display. */
  cpWhite?: number | null;
  /** Optional White-perspective mate distance for tooltip display. */
  mateWhite?: number | null;
  classification?: MoveClassification | null;
  /** True when swing >= 0.20 or eval crosses losing/equal/winning boundaries. */
  isCritical?: boolean;
}

export interface SwingGraphProps {
  points: readonly SwingPoint[];
  /** Currently selected ply on the board. */
  currentPly?: number | null;
  /** Fired when a user clicks a ply point or marker to jump the board there. */
  onSelectPly?: (ply: number) => void;
  /** Chart height in pixels. Defaults to `210`. */
  height?: number;
  /** Optional empty state message when no analysed points exist. */
  emptyMessage?: string;
  className?: string;
}

export function formatPlyLabel(ply: number, san?: string): string {
  if (ply <= 0) {
    return "Start";
  }
  const moveNo = Math.ceil(ply / 2);
  const sep = ply % 2 === 1 ? "." : "...";
  return san ? `${moveNo}${sep} ${san}` : `${moveNo}${sep}`;
}

export function countUnanalysedPlies(points: readonly SwingPoint[]): number {
  return points.filter((p) => p.whiteWinChance === null).length;
}

interface MarkerStyle {
  fill: string;
  label: string;
  symbol: string;
  radius: number;
}

function getMarkerStyle(point: SwingPoint): MarkerStyle | null {
  if (point.whiteWinChance === null) {
    return null;
  }
  if (point.classification === "blunder") {
    return {
      fill: "var(--status-error, #e86868)",
      label: "Blunder",
      symbol: "??",
      radius: 5,
    };
  }
  if (point.classification === "mistake") {
    return {
      fill: "#eb7a44",
      label: "Mistake",
      symbol: "?",
      radius: 4.5,
    };
  }
  if (point.classification === "missed_win") {
    return {
      fill: "var(--status-warn, #e6a93c)",
      label: "Missed win",
      symbol: "×",
      radius: 4.5,
    };
  }
  if (point.isCritical) {
    return {
      fill: "var(--status-info, #5aa9e6)",
      label: "Critical moment",
      symbol: "◆",
      radius: 4,
    };
  }
  return null;
}

function SwingTooltip({ active, payload }: TooltipContentProps) {
  if (!active || !payload || payload.length === 0) {
    return null;
  }
  const first = payload[0];
  const point = first?.payload as SwingPoint | undefined;
  if (!point) {
    return null;
  }
  const evalText =
    point.whiteWinChance === null
      ? "Unanalysed"
      : formatEval({ cpWhite: point.cpWhite, mateWhite: point.mateWhite });
  const classMeta = point.classification
    ? CLASSIFICATION_META[point.classification]
    : null;

  return (
    <div
      style={{
        padding: "8px 10px",
        borderRadius: "6px",
        border: "1px solid var(--border-strong, #344456)",
        backgroundColor: "var(--bg-surface-elevated, #1f2a36)",
        color: "var(--text-primary, #e8eef4)",
        fontSize: "12px",
        lineHeight: 1.45,
        boxShadow: "0 6px 18px rgba(0, 0, 0, 0.35)",
      }}
    >
      <div style={{ fontWeight: 700 }}>
        {formatPlyLabel(point.ply, point.san)}
      </div>
      <div className="mono">
        Eval: {evalText}
        {point.whiteWinChance !== null
          ? ` (${point.whiteWinChance.toFixed(1)}% White)`
          : ""}
      </div>
      {classMeta && (
        <div>
          {classMeta.symbol} {classMeta.label}
        </div>
      )}
      {point.isCritical && (
        <div style={{ color: "var(--status-info, #5aa9e6)", fontWeight: 600 }}>
          Critical moment
        </div>
      )}
    </div>
  );
}

/**
 * Game swing graph (SPEC Part 3.8 F4).
 * Plots White-perspective winning chance (0–100) by ply with `connectNulls={false}`
 * so partial analysis leaves honest gaps instead of interpolating missing plies.
 */
export function SwingGraph({
  points,
  currentPly = null,
  onSelectPly,
  height = 210,
  emptyMessage = "No analysis data yet. Analyse this game to see the winning-chance swing graph.",
  className,
}: SwingGraphProps) {
  const gradientId = useId();
  const chartData = useMemo(() => [...points], [points]);
  const analysedCount = useMemo(
    () => chartData.filter((p) => p.whiteWinChance !== null).length,
    [chartData],
  );
  const gapCount = chartData.length - analysedCount;

  const markers = useMemo(
    () =>
      chartData
        .map((point) => ({ point, marker: getMarkerStyle(point) }))
        .filter(
          (entry): entry is { point: SwingPoint; marker: MarkerStyle } =>
            entry.marker !== null,
        ),
    [chartData],
  );

  const handleChartClick = (nextState: MouseHandlerDataParam) => {
    if (!onSelectPly) {
      return;
    }
    const rawIdx = nextState.activeTooltipIndex;
    const idx = typeof rawIdx === "number" ? rawIdx : Number(rawIdx);
    if (Number.isInteger(idx) && idx >= 0 && idx < chartData.length) {
      const target = chartData[idx];
      if (target) {
        onSelectPly(target.ply);
      }
    }
  };

  if (chartData.length === 0 || analysedCount === 0) {
    return (
      <section
        className={className}
        aria-label="Game swing graph"
        data-testid="swing-graph-empty"
        style={{
          padding: "20px",
          borderRadius: "var(--radius-md, 10px)",
          border: "1px dashed var(--border-strong, #344456)",
          backgroundColor: "var(--bg-surface, #18212b)",
          color: "var(--text-secondary, #a4b3c4)",
          textAlign: "center",
          fontSize: "13px",
        }}
      >
        <strong
          style={{
            display: "block",
            color: "var(--text-primary, #e8eef4)",
            marginBottom: "4px",
          }}
        >
          Game swing graph
        </strong>
        <span>{emptyMessage}</span>
      </section>
    );
  }

  return (
    <section
      className={className}
      aria-label="Game swing graph"
      data-testid="swing-graph"
      data-gap-count={gapCount}
      style={{
        display: "flex",
        flexDirection: "column",
        gap: "8px",
        padding: "12px 14px",
        borderRadius: "var(--radius-md, 10px)",
        border: "1px solid var(--border-subtle, #25313e)",
        backgroundColor: "var(--bg-surface, #18212b)",
      }}
    >
      <div
        style={{
          display: "flex",
          flexWrap: "wrap",
          alignItems: "center",
          justifyContent: "space-between",
          gap: "8px",
          fontSize: "12px",
        }}
      >
        <strong style={{ color: "var(--text-primary, #e8eef4)" }}>
          Winning chance (White perspective)
        </strong>
        <div
          style={{
            display: "flex",
            flexWrap: "wrap",
            gap: "10px",
            color: "var(--text-muted, #8a9ab0)",
            fontSize: "11px",
          }}
        >
          <span>?? Blunder</span>
          <span>? Mistake</span>
          <span>× Missed win</span>
          <span>◆ Critical</span>
          {gapCount > 0 && (
            <span
              data-testid="swing-graph-partial-badge"
              style={{
                padding: "1px 6px",
                borderRadius: "4px",
                border:
                  "1px solid var(--status-warn-border, rgba(230, 169, 60, 0.4))",
                backgroundColor:
                  "var(--status-warn-soft, rgba(230, 169, 60, 0.13))",
                color: "var(--status-warn, #e6a93c)",
                fontWeight: 600,
              }}
            >
              Partial ({gapCount} unanalysed {gapCount === 1 ? "gap" : "gaps"})
            </span>
          )}
        </div>
      </div>

      <div style={{ width: "100%", height }}>
        <ResponsiveContainer
          width="100%"
          height="100%"
          minWidth={0}
          initialDimension={{ width: 480, height }}
        >
          <AreaChart
            data={chartData}
            margin={{ top: 10, right: 12, left: -12, bottom: 4 }}
            onClick={handleChartClick}
          >
            <defs>
              <linearGradient id={gradientId} x1="0" y1="0" x2="0" y2="1">
                <stop
                  offset="0%"
                  stopColor="var(--accent, #38bd8e)"
                  stopOpacity={0.34}
                />
                <stop
                  offset="100%"
                  stopColor="var(--accent, #38bd8e)"
                  stopOpacity={0.05}
                />
              </linearGradient>
            </defs>
            <CartesianGrid
              stroke="var(--border-subtle, #25313e)"
              strokeDasharray="3 3"
              vertical={false}
            />
            <XAxis
              dataKey="ply"
              tick={{ fill: "var(--text-muted, #8a9ab0)", fontSize: 11 }}
              tickFormatter={(value: number) =>
                value === 0 ? "0" : String(Math.ceil(value / 2))
              }
              stroke="var(--border-strong, #344456)"
            />
            <YAxis
              domain={[0, 100]}
              ticks={[0, 35, 50, 65, 100]}
              tick={{ fill: "var(--text-muted, #8a9ab0)", fontSize: 11 }}
              tickFormatter={(value: number) => `${value}%`}
              stroke="var(--border-strong, #344456)"
            />
            <Tooltip content={SwingTooltip} />
            <ReferenceLine
              y={50}
              stroke="var(--text-muted, #8a9ab0)"
              strokeDasharray="4 4"
            />
            <ReferenceLine
              y={65}
              stroke="var(--border-strong, #344456)"
              strokeDasharray="2 4"
            />
            <ReferenceLine
              y={35}
              stroke="var(--border-strong, #344456)"
              strokeDasharray="2 4"
            />
            {currentPly !== null && currentPly !== undefined && (
              <ReferenceLine
                x={currentPly}
                stroke="var(--accent, #38bd8e)"
                strokeWidth={2}
              />
            )}
            <Area
              type="monotone"
              dataKey="whiteWinChance"
              stroke="var(--accent, #38bd8e)"
              strokeWidth={2}
              fill={`url(#${gradientId})`}
              connectNulls={false}
              isAnimationActive={false}
              activeDot={{ r: 5 }}
            />
            {markers.map(({ point, marker }) => (
              <ReferenceDot
                key={`marker-${point.ply}`}
                x={point.ply}
                y={point.whiteWinChance as number}
                r={marker.radius}
                fill={marker.fill}
                stroke="var(--bg-surface, #18212b)"
                strokeWidth={1.5}
                onClick={onSelectPly ? () => onSelectPly(point.ply) : undefined}
              />
            ))}
          </AreaChart>
        </ResponsiveContainer>
      </div>
    </section>
  );
}
