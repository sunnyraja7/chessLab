// SPDX-License-Identifier: GPL-3.0-or-later

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  type ChessSoundEvent,
  classifyMoveSound,
  DEFAULT_SOUND_SETTINGS,
  getAnimationDurationMs,
  getSoundSettings,
  playSound,
  prefersReducedMotion,
  SOUND_SETTINGS_STORAGE_KEY,
  setSoundMuted,
  setSoundSettings,
  setSoundVolume,
} from "./sounds";

interface MockGainNode {
  gain: {
    setValueAtTime: ReturnType<typeof vi.fn>;
    linearRampToValueAtTime: ReturnType<typeof vi.fn>;
    exponentialRampToValueAtTime: ReturnType<typeof vi.fn>;
  };
  connect: ReturnType<typeof vi.fn>;
}

interface MockOscillatorNode {
  type: OscillatorType;
  frequency: {
    setValueAtTime: ReturnType<typeof vi.fn>;
    exponentialRampToValueAtTime: ReturnType<typeof vi.fn>;
  };
  connect: ReturnType<typeof vi.fn>;
  start: ReturnType<typeof vi.fn>;
  stop: ReturnType<typeof vi.fn>;
}

interface MockAudioContextInstance {
  state: AudioContextState;
  currentTime: number;
  sampleRate: number;
  destination: object;
  oscillators: MockOscillatorNode[];
  gains: MockGainNode[];
  resume: ReturnType<typeof vi.fn>;
  createOscillator: ReturnType<typeof vi.fn>;
  createGain: ReturnType<typeof vi.fn>;
  createBuffer: ReturnType<typeof vi.fn>;
  createBufferSource: ReturnType<typeof vi.fn>;
  createBiquadFilter: ReturnType<typeof vi.fn>;
}

function createMockAudioContextClass(
  initialState: AudioContextState = "running",
) {
  const instances: MockAudioContextInstance[] = [];

  class MockAudioContext {
    state: AudioContextState = initialState;
    currentTime = 1.25;
    sampleRate = 44100;
    destination = {};
    oscillators: MockOscillatorNode[] = [];
    gains: MockGainNode[] = [];
    resume = vi.fn().mockResolvedValue(undefined);

    createOscillator = vi.fn((): MockOscillatorNode => {
      const node: MockOscillatorNode = {
        type: "sine",
        frequency: {
          setValueAtTime: vi.fn(),
          exponentialRampToValueAtTime: vi.fn(),
        },
        connect: vi.fn(),
        start: vi.fn(),
        stop: vi.fn(),
      };
      this.oscillators.push(node);
      return node;
    });

    createGain = vi.fn((): MockGainNode => {
      const node: MockGainNode = {
        gain: {
          setValueAtTime: vi.fn(),
          linearRampToValueAtTime: vi.fn(),
          exponentialRampToValueAtTime: vi.fn(),
        },
        connect: vi.fn(),
      };
      this.gains.push(node);
      return node;
    });

    createBuffer = vi.fn((_channels: number, length: number) => {
      const data = new Float32Array(length);
      return {
        getChannelData: () => data,
      };
    });

    createBufferSource = vi.fn(() => ({
      buffer: null,
      connect: vi.fn(),
      start: vi.fn(),
      stop: vi.fn(),
    }));

    createBiquadFilter = vi.fn(() => ({
      type: "bandpass",
      frequency: { setValueAtTime: vi.fn() },
      Q: { setValueAtTime: vi.fn() },
      connect: vi.fn(),
    }));

    constructor() {
      instances.push(this as unknown as MockAudioContextInstance);
    }
  }

  return { MockAudioContext, instances };
}

