# Web UI Remake Plan

Goal: rebuild the Kasa dashboard web UI with a modern dev stack (Svelte 5 +
Vite + TypeScript), using Playwright tests as a safety net so the rebuild
reaches feature parity before we start reshaping the UX. Model the setup on the
sibling `../linkrs` project, which already does exactly this (Vite/Svelte
frontend, `build.rs`-embedded `dist`, Nix `buildNpmPackage`, Playwright e2e
against a mocked API).

The two intertwined motivations:

1. **Better UI** — quality-of-life improvements and fancier/interactive
   features (deferred; explore layouts later).
2. **Better dev experience** — HMR, TypeScript types, component reuse,
   `svelte-check`, unit tests, e2e tests, single embedded binary for release.

Approach: **lift-and-shift first** (parity, guarded by Playwright), then iterate
on layout/UX once the scaffolding and test net exist.

---

## 1. Current architecture snapshot

- **Server:** `src/dashboard.rs` (~2600 lines). Raw `hyper` 1.x with a manual
  `match (method, path)` router in `handle_request`. No axum.
- **UI:** `format_html(&config)` builds one big HTML string with embedded
  `<style>` (lines ~258–765) and `<script>` (lines ~940–1816). Device cards are
  **server-rendered** by looping over `config.devices`.
- **State:** `DashboardConfig` holds `devices`, plus `Arc<Mutex<...>>` for
  `state_cache`, `sunset_enabled`, `sunset_task`, `locked_devices`,
  `selected_devices`, `sunset_brightness_override`.
- **Device model:** `DeviceType { Plug, Bulb, Dimmer }`; `DeviceState` is an
  externally-tagged serde enum (`Plug{is_on}`, `Bulb{is_on,brightness}`,
  `Dimmer{is_on,brightness}`).
- **Devices come from CLI args** (`--bulbs/--plugs/--dimmers`,
  `name=host:port,...`), parsed in `DashboardConfig::new`.

Key consequence for the rebuild: **the device list is currently baked into the
HTML**, never exposed as data. A static SPA needs an endpoint to fetch it.

---

## 2. Current HTTP surface (parity contract)

Everything the frontend needs already exists except device discovery. Response
shapes matter for the TS types.

| Method | Path | Body (form-encoded) | Response |
|---|---|---|---|
| GET | `/`, `/dashboard` | — | HTML (to be replaced by SPA shell) |
| POST | `/control` | `host, device_type, action` | `"OK"` / `500 "Error: ..."` |
| POST | `/control-all` | `action` | `"OK"` / `500 "Errors: ..."` |
| POST | `/set-brightness-all` | `brightness` (1–100) | `"OK"` / 500 |
| POST | `/set-color-all` | `color_temp, hue, saturation, brightness` | `"OK"` / 500 |
| GET | `/get-states` | — | JSON `{ "<host>": {"Bulb":{"is_on":true,"brightness":50}}, ... }` |
| GET | `/sunset-status` | — | JSON `{"enabled":bool,"override":number|null}` |
| GET | `/sunset-timeline` | — | JSON (see below) |
| POST | `/toggle-lock` | `host` | JSON `{"locked":bool}` |
| GET | `/get-locks` | — | JSON `["<host>", ...]` |
| POST | `/toggle-select` | `host` | JSON `{"selected":bool}` |
| GET | `/get-selections` | — | JSON `["<host>", ...]` |
| POST | `/sunset-override` | `brightness` or `clear=true` | JSON `{"override":number|null}` |
| POST | `/sunset-toggle` | `enable` (true/false) | `"OK"` / `500` (fails if Sway inactive) |

`/sunset-timeline` shape (`auto::get_timeline_data`):

```json
{
  "current_brightness": 0-100,
  "current_hour": 0-23, "current_minute": 0-59,
  "sunrise_hour": .., "sunrise_minute": ..,
  "sunset_hour": .., "sunset_minute": ..,
  "brightness_curve": [[hour, pct], ...]   // 24 entries
}
```

Note the `DeviceState` JSON is **externally tagged** — the TS type must model
`{ Bulb: {...} } | { Plug: {...} } | { Dimmer: {...} }` (or we normalize it; see
decisions).

