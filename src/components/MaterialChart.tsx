// SPDX-License-Identifier: GPL-3.0-or-later

import { useId, useMemo } from "react";
import {
  Area,
  AreaChart,
  CartesianGrid,
  type MouseHandlerDataParam,
  ReferenceLine,
  ResponsiveContainer,
  Tooltip,
  type TooltipContentProps,
  XAxis,
  YAxis,
} from "recharts";
import { formatPlyLabel } from "./SwingGraph";

export interface MaterialPoint {
  ply: number;
  san?: string;
  /** Material balance (own − opponent, or White − Black when perspective="white"). Null shows a gap. */
  balance: number | null;
  whiteMaterial?: number | null;
  blackMaterial?: number | null;
}

export interface MaterialChartProps {
  points: readonly MaterialPoint[];
  /** Currently selected ply on the board. */
  currentPly?: number | null;
  /** Perspective label (`owner` matches SPEC Part 11; `white` for game-neutral display). */
  perspective?: "owner" | "white";
  /** Fired when a user clicks a ply point to jump the board there. */
  onSelectPly?: (ply: number) => void;
  /** Chart height in pixels. Defaults to `180`. */
  height?: number;
  emptyMessage?: string;
  className?: string;
}

function formatMaterialBalance(value: number | null): string {
  if (value === null || !Number.isFinite(value)) {
    return "—";
  }
  if (value > 0) {
    return `+${value}`;
  }
  return String(value);
}

function MaterialTooltip({ active, payload }: TooltipContentProps) {
  if (!active || !payload || payload.length === 0) {
    return null;
  }
  const first = payload[0];
  const point = first?.payload as MaterialPoint | undefined;
  if (!point) {
    return null;
  }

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
        Balance: {formatMaterialBalance(point.balance)}
      </div>
      {point.whiteMaterial !== null &&
        point.whiteMaterial !== undefined &&
        point.blackMaterial !== null &&
        point.blackMaterial !== undefined && (
          <div style={{ color: "var(--text-secondary, #a4b3c4)" }}>
            White {point.whiteMaterial} · Black {point.blackMaterial}
          </div>
        )}
    </div>
  );
}

/**
 * Material balance chart (SPEC Part 3.9 I & Part 11).
 * Uses P=1, N=3, B=3, R=5, Q=9 balance with `connectNulls={false}` so missing values leave gaps.
 */
export function MaterialChart({
  points,
  currentPly = null,
  perspective = "white",
  onSelectPly,
  height = 180,
  emptyMessage = "No material data available for this game yet.",
  className,
}: MaterialChartProps) {
  const gradientId = useId();
  const chartData = useMemo(() => [...points], [points]);
  const validValues = useMemo(
    () =>
      chartData
        .map((p) => p.balance)
        .filter((v): v is number => v !== null && Number.isFinite(v)),
    [chartData],
  );
  const gapCount = chartData.length - validValues.length;

  const yDomain = useMemo<[number, number]>(() => {
    if (validValues.length === 0) {
      return [-5, 5];
    }
    const maxAbs = Math.max(3, ...validValues.map((v) => Math.abs(v)));
    const padded = Math.ceil(maxAbs + 1);
    return [-padded, padded];
  }, [validValues]);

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

  if (chartData.length === 0 || validValues.length === 0) {
    return (
      <section
        className={className}
        aria-label="Material balance chart"
        data-testid="material-chart-empty"
        style={{
          padding: "18px",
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
          Material balance chart
        </strong>
        <span>{emptyMessage}</span>
      </section>
    );
  }

  return (
    <section
      className={className}
      aria-label="Material balance chart"
      data-testid="material-chart"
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
          Material balance (
          {perspective === "owner" ? "own − opponent" : "White − Black"})
        </strong>
        <span style={{ fontSize: "11px", color: "var(--text-muted, #8a9ab0)" }}>
          P1 · N3 · B3 · R5 · Q9
        </span>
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
                  stopColor="var(--status-info, #5aa9e6)"
                  stopOpacity={0.32}
                />
                <stop
                  offset="100%"
                  stopColor="var(--status-info, #5aa9e6)"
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
              domain={yDomain}
              allowDecimals={false}
              tick={{ fill: "var(--text-muted, #8a9ab0)", fontSize: 11 }}
              tickFormatter={(value: number) =>
                value > 0 ? `+${value}` : String(value)
              }
              stroke="var(--border-strong, #344456)"
            />
            <Tooltip content={MaterialTooltip} />
            <ReferenceLine
              y={0}
              stroke="var(--text-muted, #8a9ab0)"
              strokeDasharray="4 4"
            />
            {currentPly !== null && currentPly !== undefined && (
              <ReferenceLine
                x={currentPly}
                stroke="var(--accent, #38bd8e)"
                strokeWidth={2}
              />
            )}
            <Area
              type="stepAfter"
              dataKey="balance"
              stroke="var(--status-info, #5aa9e6)"
              strokeWidth={2}
              fill={`url(#${gradientId})`}
              connectNulls={false}
              isAnimationActive={false}
              activeDot={{ r: 5 }}
            />
          </AreaChart>
        </ResponsiveContainer>
      </div>
    </section>
  );
}
