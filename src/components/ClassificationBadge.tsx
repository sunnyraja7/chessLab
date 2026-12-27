// SPDX-License-Identifier: GPL-3.0-or-later

import type { CSSProperties, ReactNode } from "react";

export type MoveClassification =
  | "book"
  | "forced"
  | "brilliant"
  | "great"
  | "missed_win"
  | "best"
  | "excellent"
  | "good"
  | "inaccuracy"
  | "mistake"
  | "blunder";

export type ClassificationTag =
  | "missed_mate"
  | "allowed_mate"
  | "slower_mate"
  | "missed_opportunity"
  | "forced"
  | (string & {});

export interface ClassificationMeta {
  label: string;
  symbol: string;
  description: string;
  bgVar: string;
  borderVar: string;
  textVar: string;
}

/** Accessible metadata for all 11 ChessLab move classifications (icon + text, never color alone). */
export const CLASSIFICATION_META: Readonly<
  Record<MoveClassification, ClassificationMeta>
> = {
  book: {
    label: "Book",
    symbol: "Bk",
    description: "Known opening theory move",
    bgVar: "rgba(138, 154, 176, 0.16)",
    borderVar: "rgba(138, 154, 176, 0.48)",
    textVar: "var(--text-primary, #e8eef4)",
  },
  forced: {
    label: "Forced",
    symbol: "→",
    description: "Only legal move",
    bgVar: "rgba(138, 154, 176, 0.16)",
    borderVar: "rgba(138, 154, 176, 0.48)",
    textVar: "var(--text-secondary, #a4b3c4)",
  },
  brilliant: {
    label: "Brilliant",
    symbol: "!!",
    description: "Verified sacrifice maintaining a strong position",
    bgVar: "rgba(28, 185, 178, 0.18)",
    borderVar: "rgba(28, 185, 178, 0.56)",
    textVar: "var(--text-primary, #e8eef4)",
  },
  great: {
    label: "Great",
    symbol: "!",
    description: "Strong unique move keeping the position intact",
    bgVar: "rgba(90, 169, 230, 0.18)",
    borderVar: "rgba(90, 169, 230, 0.56)",
    textVar: "var(--status-info, #5aa9e6)",
  },
  missed_win: {
    label: "Missed win",
    symbol: "×",
    description: "Missed a winning advantage or forced mate",
    bgVar: "rgba(230, 126, 34, 0.18)",
    borderVar: "rgba(230, 126, 34, 0.55)",
    textVar: "var(--status-warn, #e6a93c)",
  },
  best: {
    label: "Best",
    symbol: "★",
    description: "Matches the engine top move",
    bgVar: "var(--accent-soft, rgba(56, 189, 142, 0.14))",
    borderVar: "var(--accent-border, rgba(56, 189, 142, 0.42))",
    textVar: "var(--accent, #38bd8e)",
  },
  excellent: {
    label: "Excellent",
    symbol: "✓",
    description: "Nearly equal to the best move",
    bgVar: "rgba(56, 189, 142, 0.12)",
    borderVar: "rgba(56, 189, 142, 0.36)",
    textVar: "var(--status-ok, #38bd8e)",
  },
  good: {
    label: "Good",
    symbol: "○",
    description: "Solid move with minor loss",
    bgVar: "rgba(120, 175, 130, 0.14)",
    borderVar: "rgba(120, 175, 130, 0.42)",
    textVar: "var(--text-primary, #e8eef4)",
  },
  inaccuracy: {
    label: "Inaccuracy",
    symbol: "?!",
    description: "Noticeable drop in winning chances",
    bgVar: "var(--status-warn-soft, rgba(230, 169, 60, 0.13))",
    borderVar: "var(--status-warn-border, rgba(230, 169, 60, 0.4))",
    textVar: "var(--status-warn, #e6a93c)",
  },
  mistake: {
    label: "Mistake",
    symbol: "?",
    description: "Significant loss in winning chances",
    bgVar: "rgba(235, 122, 68, 0.16)",
    borderVar: "rgba(235, 122, 68, 0.5)",
    textVar: "var(--status-warn, #e6a93c)",
  },
  blunder: {
    label: "Blunder",
    symbol: "??",
    description: "Severe loss in winning chances",
    bgVar: "var(--status-error-soft, rgba(232, 104, 104, 0.13))",
    borderVar: "var(--status-error-border, rgba(232, 104, 104, 0.42))",
    textVar: "var(--status-error, #e86868)",
  },
};

export const TAG_LABELS: Readonly<Record<string, string>> = {
  missed_mate: "Missed mate",
  allowed_mate: "Allowed mate",
  slower_mate: "Slower mate",
  missed_opportunity: "Missed opportunity",
  forced: "Forced",
};

function formatTagLabel(tag: string): string {
  const known = TAG_LABELS[tag];
  if (known) {
    return known;
  }
  const cleaned = tag.replace(/_/g, " ").trim();
  if (!cleaned) {
    return tag;
  }
  return cleaned.charAt(0).toUpperCase() + cleaned.slice(1);
}

