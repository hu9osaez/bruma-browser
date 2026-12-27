# WebExtension clipboard policy

Run from the repository root with a bundled Bruma, the bench helper and the macOS WebKit SDK.
Set `BRUMA` to the executable if it is outside `build/Bruma.app`.

```sh
p=research/extensions/clipboard
scratch=$(mktemp -d)
cc -O2 -o build/disclaim bench/disclaim.c
export HOST="$scratch/host"
swiftc "$p/host.swift" -o "$HOST"
node --test "$p/probe.test.mjs"
node "$p/run.mjs" matrix
```

The matrix calls `clipboard.write` with a promise that never supplies data.
A rejection identifies an early failure. A pending promise at 300 ms does **not** prove a successful write.
The fixture starts each operation itself. The drivers read the results after the operation.
The host opens the popup document in an extension view, not a native popover.

## Observations on macOS 26.6.2

[Raw observations](observations.jsonl) cover Bruma b9d5986 and the standalone WebKit host.
All document calls recorded inactive user activation. Both runs at 0 and 1500 ms gave these results in both hosts.

| Manifest | Effective write | Popup | Content script | Page | Background worker |
| --- | --- | --- | --- | --- | --- |
| Required | Yes | Pending | NotAllowedError | NotAllowedError | No API |
| Optional, not granted | No | NotAllowedError | NotAllowedError | NotAllowedError | No API |
| Absent | No | NotAllowedError | NotAllowedError | NotAllowedError | No API |
| Required, withheld by control host only | No | NotAllowedError | NotAllowedError | NotAllowedError | No API |

Neither host reported a read grant. The popup reports extension permissions, not access by the content script.
Bruma intersects installed permissions with WebKit's known permissions in `Extensions::context`.
It uses separate web and extension configurations in `Extensions::new`.
The first Swift control reused the same configuration. Only that control left the granted content-script request pending.
Using separate configurations changed the result to rejection without changing the grant.
Changing the tab, delaying navigation, or changing the control's extension ID did not explain the difference.