### The one required backend addition

`GET /get-devices` → `[{ "name": string, "host": string, "device_type": "bulb"|"plug"|"dimmer" }]`

Trivial handler over `config.devices`. This is what lets the SPA render device
cards client-side. Everything else stays byte-for-byte compatible in phase 1.

---

## 3. Target architecture (mirrors linkrs)

```
kasa/
  build.rs                     # NEW: embed frontend/dist into the binary
  frontend/                    # NEW: Vite + Svelte 5 + TS app
    index.html
    package.json / package-lock.json
    vite.config.ts             # dev proxy -> 127.0.0.1:8080
    svelte.config.js  tsconfig*.json
    playwright.config.ts
    src/
      main.ts  app.css  App.svelte
      lib/ api.ts  types.ts  helpers.ts  helpers.test.ts  (router.ts?)
      components/ DeviceCard.svelte  BrightnessSlider.svelte
                  ColorPresets.svelte  SunsetTimeline.svelte  ...
    tests/ dashboard.spec.ts   # Playwright, mocked API
  src/
    frontend.rs                # NEW: FrontendAsset + include! generated table
    dashboard.rs               # serve SPA shell + /assets/*; add /get-devices
  nix/modules/
    frontend.nix               # NEW: buildNpmPackage -> KASA_FRONTEND_DIST
    devshell.nix               # add node, chromium, fonts, playwright env
```

### Backend serving changes (in `dashboard.rs`, keep hyper)

Copy linkrs's pattern (`src/frontend.rs`, `src/http.rs`) adapted to hyper:

- Add `src/frontend.rs`: `FrontendAsset { path, content_type, bytes }` +
  `include!(concat!(env!("OUT_DIR"), "/frontend_assets.rs"))` + `asset(path)`.
- Add `build.rs`: walk `KASA_FRONTEND_DIST` (default `frontend/dist`), emit an
  `include_bytes!` table. (Copy linkrs `build.rs` almost verbatim; rename env
  var `LINKRS_FRONTEND_DIST` → `KASA_FRONTEND_DIST`.)
- In `handle_request`:
  - `GET /` → serve `frontend/dist/index.html` at runtime if present, else the
    embedded `index.html`, else **fall back to the legacy `format_html`** so
    `cargo run` still works before the frontend is built (nice safety net).
  - `GET /assets/*` → serve embedded/dist asset with long cache headers.
  - Add `GET /get-devices`.
  - SPA fallback for unknown non-`/assets`, non-API GET paths → serve index
    (only matters if we add client-side routing later).

Because kasa uses top-level paths (`/control`, `/get-states`, ...) rather than a
`/api/` prefix, the SPA-fallback exclusion list must include those or, cleaner,
we keep the fallback narrow (only serve index for `/` and a small allowlist).
Phase 1 probably doesn't need client routing at all — single page.

### Dev proxy

`vite.config.ts` proxies the backend during `npm run dev`. Since kasa's paths
are top-level and numerous, either enumerate them or (recommended) proxy the
known set:

```
proxy: {
  '/control': T, '/control-all': T, '/set-brightness-all': T, '/set-color-all': T,
  '/get-states': T, '/get-devices': T, '/get-locks': T, '/get-selections': T,
  '/toggle-lock': T, '/toggle-select': T,
  '/sunset-status': T, '/sunset-timeline': T, '/sunset-override': T, '/sunset-toggle': T,
}   // T = 'http://127.0.0.1:8080'
```

(Consider the `/api/` refactor below to shrink this to one line.)

---

## 4. Feature parity checklist (the Playwright acceptance list)

Per-device card:
- [ ] On / Off buttons (with spinner state) → `POST /control`
- [ ] Live state display: `Loading...` → `On` / `Off` / `On · 50%`
- [ ] Select toggle → `POST /toggle-select`; visual selected state
- [ ] Lock toggle → `POST /toggle-lock`; "Locked" badge
- [ ] Device type label + name

Global controls:
- [ ] All On / All Off → `POST /control-all` (affects **selected**, or **all**
      if none selected)