function renderClassificationIcon(
  classification: MoveClassification,
): ReactNode {
  switch (classification) {
    case "book":
      return (
        <svg
          width="12"
          height="12"
          viewBox="0 0 16 16"
          fill="none"
          aria-hidden="true"
        >
          <path
            d="M2 3.2C4.2 2.4 6.2 2.6 8 3.8C9.8 2.6 11.8 2.4 14 3.2V13C11.8 12.2 9.8 12.4 8 13.6C6.2 12.4 4.2 12.2 2 13V3.2Z"
            stroke="currentColor"
            strokeWidth="1.5"
            strokeLinejoin="round"
          />
          <path d="M8 3.8V13.6" stroke="currentColor" strokeWidth="1.3" />
        </svg>
      );
    case "forced":
      return (
        <svg
          width="12"
          height="12"
          viewBox="0 0 16 16"
          fill="none"
          aria-hidden="true"
        >
          <path
            d="M2.5 8H12.5M9 4.5L12.5 8L9 11.5"
            stroke="currentColor"
            strokeWidth="1.7"
            strokeLinecap="round"
            strokeLinejoin="round"
          />
        </svg>
      );
    case "best":
      return (
        <svg
          width="12"
          height="12"
          viewBox="0 0 16 16"
          fill="currentColor"
          aria-hidden="true"
        >
          <path d="M8 1.5L9.95 5.45L14.3 6.08L11.15 9.15L11.89 13.5L8 11.45L4.11 13.5L4.85 9.15L1.7 6.08L6.05 5.45L8 1.5Z" />
        </svg>
      );
    case "excellent":
      return (
        <svg
          width="12"
          height="12"
          viewBox="0 0 16 16"
          fill="none"
          aria-hidden="true"
        >
          <path
            d="M3 8.5L6.5 12L13 4.5"
            stroke="currentColor"
            strokeWidth="1.8"
            strokeLinecap="round"
            strokeLinejoin="round"
          />
        </svg>
      );
    case "good":
      return (
        <svg
          width="12"
          height="12"
          viewBox="0 0 16 16"
          fill="none"
          aria-hidden="true"
        >
          <circle
            cx="8"
            cy="8"
            r="4.75"
            stroke="currentColor"
            strokeWidth="1.7"
          />
        </svg>
      );
    case "missed_win":
      return (
        <svg
          width="12"
          height="12"
          viewBox="0 0 16 16"
          fill="none"
          aria-hidden="true"
        >
          <path
            d="M4 4L12 12M12 4L4 12"
            stroke="currentColor"
            strokeWidth="1.8"
            strokeLinecap="round"
          />
        </svg>
      );
    default:
      return (
        <span
          aria-hidden="true"
          style={{
            fontFamily: "var(--font-mono, monospace)",
            fontWeight: 800,
            letterSpacing: "-0.04em",
            lineHeight: 1,
          }}
        >
          {CLASSIFICATION_META[classification].symbol}
        </span>
      );
  }
}

export interface ClassificationBadgeProps {
  classification: MoveClassification;
  tags?: readonly ClassificationTag[];
  size?: "sm" | "md";
  showTags?: boolean;
  className?: string;
}

/**
 * Accessible ChessLab move classification badge.
 * Always displays both a distinct icon/symbol and readable text label (never colour alone).
 */
export function ClassificationBadge({
  classification,
  tags = [],
  size = "md",
  showTags = true,
  className,
}: ClassificationBadgeProps) {
  const meta = CLASSIFICATION_META[classification];
  const isSmall = size === "sm";
  const uniqueTags = showTags ? Array.from(new Set(tags)) : [];

  const badgeStyle: CSSProperties = {
    display: "inline-flex",
    alignItems: "center",
    gap: isSmall ? "4px" : "6px",
    padding: isSmall ? "1px 6px" : "2px 8px",
    borderRadius: "999px",
    border: `1px solid ${meta.borderVar}`,
    backgroundColor: meta.bgVar,
    color: meta.textVar,
    fontSize: isSmall ? "11px" : "12px",
    fontWeight: 600,
    lineHeight: 1.35,
    whiteSpace: "nowrap",
  };

  const iconWrapStyle: CSSProperties = {
    display: "inline-flex",
    alignItems: "center",
    justifyContent: "center",
    minWidth: isSmall ? "14px" : "16px",
    fontSize: isSmall ? "10px" : "11px",
  };

  const tagStyle: CSSProperties = {
    display: "inline-flex",
    alignItems: "center",
    padding: isSmall ? "1px 5px" : "2px 6px",
    borderRadius: "4px",
    border: "1px solid var(--border-strong, #344456)",
    backgroundColor: "var(--bg-surface-elevated, #1f2a36)",
    color: "var(--text-secondary, #a4b3c4)",
    fontSize: isSmall ? "10px" : "11px",
    fontWeight: 600,
    lineHeight: 1.3,
    whiteSpace: "nowrap",
  };

  return (
    <span
      className={className}
      data-classification={classification}
      style={{
        display: "inline-flex",
        flexWrap: "wrap",
        alignItems: "center",
        gap: "4px",
      }}
    >
      <span style={badgeStyle} title={meta.description}>
        <span
          style={iconWrapStyle}
          data-testid={`class-icon-${classification}`}
        >
          {renderClassificationIcon(classification)}
        </span>
        <span>{meta.label}</span>
      </span>
      {uniqueTags.map((tag) => (
        <span key={tag} style={tagStyle} data-tag={tag}>
          {formatTagLabel(tag)}
        </span>
      ))}
    </span>
  );
}
