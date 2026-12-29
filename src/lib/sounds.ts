// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Pure, zero-dependency, 100% offline Web Audio synthesizer for CHESSLAB.
 *
 * Every sound is generated procedurally using standard browser Web Audio API
 * oscillators and short filtered noise bursts — no external audio files,
 * no network access, and no third-party sound assets.
 */

export type ChessSoundEvent =
  | "move"
  | "capture"
  | "castle"
  | "check"
  | "promotion"
  | "game_end"
  | "puzzle_correct"
  | "puzzle_wrong";

export interface SoundSettings {
  muted: boolean;
  /** Linear gain multiplier in the inclusive range [0, 1]. */
  volume: number;
}

export interface PlaySoundOverride {
  muted?: boolean;
  volume?: number;
}

export const SOUND_SETTINGS_STORAGE_KEY = "chesslab:soundSettings";

export const DEFAULT_SOUND_SETTINGS: SoundSettings = {
  muted: false,
  volume: 0.6,
};

type AudioContextConstructor = new () => AudioContext;

interface AudioContextWindow {
  AudioContext?: AudioContextConstructor;
  webkitAudioContext?: AudioContextConstructor;
}

let cachedContext: AudioContext | null = null;
let cachedCtor: AudioContextConstructor | null = null;

function clampVolume(value: number): number {
  if (Number.isNaN(value)) {
    return DEFAULT_SOUND_SETTINGS.volume;
  }
  return Math.min(1, Math.max(0, value));
}

function getStorage(): Storage | null {
  try {
    if (typeof window === "undefined" || !window.localStorage) {
      return null;
    }
    return window.localStorage;
  } catch {
    return null;
  }
}

function normalizeSettings(raw: unknown): SoundSettings {
  if (!raw || typeof raw !== "object") {
    return { ...DEFAULT_SOUND_SETTINGS };
  }
  const candidate = raw as Partial<Record<keyof SoundSettings, unknown>>;
  const muted =
    typeof candidate.muted === "boolean"
      ? candidate.muted
      : DEFAULT_SOUND_SETTINGS.muted;
  const volume =
    typeof candidate.volume === "number"
      ? clampVolume(candidate.volume)
      : DEFAULT_SOUND_SETTINGS.volume;
  return { muted, volume };
}

/**
 * Read persisted sound settings from `localStorage`, falling back to defaults
 * when unavailable or malformed.
 */
export function getSoundSettings(): SoundSettings {
  const storage = getStorage();
  if (!storage) {
    return { ...DEFAULT_SOUND_SETTINGS };
  }
  try {
    const raw = storage.getItem(SOUND_SETTINGS_STORAGE_KEY);
    if (!raw) {
      return { ...DEFAULT_SOUND_SETTINGS };
    }
    return normalizeSettings(JSON.parse(raw));
  } catch {
    return { ...DEFAULT_SOUND_SETTINGS };
  }
}

/**
 * Persist updated sound settings (merged with existing settings) and return
 * the normalized values.
 */
export function setSoundSettings(next: Partial<SoundSettings>): SoundSettings {
  const current = getSoundSettings();
  const normalized: SoundSettings = {
    muted: typeof next.muted === "boolean" ? next.muted : current.muted,
    volume:
      typeof next.volume === "number"
        ? clampVolume(next.volume)
        : current.volume,
  };
  const storage = getStorage();
  if (storage) {
    try {
      storage.setItem(SOUND_SETTINGS_STORAGE_KEY, JSON.stringify(normalized));
    } catch {
      // Ignore storage quota or access errors.
    }
  }
  return normalized;
}

/**
 * Convenience setter to mute or unmute chess sounds.
 */
export function setSoundMuted(muted: boolean): SoundSettings {
  return setSoundSettings({ muted });
}

/**
 * Convenience setter to update master volume (clamped to [0, 1]).
 */
export function setSoundVolume(volume: number): SoundSettings {
  return setSoundSettings({ volume });
}

