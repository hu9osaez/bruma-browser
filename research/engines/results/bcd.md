| motor | api | css | html | javascript | svg | mathml | webassembly | total | de lo que tienen WebKit y Chromium |
|---|---|---|---|---|---|---|---|---|---|
| pruebas | 10250 | 5244 | 613 | 1299 | 63 | 31 | 60 | 17560 | 10624 |
| webkit | 6355 | 2996 | 536 | 984 | 63 | 30 | 52 | 11016 | 100.0% |
| bruma | 6401 | 2996 | 536 | 984 | 63 | 30 | 52 | 11062 | 100.0% |
| chromium | 8133 | 3448 | 550 | 1254 | 63 | 30 | 57 | 13535 | 100.0% |
| ardia | 8037 | 3448 | 550 | 1254 | 63 | 30 | 57 | 13439 | 99.8% |
| servo | 3551 | 1990 | 415 | 1239 | 20 | 0 | 56 | 7271 | 60.7% |
| ladybird | 5816 | 3366 | 540 | 1252 | 62 | 30 | 50 | 11116 | 91.3% |
| hemoglobin | 5438 | 3305 | 537 | 1258 | 63 | 30 | 56 | 10687 | 88.9% |

| función | webkit | bruma | chromium | ardia | servo | ladybird | hemoglobin |
|---|---|---|---|---|---|---|---|
| IndexedDB | sí | sí | sí | sí | no | sí | sí |
| Service workers | sí | sí | sí | sí | no | sí | sí |
| WebRTC | sí | sí | sí | sí | no | sí | no |
| Cámara y micrófono | no | sí | sí | sí | no | sí | no |
| Compartir pantalla | no | sí | sí | sí | no | no | no |
| Video por partes (MSE) | sí | sí | sí | sí | no | sí | sí |
| Video protegido (EME) | sí | sí | sí | sí | no | no | no |
| WebCodecs | sí | sí | sí | sí | no | no | no |
| Web Audio | sí | sí | sí | sí | sí | sí | sí |
| WebGL 2 | sí | sí | sí | sí | no | sí | sí |
| WebGPU | sí | sí | sí | sí | no | no | no |
| Passkeys | sí | sí | sí | sí | no | sí | no |
| Push | no | no | sí | sí | no | no | no |
| Notificaciones | sí | sí | sí | sí | no | sí | sí |
| Portapapeles | sí | sí | sí | sí | no | sí | sí |
| WebTransport | sí | sí | sí | sí | no | no | no |
| Archivos del equipo | no | no | sí | sí | no | no | no |
| Web Locks | sí | sí | sí | sí | no | sí | sí |
| Selección y edición | sí | sí | sí | sí | sí | sí | sí |
| Popover | sí | sí | sí | sí | sí | sí | sí |
| View transitions | sí | sí | sí | sí | no | no | sí |
| Scroll-driven animations | sí | sí | sí | sí | no | sí | sí |
| CSS grid | sí | sí | sí | sí | sí | sí | sí |
| Subgrid | sí | sí | sí | sí | no | sí | sí |
| Container queries | ? | ? | sí | sí | no | sí | sí |
| CSS :has() | sí | sí | sí | sí | no | sí | sí |
| Anchor positioning | sí | sí | sí | sí | no | sí | sí |
| Masonry / grid lanes | sí | sí | no | no | no | sí | no |
| Temporal | no | no | sí | sí | sí | sí | sí |
| WebAssembly SIMD | sí | sí | sí | sí | sí | sí | sí |
| WebAssembly GC | sí | sí | sí | sí | sí | sí | sí |
| Pantalla completa | no | sí | sí | sí | sí | sí | sí |
| Picture in picture | sí | sí | sí | sí | no | sí | sí |

webkit: le faltan 2819 que Chromium tiene. javascript.builtins.Temporal 240, api.XRSession 34, api.Element 33, api.USBDevice 33, api.Navigator 32, api.Window 23, api.MediaStreamTrack 22, api.Observable 22, api.Document 21, api.EditContext 18, css.properties.row-rule 16, css.properties.rule 16, css.types.attr 16, api.HTMLCanvasElement 15

bruma: le faltan 2776 que Chromium tiene. javascript.builtins.Temporal 240, api.XRSession 34, api.USBDevice 33, api.Navigator 31, api.Element 29, api.Window 23, api.Observable 22, api.EditContext 18, api.Document 16, css.properties.row-rule 16, css.properties.rule 16, css.types.attr 16, api.HTMLCanvasElement 15, api.Summarizer 15

ardia: le faltan 90 que Chromium tiene. api.SpeechRecognition 26, api.Summarizer 15, api.LanguageModel 12, api.Translator 10, api.LanguageDetector 8, api.DigitalCredential 5, api.SpeechRecognitionErrorEvent 4, api.Document 2, api.OTPCredential 2, api.HTMLIFrameElement 1, api.Navigator 1, api.SpeechGrammarList 1, api.SpeechRecognitionEvent 1, api.XMLHttpRequest 1

servo: le faltan 6284 que Chromium tiene. api.WebGL2RenderingContext 234, html.elements 130, api.OffscreenCanvasRenderingContext2D 74, api.CSSPositionTryDescriptors 71, api.RTCPeerConnection 66, api.CSS 65, css.properties.position-try-fallbacks 58, css.properties.position-try 57, css.properties.position-area 52, api.ElementInternals 51, api.Element 50, api.Navigator 50, api.Document 46, svg.elements 43

ladybird: le faltan 2594 que Chromium tiene. api.GPUSupportedLimits 37, api.Navigator 37, api.XRSession 34, api.USBDevice 33, api.GPUDevice 27, api.GPURenderPassEncoder 24, api.Observable 22, api.Window 22, api.MediaRecorder 21, api.WGSLLanguageFeatures 21, api.Document 20, api.WebTransport 20, api.VideoFrame 19, api.EditContext 18

hemoglobin: le faltan 2857 que Chromium tiene. api.CSSPositionTryDescriptors 71, api.RTCPeerConnection 66, api.MediaStreamTrack 38, api.GPUSupportedLimits 37, api.Navigator 37, api.XRSession 34, api.USBDevice 33, api.GPUDevice 27, api.SpeechRecognition 26, api.Document 24, api.Window 24, api.GPURenderPassEncoder 24, api.RTCDataChannel 23, api.Observable 22

WebKit tiene 388 que Chromium no.