This reproduces a policy rejection, not the original extension's call. There is no product patch or post-fix result.
[MDN documents the Safari distinction](https://developer.mozilla.org/en-US/docs/Mozilla/Add-ons/WebExtensions/Interact_with_the_clipboard).
[WebKit's source](https://github.com/WebKit/WebKit/blob/main/Source/WebCore/Modules/async-clipboard/Clipboard.cpp)
shows a shared early policy check for write and writeText on main. That source is not the installed SDK revision.
Keep tab and extension settings separate. A real click can supply activation, but changing a third-party extension
or relaxing page policy is outside this experiment.

## Single cases and other browsers

```sh
node "$p/run.mjs" probe webkit required content now auto
node "$p/run.mjs" probe bruma optional popup later click
node "$p/run.mjs" probe manual required content now auto
```

Choose `bruma`, `webkit` or `manual`, then `absent`, `optional` or `required`.
For `webkit` only, `withheld` keeps the required declaration but explicitly denies the grant.
Choose `page`, `content`, `popup` or `background`, then `now` or `later`, and `auto` or `click`.
For a click, press the fixture button yourself within ten seconds. Workers have no button.
A delay does not guarantee activation expires. Check the recorded value at the call.

Manual mode serves a temporary fixture until Ctrl+C. In an isolated browser profile, load the printed directory,
visit the printed test URL and open the extension popup. Inspect the JSON in the page and popup.
Use Chrome's unpacked extension loader or Safari's temporary extension support only where already authorized.
Neither browser was configured during this run. No activated cases were run.

## Real writes in a disposable GUI session only

The following commands **replace the system clipboard**. Never run them in a personal session.
Disable clipboard sharing in the disposable environment. Do not use Bruma's automation clipboard as the observer.
It uses a separate named pasteboard. The native observer checks the general pasteboard independently.

```sh
export BOARD="$scratch/board" DISPOSABLE_GUI=no-clipboard-sharing
swiftc "$p/board.swift" -o "$BOARD"
printf clipboard-fixture-only | pbcopy
node "$p/run.mjs" isolated-write bruma absent page now auto deny
node "$p/run.mjs" isolated-write bruma absent content now auto deny
node "$p/run.mjs" isolated-write bruma required popup now auto allow
```

Reseed before each successful write. Repeat with `webkit`. Only one context calls `writeText`.
An allowed write must resolve and leave the unique marker. A denial must reject with NotAllowedError
and preserve both the sentinel and its change count. The observer prints no clipboard content.
These real-write cases were not run. No disposable login with verified clipboard isolation was available.

## Offscreen HTML copy

The offscreen regression uses `execCommand('copy')`, not the Async Clipboard API above.
The ordinary test cancels the default action without setting any clipboard data.
It verifies the trusted event, command result, permission boundary and style cleanup.

```sh
node --test --test-name-pattern='^offscreen copy' tests/extensions.test.mjs
```

Only in the disposable GUI session described above, build and export `BOARD` and
set `DISPOSABLE_GUI` as shown there. The following command **replaces the system clipboard**.
The denied case must leave the sentinel unchanged. The granted case must leave the unique
marker in the native HTML type. Neither check depends on the return value of the command.

```sh
printf clipboard-fixture-only | pbcopy
BRUMA_TEST_OFFSCREEN_HTML=1 node --test --test-name-pattern='^offscreen copy' tests/extensions.test.mjs
```

### HTML format markers

Some applications look for a literal, attribute-free custom tag inside HTML.
On this Mac, WebKit put inherited styles on that tag when it was the outer
element. The extension reported success in both cases. The opt-in HTML test
above now checks the bare opening tag, the inner styled element and the marker.
Run the event-store controls without touching a pasteboard:

```sh
node --test research/extensions/clipboard/*.test.mjs
```

The isolated offscreen script handles a trusted, canceled copy as it bubbles
to the window. It reads only the outgoing event data, not the system clipboard.
For an unadorned lowercase hyphenated tag with a matching final close, it gives
WebKit an outer div to style. The div uses `display: table` so a leading
empty line does not split the marker from its contents in the cases below.
WebKit still sanitizes the whole fragment. No
permission, native write, or extension-specific rule is involved.

Manual check (2026-12-27): use a synthetic offscreen document with a selected
editable space and a document copy handler setting only text/html. Paste into
a blank Paper Desktop canvas using Edit → Paste. Compare the tree and computed
styles, not just the text or promise. The test contained a flex div (width 180,
gap 11, padding 14, radius 9, background rgb(12,34,56)) and a span (19px, weight
700, color rgb(210,35,65)) inside a bare x-paper-html tag.

| Input | Native marker | Paper result |
| --- | --- | --- |
| Unmodified reference HTML | Bare | Frame + Text, 9/9 properties |
| Baseline WebKit HTML | Styled | Text only, 1/9 (weight) |
| Outer div prototype | Bare inside div | Frame + Text, 9/9 |
| Fixed Bruma, synthetic extension | Bare inside div | Frame + Text, 9/9 |
| Fixed Bruma, unchanged Snapshot 0.4.13 offscreen script in fixture | Bare inside div | Frame + Text, 9/9 |

The reference and baseline were replays of public HTML. The last two pastes
used the actual WebKit clipboard. This does not test page capture or arbitrary
CSS. Consumers that require a marker at byte zero may still reject the outer
div. A handler stopping propagation or writing later on window is not covered.
Ordinary HTML, attributed roots, and the asynchronous Clipboard API are not
targeted.

### Leading empty block

The native offscreen fixture starts the marked fragment with an empty div
of height 20px, followed by a padded block with the unique token. On the
previous build (6d1ba54), the outgoing data contained the marker, but the
public HTML started with an Apple interchange newline and lost the marker.
Adding a second ordinary div did not help. A table formatting context kept
both the spacer and the marker without adding text. Avoid setting a wrapper
width: WebKit resolved 100% to 784px in the test.

With the same synthetic input and Snapshot 0.4.13 offscreen handler,
Paper Desktop imported a single Text layer before the change. Afterward it
imported a 260px column frame with a 20px spacer and editable 19px bold text.
The 16px padding, 12px gap, 14px radius and both colors matched the source.
An independent `design-fragment` probe retained its original marker with
and without the spacer. This does not establish which element triggered the
reported site failure. A subtree using `content-visibility: auto` still lost
its synthetic text in both builds. Consumers rendering the wrapper itself
may lay out the table differently from a normal block.