function getAudioContextConstructor(): AudioContextConstructor | null {
  if (typeof globalThis === "undefined") {
    return null;
  }
  const host = globalThis as unknown as AudioContextWindow;
  const ctor = host.AudioContext ?? host.webkitAudioContext;
  return typeof ctor === "function" ? ctor : null;
}

function acquireAudioContext(): AudioContext | null {
  const Ctor = getAudioContextConstructor();
  if (!Ctor) {
    cachedContext = null;
    cachedCtor = null;
    return null;
  }
  if (
    cachedContext &&
    cachedCtor === Ctor &&
    cachedContext.state !== "closed"
  ) {
    return cachedContext;
  }
  try {
    cachedContext = new Ctor();
    cachedCtor = Ctor;
    return cachedContext;
  } catch {
    cachedContext = null;
    cachedCtor = null;
    return null;
  }
}

function playTone(
  ctx: AudioContext,
  destination: AudioNode,
  options: {
    startTime: number;
    duration: number;
    freqStart: number;
    freqEnd?: number;
    type?: OscillatorType;
    peakGain: number;
    attack?: number;
  },
): void {
  const {
    startTime,
    duration,
    freqStart,
    freqEnd,
    type = "triangle",
    peakGain,
    attack = 0.004,
  } = options;

  const osc = ctx.createOscillator();
  const gain = ctx.createGain();
  osc.type = type;
  osc.frequency.setValueAtTime(freqStart, startTime);
  if (freqEnd !== undefined && freqEnd > 0 && freqEnd !== freqStart) {
    osc.frequency.exponentialRampToValueAtTime(freqEnd, startTime + duration);
  }

  const endTime = startTime + duration;
  const attackEnd = Math.min(startTime + attack, endTime);
  gain.gain.setValueAtTime(0.0001, startTime);
  gain.gain.linearRampToValueAtTime(peakGain, attackEnd);
  gain.gain.exponentialRampToValueAtTime(0.0001, endTime);

  osc.connect(gain);
  gain.connect(destination);
  osc.start(startTime);
  osc.stop(endTime + 0.01);
}

function playNoiseBurst(
  ctx: AudioContext,
  destination: AudioNode,
  options: {
    startTime: number;
    duration: number;
    filterFreq: number;
    filterQ?: number;
    filterType?: BiquadFilterType;
    peakGain: number;
  },
): void {
  if (
    typeof ctx.createBuffer !== "function" ||
    typeof ctx.createBufferSource !== "function" ||
    typeof ctx.createBiquadFilter !== "function"
  ) {
    return;
  }

  const {
    startTime,
    duration,
    filterFreq,
    filterQ = 1.6,
    filterType = "bandpass",
    peakGain,
  } = options;

  const sampleRate = ctx.sampleRate || 44100;
  const frameCount = Math.max(1, Math.floor(sampleRate * duration));
  const buffer = ctx.createBuffer(1, frameCount, sampleRate);
  const channel = buffer.getChannelData(0);
  for (let i = 0; i < frameCount; i += 1) {
    const decay = 1 - i / frameCount;
    channel[i] = (Math.random() * 2 - 1) * decay;
  }

  const source = ctx.createBufferSource();
  source.buffer = buffer;

  const filter = ctx.createBiquadFilter();
  filter.type = filterType;
  filter.frequency.setValueAtTime(filterFreq, startTime);
  filter.Q.setValueAtTime(filterQ, startTime);

  const gain = ctx.createGain();
  const endTime = startTime + duration;
  gain.gain.setValueAtTime(peakGain, startTime);
  gain.gain.exponentialRampToValueAtTime(0.0001, endTime);

  source.connect(filter);
  filter.connect(gain);
  gain.connect(destination);
  source.start(startTime);
  source.stop(endTime + 0.01);
}