describe("sound settings persistence", () => {
  beforeEach(() => {
    window.localStorage.clear();
  });

  afterEach(() => {
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
  });

  it("returns default settings when storage is empty", () => {
    expect(getSoundSettings()).toEqual(DEFAULT_SOUND_SETTINGS);
    expect(getSoundSettings()).toEqual({ muted: false, volume: 0.6 });
  });

  it("persists and reloads settings via setSoundSettings", () => {
    const updated = setSoundSettings({ muted: true, volume: 0.35 });
    expect(updated).toEqual({ muted: true, volume: 0.35 });
    expect(getSoundSettings()).toEqual({ muted: true, volume: 0.35 });

    const stored = JSON.parse(
      window.localStorage.getItem(SOUND_SETTINGS_STORAGE_KEY) ?? "{}",
    );
    expect(stored).toEqual({ muted: true, volume: 0.35 });
  });

  it("updates muted and volume independently with helpers", () => {
    setSoundMuted(true);
    expect(getSoundSettings()).toEqual({ muted: true, volume: 0.6 });

    setSoundVolume(0.85);
    expect(getSoundSettings()).toEqual({ muted: true, volume: 0.85 });

    setSoundMuted(false);
    expect(getSoundSettings()).toEqual({ muted: false, volume: 0.85 });
  });

  it("clamps volume to [0, 1] and handles non-numeric/NaN values", () => {
    expect(setSoundVolume(-0.4).volume).toBe(0);
    expect(setSoundVolume(1.8).volume).toBe(1);
    expect(setSoundVolume(Number.POSITIVE_INFINITY).volume).toBe(1);
    expect(setSoundVolume(Number.NEGATIVE_INFINITY).volume).toBe(0);
    expect(setSoundVolume(Number.NaN).volume).toBe(
      DEFAULT_SOUND_SETTINGS.volume,
    );
  });

  it("falls back safely when stored JSON is corrupt or partial", () => {
    window.localStorage.setItem(SOUND_SETTINGS_STORAGE_KEY, "{not-json");
    expect(getSoundSettings()).toEqual(DEFAULT_SOUND_SETTINGS);

    window.localStorage.setItem(
      SOUND_SETTINGS_STORAGE_KEY,
      JSON.stringify({ muted: "yes", volume: 2.5 }),
    );
    expect(getSoundSettings()).toEqual({ muted: false, volume: 1 });
  });
});

describe("classifyMoveSound", () => {
  it("prioritizes game_end over all SAN markers", () => {
    expect(classifyMoveSound("e4", true)).toBe("game_end");
    expect(classifyMoveSound("Qh7#", true)).toBe("game_end");
    expect(classifyMoveSound("exd8=Q+", true)).toBe("game_end");
    expect(classifyMoveSound("O-O", true)).toBe("game_end");
  });

  it("detects promotion moves", () => {
    expect(classifyMoveSound("e8=Q")).toBe("promotion");
    expect(classifyMoveSound("exd8=N")).toBe("promotion");
    expect(classifyMoveSound("a1=R+")).toBe("promotion");
  });

  it("detects castling with letters or digits", () => {
    expect(classifyMoveSound("O-O")).toBe("castle");
    expect(classifyMoveSound("O-O-O")).toBe("castle");
    expect(classifyMoveSound("0-0")).toBe("castle");
    expect(classifyMoveSound("0-0-0")).toBe("castle");
  });

  it("detects check and checkmate markers when game is not flagged over", () => {
    expect(classifyMoveSound("Qh5+")).toBe("check");
    expect(classifyMoveSound("Bxf7+")).toBe("check");
    expect(classifyMoveSound("Qf7#")).toBe("check");
  });

  it("detects captures and plain moves", () => {
    expect(classifyMoveSound("Qxd5")).toBe("capture");
    expect(classifyMoveSound("exd5")).toBe("capture");
    expect(classifyMoveSound("e4")).toBe("move");
    expect(classifyMoveSound("Nf3")).toBe("move");
    expect(classifyMoveSound("  Rad1  ")).toBe("move");
  });
});

