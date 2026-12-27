# Preserve offscreen extension HTML structure
Branch t3/fix-extension-clipboard-write • ask-on-risk • estimate 150 lines; local commits only.
Runner: Node extension tests, native pasteboard probe, Paper Desktop A/B file.
## Specs
S1. "Dale, implementa la solución general y verifica que funcione en Paper."
S2. "sin excepciones por extensión, sin modificar extensiones de terceros y sin debilitar las políticas de seguridad de WebKit."
S3. "Utiliza exclusivamente datos sintéticos en un entorno de prueba controlado."
## Tasks
- T1 S1–S3 inline, done 5eb29a7 (45 additions, 2 deletions): reproduce and test candidate serializations in WebKit. Baseline 2f9a192.
- T2 S1–S3 inline, done 50e90a6 (56 additions): implement, verify in Bruma and Paper. Delegate build and independent security verification (item 2).
## Log
L1. Dale, implementa la solución general y verifica que funcione en Paper.
L2. 2026-12-27. Previous native A/B: bare custom tag retained 9 properties, styled root retained only bold. Map delegated for fixture/build history. Prefer a small change before WebKit serialization over touching native pasteboard after copy; no new read/write authority. Review mode disabled globally.
L3. Baseline RED: the unit returned the bare fragment instead of a protected fragment; native Bruma added style on both synthetic tags. A meta, comment, space or empty sibling failed. A surrounding div took the added formatting and Paper imported all 9 properties and the frame. Keep this in the offscreen isolated world on bubbling copy, using the event store only. No parsing into the live DOM or native bridge.
L4. GREEN: unmodified Snapshot 0.4.13 offscreen.js in a synthetic MV3 fixture and a separate synthetic handler both produced bare markers inside a styled div on the native clipboard. Same success result on baseline and candidate, empty stderr. Standard div and attributed custom tag unchanged. A synthetic inline handler and script were removed from public HTML by WebKit. Paper Desktop file Bruma · Clipboard A/B: reference A and corrected D/E frames matched on all nine CSS properties; B was text only. No complete real-page capture or third-party edits.
L5. Risk: item 2 (clipboard trust boundary). Independent verification found no blocker. Added null event-store control. Signed offline release build, 43 extension tests, 36 Rust tests, 9 clipboard probes, JS syntax and diff checks passed. Separate disposable-login sentinel suite not run. RDD disabled/unmanaged for both commits. 103 authored changed lines excluding log. No installation or publication.
