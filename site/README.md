# CudaMgr marketing site

The one-page site for CudaMgr, built as a single static file:

| File | What it is |
|---|---|
| `index.html` | The whole site: inline CSS, inline SVG favicon, ~50 lines of vanilla JS for the copy buttons. No build step, no fonts, no CDN, no frameworks. |
| `README.md` | This file. |

The four screenshots are **not copied into this directory**. `index.html` references
`../assets/gallery/01-doctor.png` … `04-install.png`, so the page must be served from a
directory whose sibling is `assets/gallery/`.

## Where this is deployed

<https://cudamgr.github.io> is the live site. GitHub only serves an organization
Pages site from a repository named `cudamgr.github.io`, so this file is rendered
into that repository (`index.html` at its root, `assets/gallery/` beside it, with
the `../assets/` references rewritten to `assets/`). The copy in this repository
is the source of truth; edit here, then re-render.

## Preview locally

Serve the **repository root**, not `site/`:

```bash
cd /path/to/cudamgr
python3 -m http.server 8000
# open http://localhost:8000/site/
```

Serving `site/` on its own (`cd site && python3 -m http.server`) makes every screenshot
404, because `../assets/` points outside the server root. No npm, no network, no install.

## Deploy

### Option 1 — GitHub Pages, branch deploy (zero config, keeps `../assets` working)

1. Push the repository with `site/` and `assets/` in the same tree.
2. Repository **Settings → Pages → Build and deployment**:
   - **Source:** Deploy from a branch
   - **Branch:** `main`, **Folder:** `/ (root)`
3. The site is then at `https://<owner>.github.io/cudamgr/site/`.

Pages serves the repository tree, so `site/index.html` sits one level below `assets/gallery/`
and the relative image paths resolve exactly as they do locally.

Notes:

- This publishes the whole repository, which is already public. Nothing in `site/` is secret.
- **Do not** publish `site/` alone as the Pages artifact and expect images to work: at
  `/<repo>/index.html` the browser resolves `../assets/gallery/` to `/assets/gallery/`, which
  does not exist. To put the page at the Pages root you must also stage the gallery at
  `/assets/gallery/` (see the Cloudflare staging step below).
- No `.nojekyll` is needed today; there are no underscore-prefixed paths.

### Option 2 — Cloudflare Pages (site at the domain root)

Cloudflare serves the build output directory at `/`. Stage the page at the root and the
gallery under `/assets/` so the relative paths still resolve:

```bash
mkdir -p dist/assets
cp site/index.html dist/
cp -r assets/gallery dist/assets/
```

Dashboard: **Workers & Pages → Create → Pages → Connect to Git**, then:

- **Framework preset:** None
- **Build command:** `mkdir -p dist/assets && cp site/index.html dist/ && cp -r assets/gallery dist/assets/`
- **Build output directory:** `dist`

Or from the CLI (installs `wrangler` on first use and requires a Cloudflare login):

```bash
npx wrangler pages deploy dist --project-name cudamgr
```

Result: `https://cudamgr.pages.dev/`, with screenshots at `/assets/gallery/…`.

## Before you deploy

- **Absolute social URLs.** `og:image`, `twitter:image` and `og:url` are placeholders that
  currently use a relative image path and the GitHub repo URL. Social crawlers ignore
  relative paths, so replace them with the production URL and an absolute image URL, and add
  `<link rel="canonical" href="https://…/">`. A 1200×630 crop of a gallery frame works better
  than the 1270×760 originals, which most cards crop.
- **Check the install commands still match** `install.sh` / `install.ps1` in the repo root.
- **Sizing.** `wc -c site/index.html` — the page is ~36 KB, well under the 60 KB budget.

## Editing notes

- Palette and fonts are CSS custom properties at the top of `index.html` (`--bg #0b1220`,
  `--panel #0f1620`, `--green #76b900`, `--fg #e6edf3`, `--muted #8b949e`). The frames use the
  same palette, so keep them in sync if you change it.
- Every screenshot keeps `width="1270" height="760"` to reserve space and avoid layout shift.
  Keep both attributes if you swap an image for one of the same aspect ratio; update them if
  the aspect ratio changes.
- Colour is never the only signal: links are underlined, the active copy state also changes
  the button label, and focus uses a visible green outline.
- Motion is limited to hover/focus transitions and smooth scrolling, both disabled under
  `prefers-reduced-motion: reduce`.
- Content is sourced from `README.md`, `LAUNCH.md`, `assets/gallery/README.md` and
  `./target/release/cudamgr --help`. If a command or number changes in the repo, change it
  here too — there are no invented benchmarks, user counts or testimonials on the page.

## Quick QA

```bash
# from the repo root
python3 -m http.server 8000
# then check 360 px, 768 px and 1440 px widths
```

- Keyboard: the first Tab reaches **Skip to content**; copy buttons have a visible focus ring
  and announce success through an `aria-live` region.
- JavaScript disabled: the commands stay selectable and the copy buttons are hidden.
- Links: the only external destinations are `github.com/cudamgr/cudamgr` (repo, issues,
  `DEVELOPER.md`, `LICENSE`) and the CUDA Toolkit EULA.