function synthesizeEvent(
  ctx: AudioContext,
  master: AudioNode,
  event: ChessSoundEvent,
  now: number,
): void {
  switch (event) {
    case "move": {
      // Crisp, warm wooden piece tap.
      playTone(ctx, master, {
        startTime: now,
        duration: 0.065,
        freqStart: 270,
        freqEnd: 115,
        type: "triangle",
        peakGain: 0.55,
      });
      playNoiseBurst(ctx, master, {
        startTime: now,
        duration: 0.028,
        filterFreq: 1450,
        filterQ: 2.0,
        peakGain: 0.28,
      });
      break;
    }

    case "capture": {
      // Heavier wooden knock with sharper contact transient.
      playTone(ctx, master, {
        startTime: now,
        duration: 0.095,
        freqStart: 220,
        freqEnd: 72,
        type: "triangle",
        peakGain: 0.72,
      });
      playTone(ctx, master, {
        startTime: now + 0.006,
        duration: 0.055,
        freqStart: 420,
        freqEnd: 180,
        type: "sine",
        peakGain: 0.35,
      });
      playNoiseBurst(ctx, master, {
        startTime: now,
        duration: 0.055,
        filterFreq: 1950,
        filterQ: 1.4,
        peakGain: 0.42,
      });
      break;
    }

    case "castle": {
      // Two distinct wooden taps for king and rook.
      playTone(ctx, master, {
        startTime: now,
        duration: 0.06,
        freqStart: 250,
        freqEnd: 110,
        type: "triangle",
        peakGain: 0.5,
      });
      playNoiseBurst(ctx, master, {
        startTime: now,
        duration: 0.025,
        filterFreq: 1350,
        filterQ: 2.0,
        peakGain: 0.24,
      });
      playTone(ctx, master, {
        startTime: now + 0.095,
        duration: 0.07,
        freqStart: 310,
        freqEnd: 135,
        type: "triangle",
        peakGain: 0.56,
      });
      playNoiseBurst(ctx, master, {
        startTime: now + 0.095,
        duration: 0.028,
        filterFreq: 1650,
        filterQ: 1.9,
        peakGain: 0.28,
      });
      break;
    }

    case "check": {
      // Wooden move tap plus a bright, crisp alert ping.
      playTone(ctx, master, {
        startTime: now,
        duration: 0.06,
        freqStart: 260,
        freqEnd: 115,
        type: "triangle",
        peakGain: 0.45,
      });
      playTone(ctx, master, {
        startTime: now + 0.015,
        duration: 0.22,
        freqStart: 880,
        freqEnd: 820,
        type: "sine",
        peakGain: 0.36,
        attack: 0.008,
      });
      playTone(ctx, master, {
        startTime: now + 0.015,
        duration: 0.14,
        freqStart: 1320,
        freqEnd: 1280,
        type: "triangle",
        peakGain: 0.14,
        attack: 0.006,
      });
      break;
    }

    case "promotion": {
      // Pleasant ascending C5–E5–G5 arpeggio chime.
      const notes = [523.25, 659.25, 783.99];
      notes.forEach((freq, idx) => {
        playTone(ctx, master, {
          startTime: now + idx * 0.065,
          duration: 0.2,
          freqStart: freq,
          type: "triangle",
          peakGain: 0.34,
          attack: 0.006,
        });
      });
      break;
    }

    case "game_end": {
      // Soft wooden thud followed by a warm concluding chord.
      playTone(ctx, master, {
        startTime: now,
        duration: 0.08,
        freqStart: 190,
        freqEnd: 80,
        type: "triangle",
        peakGain: 0.4,
      });
      const chord = [261.63, 392.0, 523.25];
      chord.forEach((freq, idx) => {
        playTone(ctx, master, {
          startTime: now + 0.03 + idx * 0.035,
          duration: 0.45,
          freqStart: freq,
          type: idx === 0 ? "triangle" : "sine",
          peakGain: idx === 0 ? 0.26 : 0.22,
          attack: 0.012,
        });
      });
      break;
    }

    case "puzzle_correct": {
      // Uplifting two-note confirmation chime (E5 -> A5).
      playTone(ctx, master, {
        startTime: now,
        duration: 0.14,
        freqStart: 659.25,
        type: "sine",
        peakGain: 0.36,
        attack: 0.006,
      });
      playTone(ctx, master, {
        startTime: now + 0.08,
        duration: 0.24,
        freqStart: 880.0,
        type: "triangle",
        peakGain: 0.34,
        attack: 0.006,
      });
      break;
    }

    case "puzzle_wrong": {
      // Gentle muted descending two-tone cue.
      playTone(ctx, master, {
        startTime: now,
        duration: 0.12,
        freqStart: 250,
        freqEnd: 220,
        type: "sawtooth",
        peakGain: 0.18,
        attack: 0.008,
      });
      playTone(ctx, master, {
        startTime: now + 0.1,
        duration: 0.16,
        freqStart: 195,
        freqEnd: 160,
        type: "triangle",
        peakGain: 0.26,
        attack: 0.008,
      });
      break;
    }
  }
}

