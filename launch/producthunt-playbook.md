# How products actually market themselves on Product Hunt

Research run 2026-12-20, three days before our scheduled launch. Numbers marked
**observed** came from Product Hunt's own leaderboard API through this repo's
tooling; numbers marked **cited** come from a third party and are labelled as such
because two of them disagreed with each other.

## What the leaderboard actually costs

Observed, `top_launch_points` for the ranked products, Pacific days:

| Day | #1 | #5 | #10 | Note |
|---|---|---|---|---|
| Wed 2026-12-17 | 618 | 292 | 115 | hardest day observed this month |
| Fri 2026-12-18 | 402 | 292 | 210 | |
| Sat 2026-12-19 | **215** | 150 | 85 | a 215-point day would rank ~#5 on Friday |
| Wed 2026-12-16 | 378 | 211 | 138 | |
| Tue 2025-12-23 | 458 | 163 | 98 | same weekday as our launch, last year |
| Wed 2025-12-24 | 350 | 131 | 85 | Christmas Eve |
| Sat 2025-12-20 | 443 | 184 | — | only **6 products ranked at all** |
| Tue 2025-12-16 | 390 | 155 | 109 | |

Two things fall out of this. Weekends are much cheaper — a Saturday #1 would have
placed about fifth on the Friday — and the Christmas week is cheap in the same
way because the field is thin, not because the traffic is bad. The 2025-12-20
sample of six ranked products is the strongest evidence: fewer launches, less to
beat.

**Implication for us.** We are scheduled for **Wed 2026-12-23 00:01 PT**, which in
IST is **13:31 on 23 December**. Last year the same weekday carried a #1 at 458
points and a top-10 cutoff of 98. A realistic target on our day is **top 5
(~160 points)**; Product of the Day at ~350–460 is a stretch but not fantasy, and
it is a far better bet than the same effort on a random Tuesday.

A blog post ([signals.sh](https://signals.sh/blog/how-many-upvotes-to-hit-1-on-product-hunt-2026))
puts the Q1-2026 #1 threshold at "~1,000 net upvotes on Wednesday". The observed
number for the Wednesday we can check was 618 points. Points are not upvotes, so
the two are not directly comparable — prefer the observed figure and treat the
vendor's as an upper bound whose source is a launch-planning service.

## What the ranking actually weighs

- **Quality-weighted, not raw.** Votes from older, active, verified accounts count
  more; votes from fresh accounts count for little and coordinated voting gets a
  launch unfeatured. This is stated on PH's own help page and repeated by every
  practitioner source. Practical consequence: a message to 20 people who actually
  work with CUDA beats 200 strangers from a group chat.
- **Comments count.** PH's help page: "the leaderboard moves throughout the day
  based on upvotes, comments, time since launch, and other signals." Hence the
  first comment ending in a question rather than a request.
- **Sustained velocity is claimed to beat front-loading** (cited: "average upvotes
  per hour across the 20-hour window"). Treat as direction, not gospel — the same
  source sells launch-planning services.
- **Featured products average 620 points, non-featured 119; only ~19% of products
  ever get featured** (cited, 76,822-launch dataset). The badge is most of the
  distribution.

## What the good listings do

From [hackmamba's dev-tool guide](https://hackmamba.io/developer-marketing/how-to-launch-on-product-hunt/)
and PH's own guidance:

- **Gallery carries the explanation.** 1270×760, at least one, three or more
  recommended, one idea per frame, "show the product in use, not just your logo".
  The **first image is the feed and header image** — it is not a title slide.
- **The maker comment is the thread's seed.** ≤800 characters, three beats: what
  it does, why it exists, and a call to action that invites a reply. Personal
  voice; developer talking to developers.
- **A personal account must own the launch.** Company accounts cannot post, vote
  or comment, and new accounts have a waiting period before they can post.
- **There is no "Launch Now" button any more** — a launch is scheduled or saved as
  a draft, 12:01 AM PT, and each user can schedule at most two hunts a day.
- **Reply to everything, fast, all day.** The 20-hour window is the product.

## Against our own listing, as it stands

Read from the API today (launch `1371497`, status `scheduled`):

| Asset | State | Verdict |
|---|---|---|
| Tagline | `nvm for CUDA — switch toolkit versions in one command`, 53 chars | Good. The top-10 on a normal day is full of "X for Y" analogies and named-competitor framing; this is the same pattern |
| Description | 479 chars | At the practical limit, no room for more |
| Gallery | 6 × 1270×760, all `ready` | Meets the "three or more" bar; every card was re-rendered today so the install card no longer advertises `v0.1.0` and the wrong libc |
| Thumbnail | set | |
| Categories | **Command Line Tools only** | Thinnest field on the page. Worth adding `Developer Tools` / `Software Engineering` so we appear in more than one filter |
| Video | **none** | A 60-second capture of `doctor` → `install` → `nvcc --version` is the one asset type we are missing; video is `videoUrl`, still editable |
| `commentBody` | **empty** | The single biggest gap — 70% of winners have one, and it cannot be set by API. Paste [`first-comment-short.md`](first-comment-short.md) |
| Submission | `no_known_blockers`, no findings | |

## What we must not do

- **No vote rings, no "upvote my launch" messages, no paid upvotes.** Unfeaturing
  is the punishment and it is applied automatically.
- **No mass DMs.** The advice that keeps recurring is short, personal notes to
  people who would use the thing.
- **No requests for votes anywhere in the copy.** Asking for feedback and asking
  for a try is fine and is what the honest comments do.

## The day, in IST

| IST | PT | What |
|---|---|---|
| 13:30 | 00:01 | Launch is live. Confirm the listing, the install command and the site from a logged-out phone. Paste the first comment |
| 13:30–19:00 | 00:01–06:00 | Answer every comment; fix anything broken; personal notes to the CUDA people who already use it |
| 19:00–22:00 | 06:00–09:00 | European morning: the technical explanation post (reuse the long comment) |
| 22:00–01:00 | 09:00–12:00 | US morning, the heaviest window. Stay in the thread |
| 01:00–04:00 | 12:00–15:00 | Check the install actually works for strangers; answer the recurring questions once, publicly |
| 04:00–07:00 | 15:00–18:00 | Post one update naming what changed because of the feedback |
| 07:00–13:30 (+1) | 18:00–23:59 | Keep replying to the end of the window |

## Sources

Observed through `mcp_producthunt.get_product_leaderboard` and
`get_launch`: the point tables and the listing table above.

Cited: [PH help — during and after your launch](https://help.producthunt.com/en/articles/17734397-6-what-to-do-during-and-after-your-launch)
· [daily.dev dev-tool checklist](https://daily.dev/blog/product-hunt-launch-checklist-developer-tools/)
· [hackmamba dev-tool launch guide](https://hackmamba.io/developer-marketing/how-to-launch-on-product-hunt/)
· [signals.sh upvote thresholds](https://signals.sh/blog/how-many-upvotes-to-hit-1-on-product-hunt-2026)
· [gallery sizes and order](https://www.ultramock.io/blog/product-hunt-gallery-images)
· [76,822-launch dataset](https://medium.com/startup-insider-edge/what-76-822-product-hunt-launches-reveal-about-startup-success-2364130a0e96)

Raw scrapes are in `.firecrawl/` (gitignored) for the next person who wants to
re-read them rather than re-fetch.
