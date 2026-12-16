# Codex review — stage 2D (2.7 fixes and 2.8)

Read-only review by Codex CLI; Critical/High only. Fixes: see TASKS.md, "2D review fixes".

**5 High findings. No Critical findings.**

1. **High — `crates/planpaint-pdf-pdfium/src/worker/ffi.rs:159,247–251,574–586`** — Native resource exhaustion remains possible. Branching forms expand before traversal budgets apply. A few enormous text objects also pass the 10,000-object limit and exhaust memory before character counting. The 2.7 text fix is incomplete. **Fix:** Isolate page loading and text extraction in a memory- and time-limited subprocess.

2. **High — `crates/planpaint-vision/src/confidence.rs:120–121,194,341–349`** — Floating-point rounding suppresses valid proposals. At 100 DPI, `gap_max_cpt=4608` produces radius `31.999999999999996` instead of 32. Two 120×120 rooms connected through a 64-pixel opening in a four-pixel wall consequently form one core instead of two. The merged room becomes `Candidate`. **Fix:** Compare squared distances and component sizes using exact rational arithmetic with `u128`. Apply the same treatment to the fragment threshold.

3. **High — `crates/planpaint-vision/src/confidence.rs:399–424,474–497`** — Verification is quadratic. A 100-million-pixel serpentine chain of 10,000 rooms requires roughly a trillion pixel inspections in `first_core` alone, followed by repeated full-window allocations and floods. **Fix:** Record representatives during component extraction, reuse verification storage and impose a cumulative verification-work budget.

4. **High — `crates/planpaint-vision/src/confidence.rs:141–148,155–191`** — Assessment has no cumulative work limit. Alternating two-pixel diagonal free-space and ink bands on a 10,000×10,000 canvas produce approximately 167 billion bounding-box pixels. Separately, 500,000 kept regions and 400,000 words require 200 billion ownership checks. **Fix:** Aggregate descendants bottom-up, spatially index word centres and enforce a cumulative bounding-box budget.

5. **High — `crates/planpaint-vision/src/confidence.rs:161–171,255–256`; `crates/planpaint-vision/src/lib.rs:294–297,323–324`** — A permitted 200-million-pixel single-row region requires approximately 9.6 GB of EDT storage alone, allocated infallibly. At the raster API’s maximum width, `bbox[2] + 1` also overflows. **Fix:** Use saturating window expansion, checked working-memory budgets and fallible allocation before assessment.

Read-only review of `9547197` and `3b0550d`. Tests were not executed. No private PDFs accessed.