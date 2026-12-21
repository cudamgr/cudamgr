# Launch schedule. Wednesday 23 December 2026, 00:01 PT

Listing 1371497 · *Command Line Tools* · free · "nvm for CUDA – switch toolkit
versions in one command"

Times are **PT** with **IST** alongside, since the maker is in IST and the two
are 13.5 hours apart in the useful direction: 00:01 PT is 13:31 IST, so the
entire launch day is an afternoon-then-next-morning rather than an all-nighter.

---

## T−24 hours (Tue 22 Dec)

| Time | Task |
|---|---|
| Any | **Go/no-go gate, run 20 Dec, verdict GO: see [`docs/audits/go-no-go.md`](../docs/audits/go-no-go.md).** `curl -s https://api.github.com/repos/cudamgr/cudamgr/releases/latest \| grep tag_name` must report the same version as `CHANGELOG.md`'s newest entry (at the 21 Dec run: `v0.6.21`). The maker comment and the installer must name the same version, or the comment promises a build the script will not install. Re-check on the morning of the launch with `./scripts/check-launch.sh`, which runs all four comparisons at once and exits non-zero on a mismatch. Releases move, this line does not. |
| Any | **Upload the video.** [`launch/youtube-upload.md`](youtube-upload.md) has the title, description, tags and settings, all measured. Then set `videoUrl` on listing `1371497`, empty, and the field is the difference between a launch that converts and one that looks abandoned. |
| Any | `curl -fsSL …/install.sh \| sh` on a **clean VM** with no Rust and no CUDA. Then run `cudamgr --version`. If this fails, postpone. Already passed on `0.6.4` and again on `0.6.21` in an empty `HOME` with the binary landing in `~/.local/bin`; this row is the second pair of eyes, on a machine that is not this one. |
| Any | Run `install 12.6 --minimal`, `pin`, `env`, `current`, `uninstall` end to end and screen-record it, even if only as a fallback clip. |
| Any | Ask the Product Hunt listing to be re-checked: gallery order, video, tagline, the URL, and that the install command in the description is the current one. |
| Any | Stage `first-comment.md` in a text file. Do not retype it live. |
| Any | Save three paste-ready assets: `install.sh` output, `assets/gallery/01-doctor.png`, a one-line `uninstall` cleanup answer. |
| Any | Set a phone alarm for **23:45 PT / 13:15 IST**, fifteen minutes before the listing goes live. Missing the first hour is the most expensive mistake available. |

**Also decide tonight:** if the clean-VM install fails and cannot be fixed by
midnight, **reschedule**. A launch with a broken install command costs more than
a launch two weeks late, because the people who bounce do not come back.

---

## T−15 minutes (23:45 PT / 13:16 IST)

- [ ] Listing preview loaded in one tab, `first-comment.md` in another.
- [ ] Phone on charge, notifications on, water and food in reach. You are here
      for six hours.
- [ ] Logged in as the maker account, not a second account.
- [ ] Terminal open with the demo commands ready to re-run if asked.

---

## Launch day, hour by hour

| PT | IST | What you do |
|---|---|---|
| **00:01** | 13:31 | Listing goes live. **Paste the first comment immediately**, before reading anything. |
| **00:10** | 13:40 | Verify the page as a logged-out visitor: gallery loads in order, video plays muted, install command is copy-pasteable, link resolves. Screenshot what you see. |
| **00:30** | 14:00 | First reply sweep. Answer everything, however small. Do not paste the install command again unless asked. |
| **01:00** | 14:30 | Post the thread on X? **No.** X and HN are for the 24th. Today is Product Hunt only. |
| **02:00** | 15:30 | Second sweep. Reply within 30 minutes from here on. |
| **03:00** | 16:30 | Check the ranking page. If you are outside the top ten on the day, do not panic, it reflects when the US wakes up, not the product. |
| **04:00** | 17:30 | Sweep. This is when the first substantive technical questions arrive. Answer them with numbers. |
| **05:00** | 18:30 | Sweep. Post one comment of your own with something genuinely new, e.g. the `0444` read-only `LICENSE` bug from `CHANGELOG.md`. It is the most interesting thing you can say about the code. |
| **06:00** | 19:30 | **Six hours done.** The obligation is met. Note any recurring question verbatim in a file, that list is your roadmap for the week. |
| **09:00** | 22:30 | Short sweep. Triage anything that looks like a real bug. |
| **12:00** | 01:30 (+1d) | US morning. Highest-traffic window. Be awake if you can, sweep if you cannot. |
| **15:00** | 04:30 | Asleep is fine. Reply on waking. |
| **18:00** | 07:30 | Full sweep with coffee. US end-of-day is the second-biggest spike. |
| **21:00** | 10:30 | Sweep. |
| **23:59** | 13:29 | Window closes. Screenshot the final position and every comment. Then stop. |

