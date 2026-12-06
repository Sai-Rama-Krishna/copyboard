import { useCallback, useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { api, Clip, Filter } from "./api";
import { ConfirmDialog } from "./ConfirmDialog";
import { SettingsPanel } from "./SettingsPanel";
import "./App.css";

const FILTERS: { id: Filter; label: string }[] = [
  { id: "all", label: "All" },
  { id: "pinned", label: "Pinned" },
  { id: "text", label: "Text" },
  { id: "url", label: "Links" },
  { id: "image", label: "Images" },
  { id: "files", label: "Files" },
];

function timeAgo(timestamp: number): string {
  const seconds = Math.floor((Date.now() - timestamp) / 1000);
  if (seconds < 60) return "just now";
  if (seconds < 3600) return `${Math.floor(seconds / 60)}m ago`;
  if (seconds < 86400) return `${Math.floor(seconds / 3600)}h ago`;
  return `${Math.floor(seconds / 86400)}d ago`;
}

function fileName(path: string): string {
  return path.split("/").filter(Boolean).pop() ?? path;
}

function Thumbnail({ hash }: { hash: string }) {
  const [src, setSrc] = useState<string | null>(null);
  useEffect(() => {
    let active = true;
    api
      .getThumbnail(hash)
      .then((url) => active && setSrc(url))
      .catch(() => active && setSrc(null));
    return () => {
      active = false;
    };
  }, [hash]);
  return src ? (
    <img className="thumbnail" src={src} alt="" />
  ) : (
    <div className="thumbnail placeholder" />
  );
}

function ClipBody({ clip }: { clip: Clip }) {
  if (clip.kind === "image" && clip.assetHash) {
    return (
      <div className="image-row">
        <Thumbnail hash={clip.assetHash} />
        <span className="muted">
          {clip.width} × {clip.height}
        </span>
      </div>
    );
  }
  if (clip.kind === "files") {
    const files = clip.files ?? [];
    return (
      <div className="clip-text" title={files.join("\n")}>
        {files.length === 1
          ? fileName(files[0])
          : `${files.length} files: ${files.map(fileName).join(", ")}`}
      </div>
    );
  }
  return (
    <div className={clip.kind === "url" ? "clip-text link" : "clip-text"}>
      {clip.text}
    </div>
  );
}

export default function App() {
  const [clips, setClips] = useState<Clip[]>([]);
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState<Filter>("all");
  const [selected, setSelected] = useState(0);
  const [showSettings, setShowSettings] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const [paused, setPaused] = useState(false);
  // Assume granted until checked, so the banner doesn't flash on open.
  const [canPaste, setCanPaste] = useState(true);
  const [confirmClear, setConfirmClear] = useState(false);
  const appRef = useRef<HTMLElement>(null);
  const searchRef = useRef<HTMLInputElement>(null);
  const listRef = useRef<HTMLDivElement>(null);

  const refresh = useCallback(() => {
    api.listClips(query, filter).then(setClips).catch((e) => setNotice(String(e)));
  }, [query, filter]);

  const refreshPaused = useCallback(() => {
    api
      .getSettings()
      .then((s) => {
        setPaused(s.paused);
        setCanPaste(s.accessibility);
      })
      .catch(() => {});
  }, []);

  useEffect(refresh, [refresh]);
  useEffect(refreshPaused, [refreshPaused]);

  useEffect(() => {
    const unlisten = [
      listen("history-changed", refresh),
      listen("settings-changed", refreshPaused),
      listen("window-shown", () => {
        setSelected(0);
        setShowSettings(false);
        setConfirmClear(false);
        refresh();
        refreshPaused();
        searchRef.current?.focus();
        searchRef.current?.select();
      }),
    ];
    return () => {
      unlisten.forEach((p) => p.then((stop) => stop()));
    };
  }, [refresh, refreshPaused]);

  useEffect(() => setSelected(0), [query, filter]);

  useEffect(() => {
    if (selected >= clips.length && clips.length > 0) {
      setSelected(clips.length - 1);
    }
  }, [clips, selected]);

  useEffect(() => {
    listRef.current
      ?.querySelector(".clip.selected")
      ?.scrollIntoView({ block: "nearest" });
  }, [selected]);

  // macOS sends no event when Accessibility is switched on, so check
  // every few seconds while the banner is showing.
  useEffect(() => {
    if (canPaste) return;
    const timer = setInterval(refreshPaused, 2000);
    return () => clearInterval(timer);
  }, [canPaste, refreshPaused]);

  useEffect(() => {
    if (!notice) return;
    const timer = setTimeout(() => setNotice(null), 4000);
    return () => clearTimeout(timer);
  }, [notice]);

  const paste = async (clip: Clip) => {
    try {
      const pasted = await api.pasteClip(clip.id);
      if (!pasted) {
        setCanPaste(false);
        setNotice("Copied. Press ⌘V in your app to paste it.");
      }
    } catch (e) {
      setNotice(String(e));
    }
  };

  const togglePin = async (clip: Clip) => {
    await api.setPinned(clip.id, !clip.pinned).catch((e) => setNotice(String(e)));
    refresh();
  };

  const remove = async (clip: Clip) => {
    await api.deleteClip(clip.id).catch((e) => setNotice(String(e)));
    refresh();
  };

  const closeConfirm = () => {
    setConfirmClear(false);
    (searchRef.current ?? appRef.current)?.focus();
  };

  const clearHistory = async () => {
    closeConfirm();
    try {
      await api.clearHistory();
      setNotice("History cleared. Pinned items were kept.");
    } catch (e) {
      setNotice(String(e));
    }
    refresh();
  };

  const onKeyDown = (event: React.KeyboardEvent) => {
    if (confirmClear) {
      if (event.key === "Escape") {
        event.preventDefault();
        closeConfirm();
      }
      return;
    }
    if (event.key === "Escape") {
      event.preventDefault();
      if (showSettings) setShowSettings(false);
      else api.closeWindow();
      return;
    }
    if (showSettings) return;
    const clip = clips[selected];
    if (event.key === "ArrowDown") {
      event.preventDefault();
      setSelected((i) => Math.min(i + 1, clips.length - 1));
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      setSelected((i) => Math.max(i - 1, 0));
    } else if (event.key === "Enter" && clip) {
      event.preventDefault();
      paste(clip);
    } else if (event.metaKey && event.key === "p" && clip) {
      event.preventDefault();
      togglePin(clip);
    } else if (event.metaKey && event.key === "Backspace" && clip) {
      event.preventDefault();
      remove(clip);
    }
  };

  return (
    <main className="app" ref={appRef} tabIndex={-1} onKeyDown={onKeyDown}>
      <div className="titlebar" data-tauri-drag-region>
        CopyBoard
      </div>
      {showSettings ? (
        <SettingsPanel
          onRequestClear={() => setConfirmClear(true)}
          onClose={() => {
            setShowSettings(false);
            refresh();
            refreshPaused();
          }}
        />
      ) : (
        <>
          <header className="toolbar">
            <input
              ref={searchRef}
              className="search"
              placeholder="Search clipboard history"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              spellCheck={false}
              autoFocus
            />
            <button
              className="icon-button"
              onClick={() => setShowSettings(true)}
              aria-label="Settings"
              title="Settings"
            >
              ⚙
            </button>
          </header>

          <nav className="filters">
            {FILTERS.map((item) => (
              <button
                key={item.id}
                className={filter === item.id ? "chip active" : "chip"}
                onClick={() => setFilter(item.id)}
              >
                {item.label}
              </button>
            ))}
            <button
              className="chip clear"
              onClick={() => setConfirmClear(true)}
              disabled={clips.length === 0 && !query && filter === "all"}
            >
              Clear
            </button>
          </nav>

          {!canPaste && (
            <div className="banner permission">
              <div>
                <strong>Allow auto-paste</strong>
                <span className="muted">
                  Items are only copied right now. Turn on CopyBoard in
                  Accessibility so choosing an item pastes it for you.
                </span>
                <span className="muted fix-tip">
                  Already switched on? Remove CopyBoard from the list with −,
                  then click Allow again.
                </span>
              </div>
              <button
                className="button primary"
                onClick={() =>
                  api.openAccessibilitySettings().catch((e) => setNotice(String(e)))
                }
              >
                Allow…
              </button>
            </div>
          )}

          {paused && <div className="banner">Capture is paused</div>}

          <div className="list" ref={listRef}>
            {clips.length === 0 && (
              <div className="empty">
                {query || filter !== "all" ? (
                  "No matching items"
                ) : (
                  <>
                    Copy something and it will appear here.
                    <div className="empty-tip">
                      Open CopyBoard from any app with <kbd>⌘</kbd>
                      <kbd>⇧</kbd>
                      <kbd>V</kbd>
                    </div>
                  </>
                )}
              </div>
            )}
            {clips.map((clip, index) => (
              <div
                key={clip.id}
                className={index === selected ? "clip selected" : "clip"}
                onMouseEnter={() => setSelected(index)}
                onClick={() => paste(clip)}
              >
                <ClipBody clip={clip} />
                <div className="clip-meta">
                  <span className="muted">
                    {[clip.sourceAppName, timeAgo(clip.lastUsedAt)]
                      .filter(Boolean)
                      .join(" · ")}
                  </span>
                  <span className="actions">
                    <button
                      className={clip.pinned ? "text-button on" : "text-button"}
                      onClick={(e) => {
                        e.stopPropagation();
                        togglePin(clip);
                      }}
                    >
                      {clip.pinned ? "Pinned" : "Pin"}
                    </button>
                    <button
                      className="text-button"
                      onClick={(e) => {
                        e.stopPropagation();
                        remove(clip);
                      }}
                    >
                      Delete
                    </button>
                  </span>
                </div>
              </div>
            ))}
          </div>

          <footer className="hint">
            {notice ??
              [
                ["↵", canPaste ? "paste" : "copy"],
                ["↑↓", "select"],
                ["⌘P", "pin"],
                ["⌘⌫", "delete"],
                ["esc", "close"],
                ["⌘⇧V", "open"],
              ].map(([key, label]) => (
                <span className="hint-item" key={key}>
                  <span className="hint-key">{key}</span> {label}
                </span>
              ))}
          </footer>
        </>
      )}

      {confirmClear && (
        <ConfirmDialog
          title="Clear clipboard history?"
          message="This removes all items except pinned ones. It can't be undone."
          confirmLabel="Clear"
          onConfirm={clearHistory}
          onCancel={closeConfirm}
        />
      )}
    </main>
  );
}
