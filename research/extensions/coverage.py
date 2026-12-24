"""coverage.py <unpacked-dir> <probe-out-dir>: which chrome.* members each extension names literally in its code,
and which of those exist in WebKit, as enumerated from inside that same extension."""
import glob, json, os, re, sys
X, O = sys.argv[1:3]
# Chrome's extension namespaces (developer.chrome.com/docs/extensions/reference/api). Keeps "google.com" and types out.
NS = set("""action alarms bookmarks browserAction browsingData commands contentScripts contextMenus cookies debugger declarativeContent
declarativeNetRequest devtools dns downloads extension fontSettings gcm history i18n identity idle management notifications offscreen omnibox
pageCapture permissions power privacy proxy readingList runtime scripting search sessions sidePanel storage system tabCapture tabGroups tabs
topSites tts userScripts webNavigation webRequest windows""".split())
for e in ("ubol", "darkreader", "bitwarden", "violentmonkey", "sponsorblock", "ublock"):
    root = f"{X}/{e}" if e != "ublock" else f"{X}/ublock/uBlock0.chromium"
    d = json.loads(open(f"{O}/{e}.json").read().strip().splitlines()[-1])
    try: api = json.loads(d["api"])
    except Exception: print(e, "no API list:", str(d.get("api"))[:100]); continue
    used = set()
    for f in glob.glob(root + "/**/*.js", recursive=True):
        t = open(f, errors="ignore").read()
        used |= set(re.findall(r"\b(?:chrome|browser)\??\.([a-z]\w+)\??\.([a-zA-Z]\w+)", t))
    used = {(a, b) for a, b in used if a in NS and b[0].islower() and (a, b) not in {('runtime', 'lastError'), ('runtime', 'id')}}
    miss = sorted(f"{a}.{b}" for a, b in used if b not in api.get(a, []))
    print(f"{e:14} names {len(used):3}  present {len(used)-len(miss):3} ({100*(len(used)-len(miss))/max(1,len(used)):.0f}%)  missing: {', '.join(miss)}")