- [ ] Brightness slider 1–100 with live `%` label → `POST /set-brightness-all`
      (debounced), updates bulb/dimmer displays
- [ ] Brightness presets 1/25/50/75/100
- [ ] 7 color presets (yellow/red/white/blue/green/purple/orange) →
      `POST /set-color-all`
- [ ] Custom color picker (debounced ~300ms)
- [ ] Sunset On / Off → `POST /sunset-toggle` (On can fail if Sway inactive)

Sunset state machine (`updateSunsetDisplay`):
- [ ] Sunset ON + no selection → show timeline, hide manual controls, poll
      `/sunset-timeline` every 60s, draw SVG curve + current marker
- [ ] Sunset ON + has selection, or Sunset OFF → show manual controls; button
      reflects state
- [ ] Override editing → `POST /sunset-override` (set/clear)

Polling / hydration on load:
- [ ] `/get-states`, `/get-locks`, `/get-selections`, `/sunset-status`
- [ ] Periodic state refresh (currently ~30s)

Status toast: transient message that auto-hides (~2s).

---

## 5. Playwright safety-net strategy

Mirror linkrs `frontend/tests` + `playwright.config.ts` (webServer runs
`npm run dev`, Chromium from `PLAYWRIGHT_CHROMIUM_EXECUTABLE_PATH`).

Key idea: **mock the backend with `page.route`** so no real Kasa hardware or
Sway is needed. Both the old and new UIs call the same endpoints, so the same
spec can validate parity.

Two-stage use:
1. **Characterization (optional but valuable):** run specs against the *legacy*
   server to capture current behavior as the baseline. Start
   `cargo run -- dashboard --port 8080 --bulbs "Desk=1.2.3.4:9999" --plugs
   "Fan=1.2.3.5:9999"` and mock `/get-states` et al. The legacy UI renders cards
   from CLI args (no `/get-devices`), which is fine — assert on rendered cards.
2. **Acceptance:** the same specs (plus `/get-devices` mock) become the gate for
   the Svelte rebuild; run against `npm run dev` / the built `dist`.

Write specs around the parity checklist above. Because responses are simple
(`"OK"`, small JSON), mocks are cheap. Add a `scripts/screenshot.mjs` like
linkrs for quick visual diffing while iterating on layout later.

Unit tests (vitest) for pure helpers: form-encoding, `DeviceState`
normalization, timeline curve → SVG path, debounce, selection/all semantics.

---

## 6. Frontend conventions (from linkrs)

- Svelte 5 (runes), TS, `mount(App, { target })` in `main.ts`.
- `lib/api.ts`: thin `fetch` wrapper. Kasa needs a **form-encoded POST helper**
  (`application/x-www-form-urlencoded`) plus JSON GET helpers — different from
  linkrs's token/JSON API, but same shape of module.
- `lib/types.ts`: `Device`, `DeviceState` (tagged-union), `SunsetStatus`,
  `TimelineData`.
- `lib/helpers.ts` + `helpers.test.ts`: pure logic, unit-tested.
- Componentize the current monolith: `DeviceCard`, `BrightnessSlider`,
  `ColorPresets`, `CustomColorPicker`, `SunsetTimeline`, `GlobalControls`,
  `StatusToast`.
- `package.json` scripts copied from linkrs: `dev`, `build`, `check`,
  `test:unit`, `test:e2e`, `test:e2e:install`.

---

## 7. Nix / build / dev integration

- **`nix/modules/frontend.nix`:** copy linkrs's. `buildNpmPackage` from
  `frontend/`, `importNpmLock`, `npmBuildScript = "build"`, install `dist` to
  `$out`, then set
  `rust-project.crates."kasa".crane.args.KASA_FRONTEND_DIST = "${frontend}"`.
  So the Nix release build compiles the Vite app first and embeds it, exactly
  like linkrs/Middleman.
- **`nix/modules/devshell.nix`:** add `nodejs`, `chromium`, `fontconfig`, fonts,
  `bacon`; set `PLAYWRIGHT_SKIP_BROWSER_DOWNLOAD=1`,
  `PLAYWRIGHT_CHROMIUM_EXECUTABLE_PATH`, `FONTCONFIG_FILE` (copy linkrs).
