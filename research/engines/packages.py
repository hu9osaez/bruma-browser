"""packages.py <folder>: the official Chrome (.crx) and Firefox (.xpi) package of each extension, and the first one unpacked."""
import io
import json
import pathlib
import shutil
import sys
import urllib.request
import zipfile

CHROME = 'https://clients2.google.com/service/update2/crx?response=redirect&prodversion=159.0&acceptformat=crx3&x=id%3D{}%26uc'
FIREFOX = 'https://addons.mozilla.org/api/v5/addons/addon/{}/'
# The store no longer has the classic one, which is Manifest V2.
UBLOCK = 'https://github.com/gorhill/uBlock/releases/download/1.78.2/uBlock0_1.78.2.chromium.zip'
LIST = {  # name: (Chrome Web Store, addons.mozilla.org)
    'ubol': ('ddkjiahejlhfcafbddmgiahcphecmpfh', None), 'ublock': (UBLOCK, 'ublock-origin'),
    'darkreader': ('eimadpbcbfnmbkopoojfekhnkhdbieeh', 'darkreader'), 'bitwarden': ('nngceckbapebfimnlniiiahkandclblb', 'bitwarden-password-manager'),
    'sponsorblock': ('mnjggcdmjocbbbhaepdhchncahnbgone', 'sponsorblock'), 'violentmonkey': ('jinjaccalgkegednnccohejagnlnfdag', 'violentmonkey'),
    'tampermonkey': ('dhdgffkkebhmkfjojejmpbldmpobfkfo', 'tampermonkey'), 'stylus': ('clngdbkpkpeebahjckkjfobafhncgmne', 'styl-us'),
    'vimium': ('dbepggeogbaibhgnhhndojpepiihcmeb', 'vimium-ff'), 'refined-github': ('hlepfoohegkhhmjieoechaddaejaokhf', 'refined-github-'),
    'onetab': ('chphlpgkkbolifaimnlloiipkdnihall', 'onetab'), 'jsonvue': ('chklaanhfefbnpoihckbnefhakgolnmc', None),
    'cookies': ('edibdbjcniadpccecjdfdjjppcpchdlm', 'istilldontcareaboutcookies'), 'translate': ('aapbdbdomjkkjkaonfhkkikfgjllcleb', None),
    'protonpass': ('ghmbeldphafepmbegfdlkpapadhbakde', 'proton-pass'), 'dislike': ('gebbhagfogifgggkldgodflihgfeippi', 'return-youtube-dislikes'),
}


def get(url):
    if not url.startswith('https://'):
        raise ValueError(url)
    request = urllib.request.Request(url, headers={'user-agent': 'Mozilla/5.0'})
    with urllib.request.urlopen(request, timeout=90) as answer:  # noqa: S310
        return answer.read()


def for_chrome(source):
    return get(source if source.startswith('https://') else CHROME.format(source))


def for_firefox(slug):
    return get(json.loads(get(FIREFOX.format(slug)))['current_version']['file']['url'])


def unpack(package, folder):
    """The folder that has the manifest, without the signature of the store."""
    shutil.rmtree(folder, ignore_errors=True)
    package.extractall(folder)
    shutil.rmtree(folder / '_metadata', ignore_errors=True)
    if not (folder / 'manifest.json').exists():
        inner = next(folder.glob('*/manifest.json')).parent
        inner.rename(folder.with_suffix('.inner'))
        shutil.rmtree(folder)
        folder.with_suffix('.inner').rename(folder)


def save(out, name, kind, data):
    (out / f'{name}.{kind}').write_bytes(data)
    package = zipfile.ZipFile(io.BytesIO(data))
    where = next(entry for entry in package.namelist() if entry.count('/') < 2 and entry.endswith('manifest.json'))
    manifest = json.loads(package.read(where).decode('utf-8-sig'))
    if kind == 'crx':
        unpack(package, out / name)
    background = sorted(manifest.get('background') or {})
    print(name, kind, manifest['version'], f"MV{manifest['manifest_version']}", background, len(data))


def main():
    out = pathlib.Path(sys.argv[1])
    out.mkdir(parents=True, exist_ok=True)
    for name, (chrome, firefox) in LIST.items():
        save(out, name, 'crx', for_chrome(chrome))
        if firefox:
            save(out, name, 'xpi', for_firefox(firefox))


main()