/**
 * Play a synthesized chess sound effect.
 *
 * Gracefully no-ops when muted, volume is `0`, `AudioContext` is unavailable
 * (SSR / jsdom), the context is suspended/closed, or Web Audio throws.
 */
export function playSound(
  event: ChessSoundEvent,
  override?: PlaySoundOverride,
): void {
  const settings = getSoundSettings();
  const muted = override?.muted ?? settings.muted;
  const volume = clampVolume(override?.volume ?? settings.volume);

  if (muted || volume <= 0) {
    return;
  }

  const ctx = acquireAudioContext();
  if (!ctx) {
    return;
  }

  try {
    if (ctx.state === "suspended") {
      // Attempt best-effort resume for future gestures, but do not fail or queue stale sound.
      const maybePromise =
        typeof ctx.resume === "function" ? ctx.resume() : undefined;
      if (maybePromise && typeof maybePromise.catch === "function") {
        maybePromise.catch(() => {});
      }
      return;
    }
    if (ctx.state === "closed") {
      return;
    }

    const master = ctx.createGain();
    const now = typeof ctx.currentTime === "number" ? ctx.currentTime : 0;
    master.gain.setValueAtTime(volume, now);
    master.connect(ctx.destination);

    synthesizeEvent(ctx, master, event, now);
  } catch {
    // Gracefully ignore runtime Web Audio failures.
  }
}

/**
 * Classify a Standard Algebraic Notation (SAN) move string into a sound event.
 *
 * Precedence:
 * `game_end` → `promotion` (`=`) → `castle` (`O-O` / `0-0`) → `check` (`+` / `#`) → `capture` (`x`) → `move`.
 */
export function classifyMoveSound(
  san: string,
  isGameOver = false,
): ChessSoundEvent {
  if (isGameOver) {
    return "game_end";
  }
  const normalized = san.trim();
  if (normalized.includes("=")) {
    return "promotion";
  }
  if (
    normalized.startsWith("O-O") ||
    normalized.startsWith("0-0") ||
    normalized.startsWith("o-o")
  ) {
    return "castle";
  }
  if (normalized.includes("+") || normalized.includes("#")) {
    return "check";
  }
  if (normalized.includes("x")) {
    return "capture";
  }
  return "move";
}

/**
 * Returns `true` when the user has requested reduced motion via OS/browser settings.
 */
export function prefersReducedMotion(): boolean {
  if (
    typeof window === "undefined" ||
    typeof window.matchMedia !== "function"
  ) {
    return false;
  }
  try {
    return window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  } catch {
    return false;
  }
}

/**
 * Returns `0` when reduced motion is enabled; otherwise returns `baseMs` (default `200`).
 */
export function getAnimationDurationMs(baseMs = 200): number {
  if (prefersReducedMotion()) {
    return 0;
  }
  return Number.isFinite(baseMs) && baseMs > 0 ? baseMs : 0;
}