### Between sweeps

- Reply to comments **in order**. Nobody minds slow; everybody notices ignored.
- **Never** ask for upvotes, in a comment or a DM. Terms violation, and the
  comment section notices.
- If someone reports a bug: reproduce it, say what you found, and give a
  timeframe you will actually meet. "Known, fixing Thursday" beats "looking
  into it".
- If someone is wrong about how CUDA works, correct the *claim*, not the person,
  and link the release notes.

---

## 7-day follow-up

The launch is one day; the week after it is where the installs actually come
from. **One channel per day**, never two on the same day.

| Date | Channel | Notes |
|---|---|---|
| **Thu 24 Dec** | **Hacker News** (`Show HN`, `LAUNCH.md` → `hacker-news.md`) | Post ~06:00 PT / 19:30 IST so the US morning catches it. Title option 1. Empty `url` field, link in body. |
| **Thu 24 Dec** | **X thread** (`x-thread.md`) | Same day is fine, different audience, and the thread links to the HN post rather than competing with it. |
| **Fri 25 Dec** | **Nothing** | Christmas Day. Monitor replies only. Anything you publish today is read by nobody and looks like you were told to publish it. |
| **Sat 26 Dec** | **dev.to** (`devto-article.md`) | Evergreen, indexed, and gives every later reply something to link to instead of re-explaining. |
| **Sat 26 Dec** | **r/cuda** (`reddit.md` §3) | Small, technical, forgiving of a tool post if the internals are real. Ask for corrections on the component table. |
| **Sun 27 Dec** | **r/rust** (`reddit.md` §4) | Weekend is good for a technical post. Lead with the bug, not the tool. |
| **Mon 28 Dec** | **r/LocalLLaMA** (`reddit.md` §1) | Weekday morning US. Post as a guide. Only link the tool in a reply if asked. |
| **Tue 29 Dec** | **Cut a patch release** if the week produced a real bug | Ship the fixes people reported. This is the single strongest signal that the launch was not a one-off. |
| **Tue 29 Dec** | Newsletter slots (`LAUNCH.md` item 11) | Confirm rates before paying; one slot, judge on installs. |
| **Wed 30 Dec** | **r/MachineLearning** (`reddit.md` §2) | `[P]` prefix, disclosure first line. Strictest of the four; read the sidebar again before posting. |
| **Wed 30 Dec** | **Retro** | Write down: the recurring questions, the top three complaints, and which channel drove installs. That document is more valuable than the launch. |

---

## What success actually looks like

Niche developer CLIs on Product Hunt, pulled from the API in `LAUNCH.md`:

| Product | Points |
|---|---|
| Kilo Code | 474 |
| DepsHub | 346 |
| pkgx | 293 |
| Docker | 277 |
| Glasskube | 250 |
| Claude Code | 169 |
| NixOS | 78 |
| Yarn | 68 |

**100–250 points is a normal, respectable result** for a tool like this, and it
is enough to be featured. Being featured is the goal; the top-five badge is a
bonus.

Two honest caveats:

1. **The date is in Christmas week.** A lot of developers are simply offline, and
   no scheduling model fixes that. The same listing on a Tuesday in January would
   very likely do better. If the listing can still be moved, that is worth
   weighing against the work already scheduled around the 23rd.
2. **Points are not the outcome.** The outcome is installs that survive the week
   and one issue report that tells you what to build next. A featured launch with
   forty installs and a broken `uninstall` is a worse week than an eighth-place
   launch with a hundred working installs.

---

## Do not

- Launch on the 23rd *and* post to Hacker News the same day.
- Publish on Christmas Day.
- Ask for upvotes anywhere, ever.
- Argue with a critical comment. Answer it once, factually, and move on.
- Rewrite the README mid-launch. Someone will be reading it while you do.
- Tag a release during the launch window. Freeze `main` for the day; if a fix is
  urgent, cut it on the 29th.
- Let anyone edit the limits paragraph out of the first comment to "make it
  sound more positive". It is the most credible thing on the page.
