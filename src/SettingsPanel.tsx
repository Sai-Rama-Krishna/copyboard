import { useCallback, useEffect, useState } from "react";
import { api, AppInfo, Settings } from "./api";

interface SettingsPanelProps {
  onClose: () => void;
  onRequestClear: () => void;
}

export function SettingsPanel({ onClose, onRequestClear }: SettingsPanelProps) {
  const [settings, setSettings] = useState<Settings | null>(null);
  const [running, setRunning] = useState<AppInfo[]>([]);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(() => {
    api.getSettings().then(setSettings).catch((e) => setError(String(e)));
  }, []);

  useEffect(() => {
    load();
    api.listRunningApps().then(setRunning).catch(() => {});
  }, [load]);

  const run = (action: Promise<void>) => {
    action.then(load).catch((e) => setError(String(e)));
  };

  if (!settings) return <div className="empty">{error ?? "Loading"}</div>;

  const excludedIds = new Set(settings.excluded.map((app) => app.bundleId));
  const available = running.filter((app) => !excludedIds.has(app.bundleId));

  return (
    <div className="settings">
      <header className="settings-header">
        <button className="text-button" onClick={onClose}>
          ← Back
        </button>
        <h1>Settings</h1>
      </header>

      <section>
        <label className="row">
          <span>Pause capture</span>
          <input
            type="checkbox"
            checked={settings.paused}
            onChange={(e) => run(api.setPaused(e.target.checked))}
          />
        </label>
        <label className="row">
          <span>Open at login</span>
          <input
            type="checkbox"
            checked={settings.launchAtLogin}
            onChange={(e) => run(api.setLaunchAtLogin(e.target.checked))}
          />
        </label>
        <label className="row">
          <span>History size</span>
          <select
            value={settings.maxItems}
            onChange={(e) => run(api.setMaxItems(Number(e.target.value)))}
          >
            {[200, 500, 1000, 5000, 20000].map((size) => (
              <option key={size} value={size}>
                {size.toLocaleString()} items
              </option>
            ))}
          </select>
        </label>
        <div className="row">
          <span>This Mac</span>
          <span className="muted">{settings.deviceName}</span>
        </div>
      </section>

      <section>
        <div className="row">
          <span>Open CopyBoard</span>
          <span className="shortcut">
            <kbd>⌘</kbd>
            <kbd>⇧</kbd>
            <kbd>V</kbd>
          </span>
        </div>
      </section>

      <section>
        <h2>Auto-paste</h2>
        <div className="row">
          <span className="muted">
            {settings.accessibility
              ? "On. Choosing an item pastes it straight away."
              : "Off. Items are copied and you press ⌘V yourself."}
          </span>
          {!settings.accessibility && (
            <button
              className="button"
              onClick={() => run(api.openAccessibilitySettings())}
            >
              Allow…
            </button>
          )}
        </div>
      </section>

      <section>
        <h2>Never capture from</h2>
        {settings.excluded.map((app) => (
          <div className="row" key={app.bundleId}>
            <span>{app.name}</span>
            <button
              className="text-button"
              onClick={() => run(api.removeExcludedApp(app.bundleId))}
            >
              Remove
            </button>
          </div>
        ))}
        {available.length > 0 && (
          <select
            className="full"
            value=""
            onChange={(e) => {
              const app = available.find((a) => a.bundleId === e.target.value);
              if (app) run(api.addExcludedApp(app.bundleId, app.name));
            }}
          >
            <option value="">Add a running app…</option>
            {available.map((app) => (
              <option key={app.bundleId} value={app.bundleId}>
                {app.name}
              </option>
            ))}
          </select>
        )}
      </section>

      <section>
        <h2>History</h2>
        <div className="row">
          <span className="muted">Pinned items are kept.</span>
          <button className="button" onClick={onRequestClear}>
            Clear history
          </button>
        </div>
      </section>

      <section>
        <div className="row">
          <span className="muted">Stops capturing until you open it again.</span>
          <button className="button danger" onClick={() => api.quitApp()}>
            Quit CopyBoard
          </button>
        </div>
      </section>

      {error && <div className="banner">{error}</div>}
    </div>
  );
}
