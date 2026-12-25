// SPDX-License-Identifier: GPL-3.0-or-later

import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ShortcutProvider, useShortcut, useShortcuts } from "./shortcuts";

afterEach(() => {
  cleanup();
});

function OptionalEscape({
  enabled,
  consume,
}: {
  enabled: boolean;
  consume: boolean;
}) {
  useShortcut("escape", () => consume, enabled);
  return null;
}

function ShortcutHarness({ onAction }: { onAction: (action: string) => void }) {
  useShortcuts({
    prevMove: () => onAction("prevMove"),
    nextMove: () => onAction("nextMove"),
    firstMove: () => onAction("firstMove"),
    lastMove: () => onAction("lastMove"),
    flipBoard: () => onAction("flipBoard"),
    toggleEngine: () => onAction("toggleEngine"),
    escape: () => onAction("escape"),
    paste: () => onAction("paste"),
  });

  return (
    <div>
      <input aria-label="Text input" />
      <textarea aria-label="Notes area" />
      <select aria-label="Filter select">
        <option value="all">All</option>
      </select>
      <div
        data-testid="editable-box"
        contentEditable
        suppressContentEditableWarning
      >
        <span data-testid="editable-child">nested text</span>
      </div>
      <div
        data-testid="non-editable-box"
        contentEditable={false}
        suppressContentEditableWarning
      >
        <span data-testid="non-editable-child">read only</span>
      </div>
    </div>
  );
}

describe("ShortcutProvider", () => {
  it("handles Part 9 keyboard shortcuts and ignores modified f/e/arrow combos", () => {
    const onAction = vi.fn();
    render(
      <ShortcutProvider>
        <ShortcutHarness onAction={onAction} />
      </ShortcutProvider>,
    );

    fireEvent.keyDown(window, { key: "ArrowLeft" });
    fireEvent.keyDown(window, { key: "ArrowRight" });
    fireEvent.keyDown(window, { key: "Home" });
    fireEvent.keyDown(window, { key: "End" });
    fireEvent.keyDown(window, { key: "f" });
    fireEvent.keyDown(window, { key: "F" });
    fireEvent.keyDown(window, { key: "e" });
    fireEvent.keyDown(window, { key: "E" });
    fireEvent.keyDown(window, { key: "Escape" });
    fireEvent.keyDown(window, { key: "v", ctrlKey: true });
    fireEvent.keyDown(window, { key: "V", metaKey: true });

    expect(onAction.mock.calls.map((c) => c[0])).toEqual([
      "prevMove",
      "nextMove",
      "firstMove",
      "lastMove",
      "flipBoard",
      "flipBoard",
      "toggleEngine",
      "toggleEngine",
      "escape",
      "paste",
      "paste",
    ]);

    onAction.mockClear();
    fireEvent.keyDown(window, { key: "f", ctrlKey: true });
    fireEvent.keyDown(window, { key: "e", altKey: true });
    fireEvent.keyDown(window, { key: "e", metaKey: true });
    fireEvent.keyDown(window, { key: "ArrowLeft", altKey: true });
    expect(onAction).not.toHaveBeenCalled();
  });

  it("suppresses non-Escape shortcuts including Ctrl+V inside editable elements", () => {
    const onAction = vi.fn();
    render(
      <ShortcutProvider>
        <ShortcutHarness onAction={onAction} />
      </ShortcutProvider>,
    );

    const targets = [
      screen.getByLabelText("Text input"),
      screen.getByLabelText("Notes area"),
      screen.getByLabelText("Filter select"),
      screen.getByTestId("editable-box"),
    ];

    for (const el of targets) {
      fireEvent.keyDown(el, { key: "ArrowLeft" });
      fireEvent.keyDown(el, { key: "f" });
      fireEvent.keyDown(el, { key: "e" });
      fireEvent.keyDown(el, { key: "v", ctrlKey: true });
    }
    expect(onAction).not.toHaveBeenCalled();

    fireEvent.keyDown(targets[0] as HTMLElement, { key: "Escape" });
    expect(onAction).toHaveBeenCalledTimes(1);
    expect(onAction).toHaveBeenCalledWith("escape");
  });

  it("ignores IME composition, nested contentEditable children, Shift nav keys, and Ctrl+Shift+V", () => {
    const onAction = vi.fn();
    render(
      <ShortcutProvider>
        <ShortcutHarness onAction={onAction} />
      </ShortcutProvider>,
    );

    fireEvent.keyDown(window, { key: "f", isComposing: true });
    fireEvent.keyDown(window, { key: "e", isComposing: true });
    fireEvent.keyDown(window, { key: "Escape", isComposing: true });
    fireEvent.keyDown(window, { key: "ArrowLeft", shiftKey: true });
    fireEvent.keyDown(window, { key: "ArrowRight", shiftKey: true });
    fireEvent.keyDown(window, { key: "Home", shiftKey: true });
    fireEvent.keyDown(window, { key: "End", shiftKey: true });
    fireEvent.keyDown(window, { key: "v", ctrlKey: true, shiftKey: true });

    const nestedEditable = screen.getByTestId("editable-child");
    fireEvent.keyDown(nestedEditable, { key: "f" });
    fireEvent.keyDown(nestedEditable, { key: "v", ctrlKey: true });
    expect(onAction).not.toHaveBeenCalled();

    // Descendant inside contentEditable="false" should still receive shortcuts.
    fireEvent.keyDown(screen.getByTestId("non-editable-child"), { key: "f" });
    expect(onAction).toHaveBeenCalledTimes(1);
    expect(onAction).toHaveBeenCalledWith("flipBoard");
  });

  it("skips preventDefault when useShortcut is disabled or handler returns false", () => {
    const { rerender } = render(
      <ShortcutProvider>
        <OptionalEscape enabled={false} consume />
      </ShortcutProvider>,
    );

    const disabledEvt = new KeyboardEvent("keydown", {
      key: "Escape",
      cancelable: true,
    });
    window.dispatchEvent(disabledEvt);
    expect(disabledEvt.defaultPrevented).toBe(false);

    rerender(
      <ShortcutProvider>
        <OptionalEscape enabled consume={false} />
      </ShortcutProvider>,
    );
    const declinedEvt = new KeyboardEvent("keydown", {
      key: "Escape",
      cancelable: true,
    });
    window.dispatchEvent(declinedEvt);
    expect(declinedEvt.defaultPrevented).toBe(false);

    rerender(
      <ShortcutProvider>
        <OptionalEscape enabled consume />
      </ShortcutProvider>,
    );
    const consumedEvt = new KeyboardEvent("keydown", {
      key: "Escape",
      cancelable: true,
    });
    window.dispatchEvent(consumedEvt);
    expect(consumedEvt.defaultPrevented).toBe(true);
  });
});