describe("playSound", () => {
  beforeEach(() => {
    window.localStorage.clear();
  });

  afterEach(() => {
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
  });

  it("synthesizes oscillators and gain nodes for every event type", () => {
    const { MockAudioContext, instances } = createMockAudioContextClass();
    vi.stubGlobal("AudioContext", MockAudioContext);

    const events: ChessSoundEvent[] = [
      "move",
      "capture",
      "castle",
      "check",
      "promotion",
      "game_end",
      "puzzle_correct",
      "puzzle_wrong",
    ];

    for (const event of events) {
      playSound(event);
    }

    expect(instances).toHaveLength(1);
    const ctx = instances[0];
    expect(ctx).toBeDefined();
    if (!ctx) {
      return;
    }

    expect(ctx.oscillators.length).toBeGreaterThanOrEqual(events.length);
    expect(ctx.gains.length).toBeGreaterThan(events.length);
    for (const osc of ctx.oscillators) {
      expect(osc.connect).toHaveBeenCalledTimes(1);
      expect(osc.start).toHaveBeenCalledTimes(1);
      expect(osc.stop).toHaveBeenCalledTimes(1);
    }
    // First gain node is the master gain for the first event at default volume 0.6.
    expect(ctx.gains[0]?.gain.setValueAtTime).toHaveBeenCalledWith(0.6, 1.25);
  });

  it("respects persisted mute and volume overrides", () => {
    const { MockAudioContext, instances } = createMockAudioContextClass();
    vi.stubGlobal("AudioContext", MockAudioContext);

    setSoundMuted(true);
    playSound("move");
    expect(instances).toHaveLength(0);

    // Override can explicitly unmute and clamp volume.
    playSound("move", { muted: false, volume: 1.5 });
    expect(instances).toHaveLength(1);
    expect(instances[0]?.gains[0]?.gain.setValueAtTime).toHaveBeenCalledWith(
      1,
      1.25,
    );

    const countAfterUnmuted = instances[0]?.oscillators.length ?? 0;
    playSound("move", { muted: false, volume: 0 });
    expect(instances[0]?.oscillators.length).toBe(countAfterUnmuted);
  });

  it("gracefully no-ops when AudioContext is absent", () => {
    vi.stubGlobal("AudioContext", undefined);
    vi.stubGlobal("webkitAudioContext", undefined);
    expect(() => playSound("move")).not.toThrow();
  });

  it("gracefully no-ops when AudioContext is suspended", () => {
    const { MockAudioContext, instances } =
      createMockAudioContextClass("suspended");
    vi.stubGlobal("AudioContext", MockAudioContext);

    expect(() => playSound("check")).not.toThrow();
    expect(instances).toHaveLength(1);
    expect(instances[0]?.resume).toHaveBeenCalledTimes(1);
    expect(instances[0]?.oscillators).toHaveLength(0);
    expect(instances[0]?.gains).toHaveLength(0);
  });

  it("gracefully no-ops when AudioContext constructor or nodes throw", () => {
    class ThrowingAudioContext {
      constructor() {
        throw new Error("Audio unavailable");
      }
    }
    vi.stubGlobal("AudioContext", ThrowingAudioContext);
    expect(() => playSound("capture")).not.toThrow();

    class ThrowingNodeAudioContext {
      state: AudioContextState = "running";
      currentTime = 0;
      destination = {};
      createGain() {
        throw new Error("Gain failed");
      }
    }
    vi.stubGlobal("AudioContext", ThrowingNodeAudioContext);
    expect(() => playSound("promotion")).not.toThrow();
  });
});

describe("reduced motion helpers", () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("returns false and keeps base duration when matchMedia is absent", () => {
    const original = window.matchMedia;
    Object.defineProperty(window, "matchMedia", {
      value: undefined,
      configurable: true,
      writable: true,
    });
    try {
      expect(prefersReducedMotion()).toBe(false);
      expect(getAnimationDurationMs()).toBe(200);
      expect(getAnimationDurationMs(350)).toBe(350);
    } finally {
      Object.defineProperty(window, "matchMedia", {
        value: original,
        configurable: true,
        writable: true,
      });
    }
  });

  it("returns true and 0ms duration when prefers-reduced-motion matches", () => {
    Object.defineProperty(window, "matchMedia", {
      value: vi.fn((query: string) => ({
        matches: query === "(prefers-reduced-motion: reduce)",
        media: query,
        onchange: null,
        addListener: vi.fn(),
        removeListener: vi.fn(),
        addEventListener: vi.fn(),
        removeEventListener: vi.fn(),
        dispatchEvent: vi.fn(),
      })),
      configurable: true,
      writable: true,
    });

    expect(prefersReducedMotion()).toBe(true);
    expect(getAnimationDurationMs()).toBe(0);
    expect(getAnimationDurationMs(250)).toBe(0);
  });

  it("returns baseMs when prefers-reduced-motion does not match", () => {
    Object.defineProperty(window, "matchMedia", {
      value: vi.fn((query: string) => ({
        matches: false,
        media: query,
        onchange: null,
        addListener: vi.fn(),
        removeListener: vi.fn(),
        addEventListener: vi.fn(),
        removeEventListener: vi.fn(),
        dispatchEvent: vi.fn(),
      })),
      configurable: true,
      writable: true,
    });

    expect(prefersReducedMotion()).toBe(false);
    expect(getAnimationDurationMs(180)).toBe(180);
    expect(getAnimationDurationMs(-10)).toBe(0);
  });
});
