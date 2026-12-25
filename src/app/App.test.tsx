// SPDX-License-Identifier: GPL-3.0-or-later

import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { App } from "./App";

describe("App", () => {
  it("renders Phase 0 scaffold heading", () => {
    render(<App />);
    expect(screen.getByRole("heading", { name: "CHESSLAB" })).toBeTruthy();
  });
});
