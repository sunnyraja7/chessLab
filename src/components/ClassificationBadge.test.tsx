// SPDX-License-Identifier: GPL-3.0-or-later

import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import {
  CLASSIFICATION_META,
  ClassificationBadge,
  type MoveClassification,
} from "./ClassificationBadge";

const ALL_CLASSES: readonly MoveClassification[] = [
  "book",
  "forced",
  "brilliant",
  "great",
  "missed_win",
  "best",
  "excellent",
  "good",
  "inaccuracy",
  "mistake",
  "blunder",
];

afterEach(() => {
  cleanup();
});

describe("ClassificationBadge", () => {
  it("renders both an icon element and readable text for all 11 classifications", () => {
    for (const cls of ALL_CLASSES) {
      const { unmount } = render(<ClassificationBadge classification={cls} />);
      const icon = screen.getByTestId(`class-icon-${cls}`);
      expect(icon).toBeTruthy();
      expect(
        icon.querySelector("svg") !== null ||
          (icon.textContent?.trim().length ?? 0) > 0,
      ).toBe(true);
      expect(screen.getByText(CLASSIFICATION_META[cls].label)).toBeTruthy();
      unmount();
    }
  });

  it("renders optional tags and deduplicates repeats", () => {
    render(
      <ClassificationBadge
        classification="missed_win"
        tags={[
          "missed_mate",
          "allowed_mate",
          "slower_mate",
          "missed_opportunity",
          "forced",
          "missed_mate",
        ]}
      />,
    );

    expect(screen.getByText("Missed win")).toBeTruthy();
    expect(screen.getAllByText("Missed mate").length).toBe(1);
    expect(screen.getByText("Allowed mate")).toBeTruthy();
    expect(screen.getByText("Slower mate")).toBeTruthy();
    expect(screen.getByText("Missed opportunity")).toBeTruthy();
    expect(screen.getByText("Forced")).toBeTruthy();
  });

  it("hides tags when showTags is false and handles small size", () => {
    render(
      <ClassificationBadge
        classification="blunder"
        size="sm"
        showTags={false}
        tags={["allowed_mate"]}
      />,
    );

    expect(screen.getByText("Blunder")).toBeTruthy();
    expect(screen.queryByText("Allowed mate")).toBeNull();
  });
});
