# CudaMgr marketing site

The one-page site for CudaMgr: light paper page, black sticky header, condensed display
type, one blueprint-grid section and an install ledger. Still a static build with no
dependencies, one HTML file, inline CSS, and a little vanilla JS for the copy buttons,
the mobile menu and pausing the demo.

| File | What it is |
|---|---|
| `index.html` | The whole page. Anton is embedded as base64, so there is no font request and no CDN. |
| `fonts/Anton-latin.woff2` | Source of the embedded latin subset (18.6 KB), kept for reference. |
| `fonts/LICENSE` | Anton's SIL Open Font License 1.1 text. Keep it with the font. |
| `demo-poster.png` | Static frame of the demo, used when the GIF is paused or `prefers-reduced-motion` is set. |
| `README.md` | This file. |

The screenshots and the demo are **not copied here**. The page references:

- `../assets/demo/switch.gif` (1180×470, 503 frames, 20 s loop), the hero product shot, not
  lazy-loaded. The terminal inside it ends at x=822, so the last 358 pixels are empty dark:
  `.demo-stage` is 900/470 and anchors the image left, which keeps every line whole and
  drops only that margin. A 16/9 stage cropped 15% off each side and every line lost its
  left edge, which is what a reader saw before 23 December 2026.
- `../assets/gallery/01-doctor.png` … `06-json.png` (1270×760), the six gallery frames

so the page must be served from a directory whose sibling is `assets/`.

## Preview locally

Serve the **repository root**, not `site/`:

```bash
cd /path/to/cudamgr
python3 -m http.server 8000
# open http://localhost:8000/site/
```

Serving `site/` on its own (`cd site && python3 -m http.server`) makes the GIF and every
screenshot 404, because `../assets/` points outside the server root.

## Deploy

### Option 1. GitHub Pages, branch deploy

1. Push the repository with `site/` and `assets/` in the same tree.
2. Repository **Settings → Pages → Build and deployment**:
   - **Source:** Deploy from a branch
   - **Branch:** `main`, **Folder:** `/ (root)`
3. The site is at `https://<owner>.github.io/cudamgr/site/`.

Pages serves the repository tree, so `site/index.html` sits one level below `assets/` and
the relative paths resolve exactly as they do locally. Nothing in `site/` is secret, but
this does publish the whole repository.

**Do not** publish `site/` alone as the Pages artifact and expect the media to work: at
`/<repo>/index.html` the browser resolves `../assets/…` to `/assets/…`, which does not
exist. To put the page at the Pages root, stage `assets/demo` and `assets/gallery` under
`/assets/` as in Option 2.

### Option 2. Cloudflare Pages (site at the domain root)

Cloudflare serves the build output directory at `/`. Stage the page at the root and the
media under `/assets/` so the relative paths still resolve:

```bash
mkdir -p dist
cp site/index.html site/demo-poster.png dist/
mkdir -p dist/assets
cp -r assets/gallery assets/demo dist/assets/
```

Dashboard: **Workers & Pages → Create → Pages → Connect to Git**, then:

- **Framework preset:** None
- **Build command:** `mkdir -p dist/assets && cp site/index.html site/demo-poster.png dist/ && cp -r assets/gallery assets/demo dist/assets/`
- **Build output directory:** `dist`

Or from the CLI (installs `wrangler` on first use and requires a Cloudflare login):

```bash
npx wrangler pages deploy dist --project-name cudamgr
```

The font is embedded, so `site/fonts/` does not need to be copied to `dist/`.

## Before you deploy

- **Absolute social URLs.** `og:url`, `og:image` and `twitter:image` are placeholders
  (the GitHub repo URL and a relative image path). Social crawlers ignore relative paths,
  so replace them with the production URL and an absolute image URL, and add
  `<link rel="canonical" href="https://…/">`. A 1200×630 crop works better than the
  1270×760 frames, which most cards crop.
- **Check the install commands** still match `install.sh` / `install.ps1` in the repo root.
- **Weight.** `wc -c site/index.html`, about 68 KB including the embedded font. The
  referenced media adds ~104 KB for the GIF and ~318 KB for the four PNGs; those are
  lazy-loaded except the hero GIF.

## Design notes

- Tokens: `--ink #0a0a0a`, `--paper #ffffff`, `--stone #f4f4f5`, `--line #e4e4e7`,
  `--line-strong #d4d4d8`, `--muted #52525b`, `--accent #76b900`. Dark panels keep
  `#0b1220` / `#0f1620` so the terminal captures and the GIF sit naturally.
- Sharp corners for boxes, pills for buttons, hairlines instead of shadows. The only
  gradient is the 32 px blueprint grid behind the feature cards.
- Display type is Anton (SIL OFL 1.1), latin subset embedded as a `data:` URI. Body copy
  and labels are a system monospace stack (`ui-monospace, SFMono-Regular, Menlo, …`), so
  nothing is fetched at runtime.
- The demo has a **Pause demo** control. Pausing swaps the GIF for `demo-poster.png`; the
  same still is shown on load when the visitor prefers reduced motion.

## Quick QA

```bash
# from the repo root
python3 -m http.server 8000
# check 360 px, 768 px and 1440 px widths
```

- Keyboard: first Tab reaches **Skip to content**. The mobile menu is a real button with
  `aria-expanded`, closes on Escape and after choosing a link. Copy buttons announce
  through an `aria-live` region.
- Screen reader: one `h1`, `h2` per section, `h3` for cards/ledger/profile/limits; the
  ledger is a real table with a caption and `scope="col"` headers.
- Reduced motion: the demo shows the poster instead of the GIF and transitions are off.
- JavaScript disabled: the copy, pause and menu buttons are hidden; content and links
  still work.

## Content sources

`README.md`, `LAUNCH.md`, `assets/gallery/README.md`, `assets/demo/README.md` and
`./target/release/cudamgr --help`. No invented benchmarks, logos, testimonials or user
counts. If a version, size or command changes in the repo, change it here too.

## Building the published page

`index.html` here is the source. The live site is a copy with two path rewrites,
because it is served from the repository root while these assets sit beside the
page:

```sh
./site/build.sh /path/to/cudamgr.github.io          # write it
./site/build.sh /path/to/cudamgr.github.io --check  # is it stale?
```

That rewrite used to be manual, and it drifted: the deployed page carried an
alt-text fix the source never received, so rebuilding from source would have
silently reverted it. Change the page here, run the build, then deploy, do not
edit the deployed copy.