- **`Cargo.toml`:** no new runtime deps required for embedding (build.rs only).
- **`.gitignore`:** add `frontend/node_modules`, `frontend/dist`,
  `frontend/test-results`, `frontend/playwright-report`.
- **`justfile`:** add `frontend-dev`, `frontend-check`, `frontend-e2e`,
  `frontend-build` targets (copy linkrs).

---

## 8. Phased roadmap

**Phase 0 — scaffolding**
- Add `frontend/` (Vite+Svelte+TS), `build.rs`, `src/frontend.rs`.
- Wire `dashboard.rs` to serve SPA shell + `/assets/*`, keep legacy
  `format_html` as fallback. Add `GET /get-devices`.
- Nix modules + devshell + justfile + `.gitignore`.
- Get a "hello world" Svelte page served both via `npm run dev` (proxy) and via
  the embedded build.

**Phase 1 — lift-and-shift to parity**
- Port helpers to TS with unit tests.
- Build components to reproduce the current UI 1:1 (styles can be ported from
  the existing CSS block initially).
- Author Playwright specs from the parity checklist; make them green.
- Confirm the embedded Nix build serves the SPA.
- Retire the legacy `format_html` (or keep as documented fallback).

**Phase 2 — quality-of-life (small, low-risk)**
- Optimistic UI + rollback, nicer toasts, loading/skeleton states.
- Keyboard shortcuts, responsive/mobile layout, dark/light theme.
- Consolidate endpoints under `/api/` with proper status codes + JSON
  everywhere (shrinks the vite proxy to one line; update specs alongside).

**Phase 3 — bigger UX explorations (deferred, try a few layouts)**
- Per-device brightness/color (not just global).
- Device grouping / rooms; drag to organize.
- Real-time updates via SSE/WebSocket instead of polling.
- Richer sunset timeline (scrubbable, per-device overrides).
- Interactive color wheel / temperature slider.

Playwright stays the guardrail through Phases 2–3: update specs deliberately
when behavior *should* change, so regressions stay visible.

---

## 9. Decisions / open questions

1. **Keep top-level paths vs move to `/api/`?** Lift-and-shift is simplest with
   the current paths (zero backend churn beyond `/get-devices`). But a small
   `/api/` JSON refactor makes the vite proxy one line and cleans up the
   `"OK"`/text responses. Recommendation: parity on current paths in Phase 1,
   `/api/` refactor in Phase 2 with tests already covering behavior.
2. **`DeviceState` JSON shape:** externally tagged (`{"Bulb":{...}}`). Model it
   directly in TS, or add a normalizing endpoint/serde attr later? Recommend:
   model as-is in Phase 1 (no backend change), normalize during the Phase 2
   `/api/` pass.
3. **Server-held vs client-held selection/lock state:** currently server-side
   (`selected_devices`, `locked_devices`) and shared across clients. Keep as-is
   for parity; revisit if we want per-client selection.
4. **Sway coupling:** `/sunset-toggle` fails when Sway is inactive; the timeline
   assumes Seattle coords. Out of scope for the UI remake, but the frontend must
   surface the failure (toast) — already in the parity list.
5. **Legacy fallback lifetime:** keep `format_html` as a compile-time fallback
   indefinitely (cheap insurance for `cargo run` without a frontend build), or
   delete after Phase 1? Recommend keep until Phase 2.

---

## 10. Reference: what to copy from `../linkrs`

- `build.rs` (asset embedding) — near-verbatim, rename env var.
- `src/frontend.rs` — verbatim (rename static/env).
- `src/http.rs` `index` / `frontend_asset` / `spa_fallback` /
  `content_type_for_path` / `is_safe_frontend_path` — adapt from axum to hyper
  responses.
- `frontend/` skeleton: `package.json`, `vite.config.ts`, `svelte.config.js`,
  `tsconfig*.json`, `playwright.config.ts`, `src/main.ts`, `src/lib/api.ts`
  shape, `tests/*.spec.ts`, `scripts/screenshot.mjs`.
- `nix/modules/frontend.nix` + devshell additions.
- `justfile` frontend targets.
```
