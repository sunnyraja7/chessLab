// SPDX-License-Identifier: GPL-3.0-or-later

import {
  createContext,
  type ReactNode,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
} from "react";

export type ShortcutAction =
  | "prevMove"
  | "nextMove"
  | "firstMove"
  | "lastMove"
  | "flipBoard"
  | "toggleEngine"
  | "escape"
  | "paste";

export type ShortcutHandler =
  ((event: KeyboardEvent) => boolean) | ((event: KeyboardEvent) => void);

type HandlerRegistry = Map<ShortcutAction, Set<ShortcutHandler>>;

interface ShortcutContextValue {
  register: (action: ShortcutAction, handler: ShortcutHandler) => () => void;
}

const ShortcutContext = createContext<ShortcutContextValue | null>(null);

function isEditableTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) {
    return false;
  }
  const tag = target.tagName.toLowerCase();
  if (tag === "input" || tag === "textarea" || tag === "select") {
    return true;
  }
  if (target.isContentEditable) {
    return true;
  }
  const editableAncestor = target.closest("[contenteditable]");
  if (!editableAncestor) {
    return false;
  }
  const attr = editableAncestor.getAttribute("contenteditable");
  return attr === "" || attr === "true" || attr === "plaintext-only";
}

function mapKeyToShortcut(event: KeyboardEvent): ShortcutAction | null {
  if (event.isComposing) {
    return null;
  }

  if (event.key === "Escape") {
    return "escape";
  }

  // Never intercept Ctrl+V / Cmd+V or other shortcuts inside editable controls.
  if (isEditableTarget(event.target)) {
    return null;
  }

  const lower = event.key.toLowerCase();
  if (
    (event.ctrlKey || event.metaKey) &&
    !event.altKey &&
    !event.shiftKey &&
    lower === "v"
  ) {
    return "paste";
  }

  // Do not hijack browser/system combos such as Ctrl+F, Alt+ArrowLeft, Meta+E.
  if (event.ctrlKey || event.altKey || event.metaKey) {
    return null;
  }

  switch (event.key) {
    case "ArrowLeft":
      return event.shiftKey ? null : "prevMove";
    case "ArrowRight":
      return event.shiftKey ? null : "nextMove";
    case "Home":
      return event.shiftKey ? null : "firstMove";
    case "End":
      return event.shiftKey ? null : "lastMove";
    default:
      if (lower === "f") {
        return "flipBoard";
      }
      if (lower === "e") {
        return "toggleEngine";
      }
      return null;
  }
}

export function ShortcutProvider({ children }: { children: ReactNode }) {
  const registryRef = useRef<HandlerRegistry>(new Map());

  const register = useCallback(
    (action: ShortcutAction, handler: ShortcutHandler) => {
      let set = registryRef.current.get(action);
      if (!set) {
        set = new Set();
        registryRef.current.set(action, set);
      }
      set.add(handler);
      return () => {
        set.delete(handler);
        if (set.size === 0) {
          registryRef.current.delete(action);
        }
      };
    },
    [],
  );

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      const action = mapKeyToShortcut(event);
      if (!action) {
        return;
      }
      const handlers = registryRef.current.get(action);
      if (!handlers || handlers.size === 0) {
        return;
      }
      let consumed = false;
      for (const handler of handlers) {
        if (handler(event) !== false) {
          consumed = true;
        }
      }
      if (consumed && action !== "paste") {
        event.preventDefault();
      }
    };

    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
    };
  }, []);

  const value = useMemo(() => ({ register }), [register]);

  return (
    <ShortcutContext.Provider value={value}>
      {children}
    </ShortcutContext.Provider>
  );
}

/** Registers a single global keyboard shortcut while the component is mounted and enabled. */
export function useShortcut(
  action: ShortcutAction,
  handler: ShortcutHandler,
  enabled = true,
): void {
  const ctx = useContext(ShortcutContext);
  if (!ctx) {
    throw new Error("useShortcut must be used within a ShortcutProvider");
  }
  const handlerRef = useRef(handler);

  useEffect(() => {
    handlerRef.current = handler;
  }, [handler]);

  useEffect(() => {
    if (!enabled) {
      return;
    }
    return ctx.register(action, (event) => handlerRef.current(event));
  }, [ctx, action, enabled]);
}

/** Registers a map of global keyboard shortcuts while the component is mounted. */
export function useShortcuts(
  handlers: Partial<Record<ShortcutAction, ShortcutHandler>>,
): void {
  const ctx = useContext(ShortcutContext);
  if (!ctx) {
    throw new Error("useShortcuts must be used within a ShortcutProvider");
  }
  const handlersRef = useRef(handlers);

  useEffect(() => {
    handlersRef.current = handlers;
  }, [handlers]);

  const activeKeys = (Object.keys(handlers) as ShortcutAction[])
    .filter((key) => typeof handlers[key] === "function")
    .sort()
    .join(",");

  useEffect(() => {
    if (!activeKeys) {
      return;
    }
    const actions = activeKeys.split(",") as ShortcutAction[];
    const unsubscribes = actions.map((action) =>
      ctx.register(action, (event) => handlersRef.current[action]?.(event)),
    );
    return () => {
      for (const unsub of unsubscribes) {
        unsub();
      }
    };
  }, [ctx, activeKeys]);
}
