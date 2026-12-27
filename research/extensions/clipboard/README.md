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

The offscreen path uses `execCommand('copy')`, not the Async Clipboard API above.
An extension selects a space in a hidden document and its `copy` handler
supplies `text/html`. Chrome writes that string to the pasteboard as it is,
after `<meta charset='utf-8'>`. WebKit sanitizes it first: it parses the
string in a staging page of 800×600, adds inherited styles to the outer
element, replaces each percentage with the pixels computed there, and removes
comments and handlers. Importers that expect the string of the extension
then get something else.

Bruma does not give that HTML to WebKit. The isolated script of the offscreen
document handles a trusted, canceled copy as it bubbles to the window. It
reads `text/html` and `text/plain` from the outgoing event, clears the event,
and sends both to Bruma. With no data left WebKit writes nothing. Bruma checks
that the message comes from the main frame of the offscreen document of an
extension with `clipboardWrite`, and writes the HTML as Chrome does. Types
other than those two are dropped, and half of a pair of UTF-16 becomes U+FFFD.
A copy without HTML stays with WebKit, and so does one whose handler stops
the event before the window. Data that a later listener on the window adds
still goes through WebKit, which then writes after Bruma. The Async Clipboard
API, pop-ups and content scripts are not covered.

This removes WebKit's sanitizer from this path only. Scripts and handlers in
that HTML reach other apps, as they do from Chrome.

```sh
node --test --test-name-pattern='^offscreen copy' tests/extensions.test.mjs
node --test research/extensions/clipboard/*.test.mjs
```

The first command checks the trusted event, the permission boundary, the
style cleanup and the exact string that other apps would get. An automated
run has a pasteboard of its own, so it never touches the one of the Mac.
The second models only the event store and the message.

### Measured with Snapshot 0.4.13 (2026-12-27)

A synthetic page with a 170px sidebar and Poppins as a web font. Each item is
`display: flex; width: 100%` and measures 154px in the page. The unchanged
extension captured the sidebar in an automated run of each build.

| Build | HTML for other apps | Items |
| --- | --- | --- |
| 968838a, WebKit writes | 16,860 characters, 0 percentages | `width: 114px` |
| This change, Bruma writes | 32,581 characters, 18 percentages | `width: 100%`, as captured |

The second is the capture plus the charset prefix. The first also carried the
`display: table` wrapper that kept the marker of the format, which this
change removes. The picker of Snapshot waits for a click in a window with no
focus, then takes a hover and a second click.

### Manual check in another app

Launch with `clipboard: true` to copy to the pasteboard of the Mac, as in a
person's run. It **replaces the system clipboard**.

```js
const app = await launch({ extensions: temporary('copy'), clipboard: true }, 'about:blank');
```

Paste with Edit → Paste. Compare the tree and the computed styles, not only
the text.
