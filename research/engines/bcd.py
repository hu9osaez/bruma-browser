"""bcd.py <folder with bcd-*.json>: how many features of MDN each engine has, and which ones that sites lean on are missing."""
import collections
import json
import pathlib
import sys

ORDER = ['webkit', 'bruma', 'chromium', 'ardia', 'servo', 'ladybird', 'hemoglobin']
GROUPS = ['api', 'css', 'html', 'javascript', 'svg', 'mathml', 'webassembly']
NOTABLE = {
    'IndexedDB': 'api.IDBFactory', 'Service workers': 'api.ServiceWorkerContainer', 'WebRTC': 'api.RTCPeerConnection',
    'Cámara y micrófono': 'api.MediaDevices.getUserMedia', 'Compartir pantalla': 'api.MediaDevices.getDisplayMedia',
    'Video por partes (MSE)': 'api.MediaSource', 'Video protegido (EME)': 'api.MediaKeys', 'WebCodecs': 'api.VideoDecoder',
    'Web Audio': 'api.AudioContext', 'WebGL 2': 'api.WebGL2RenderingContext', 'WebGPU': 'api.GPU', 'Passkeys': 'api.PublicKeyCredential',
    'Push': 'api.PushManager', 'Notificaciones': 'api.Notification', 'Portapapeles': 'api.Clipboard', 'WebTransport': 'api.WebTransport',
    'Archivos del equipo': 'api.Window.showOpenFilePicker', 'Web Locks': 'api.LockManager', 'Selección y edición': 'api.InputEvent',
    'Popover': 'api.HTMLElement.popover', 'View transitions': 'api.Document.startViewTransition', 'Scroll-driven animations': 'api.ScrollTimeline',
    'CSS grid': 'css.properties.grid', 'Subgrid': 'css.properties.grid-template-columns.subgrid', 'Container queries': 'css.at-rules.container',
    'CSS :has()': 'css.selectors.has', 'Anchor positioning': 'css.properties.anchor-name', 'Masonry / grid lanes': 'css.properties.display.grid-lanes',
    'Temporal': 'javascript.builtins.Temporal', 'WebAssembly SIMD': 'webassembly.fixed-width-SIMD', 'WebAssembly GC': 'webassembly.garbage-collection',
    'Pantalla completa': 'api.Element.requestFullscreen', 'Picture in picture': 'api.HTMLVideoElement.requestPictureInPicture',
}


def has(result):
    """One place where it exists is enough: a window or some worker."""
    values = result.values()
    return True if True in values else False if False in values else None


def load(folder):
    engines = {}
    for name in ORDER:
        path = folder / f'bcd-{name}.json'
        if path.exists():
            engines[name] = {key: has(value) for key, value in json.loads(path.read_text())['results'].items()}
    return engines


def main():
    engines = load(pathlib.Path(sys.argv[1]))
    webkit, chromium = engines['webkit'], engines['chromium']
    both = [key for key in webkit if webkit[key] and chromium[key]]
    print('| motor | ' + ' | '.join(GROUPS) + ' | total | de lo que tienen WebKit y Chromium |')
    print('|---' * (len(GROUPS) + 3) + '|')
    total = collections.Counter(key.split('.')[0] for key in webkit)
    print('| pruebas | ' + ' | '.join(str(total[group]) for group in GROUPS) + f' | {len(webkit)} | {len(both)} |')
    for name, found in engines.items():
        count = collections.Counter(key.split('.')[0] for key, value in found.items() if value)
        share = 100 * sum(found.get(key) is True for key in both) / len(both)
        print(f'| {name} | ' + ' | '.join(str(count[group]) for group in GROUPS) + f' | {sum(count.values())} | {share:.1f}% |')
    print('\n| función | ' + ' | '.join(engines) + ' |')
    print('|---' * (len(engines) + 1) + '|')
    for label, key in NOTABLE.items():
        print(f'| {label} | ' + ' | '.join({True: 'sí', False: 'no', None: '?'}[found.get(key)] for found in engines.values()) + ' |')
    for name, found in engines.items():
        if name == 'chromium':
            continue
        missing = collections.Counter('.'.join(key.split('.')[:3 if key.startswith(('css', 'javascript')) else 2]) for key in chromium if chromium[key] and found.get(key) is False)
        print(f'\n{name}: le faltan {sum(missing.values())} que Chromium tiene. ' + ', '.join(f'{key} {count}' for key, count in missing.most_common(14)))
    own = sum(value is True and chromium.get(key) is False for key, value in webkit.items())
    print(f'\nWebKit tiene {own} que Chromium no.')


main()
