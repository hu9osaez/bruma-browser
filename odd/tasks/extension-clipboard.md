# WebExtension clipboard diagnosis
Branch t3/fix-extension-clipboard-write. Baseline b9d5986. Delivery ask-on-risk. Estimate 380 authored lines.
Node tests, isolated Bruma automation and Swift WebKit control. Only run actual writes in a disposable GUI session.

## Specs

S1

> Investiga y corrige las incompatibilidades de escritura al portapapeles de las WebExtensions en Bruma mediante diagnóstico diferencial y evidencia experimental.
>
> **No presupongas que el defecto está en Bruma ni que conceder permisos adicionales constituye la solución.**

S2

> ### 1. Reproducción y aislamiento
>
> Construye una extensión mínima, independiente de extensiones comerciales, que permita controlar individualmente las siguientes variables:
>
> - Presencia y concesión efectiva de `clipboardWrite`.
> - Contexto de ejecución: popup, content script y background, cuando la API esté disponible.
> - Presencia o ausencia de activación transitoria del usuario.
> - Escritura inmediata y diferida mediante la Async Clipboard API.
>
> Ejecuta los escenarios relevantes en Bruma y compáralos con Safari, Chrome y un host mínimo de WebKit sin la capa de integración de Bruma. Reutiliza la infraestructura experimental existente cuando corresponda.

S3

> ### 2. Determinación de la causa raíz
>
> Reconstruye el recorrido completo desde la declaración del permiso hasta la escritura efectiva en el portapapeles.
>
> Registra los permisos solicitados y concedidos, el contexto de ejecución, la disponibilidad de la API, el estado de activación, las excepciones originales y el resultado observable.
>
> Identifica el primer punto de divergencia entre el comportamiento esperado y el observado. Distingue entre defectos de integración, restricciones deliberadas de seguridad y limitaciones del motor.
>
> No consideres automáticamente el comportamiento de Chrome como el contrato correcto.

S4

> ### 3. Experimentación y solución
>
> Para cada decisión técnica que pueda resolverse experimentalmente, construye el prototipo mínimo necesario, compara los resultados y recomienda la alternativa respaldada por evidencia.
>
> Reserva para mí únicamente aquellas decisiones de producto o preferencias que los experimentos no puedan resolver.
>
> Si el defecto pertenece a Bruma, implementa la corrección general en la capa responsable, preservando los límites de seguridad existentes.
>
> No introduzcas:
>
> - Excepciones por identificador de extensión.
> - Modificaciones de extensiones de terceros.
> - Concesiones globales o implícitas de permisos adicionales.
> - Simulación artificial de gestos del usuario.
> - Mecanismos que eludan las restricciones de seguridad de WebKit.
>
> Si la limitación pertenece al motor y no existe una solución compatible con estas restricciones, demuéstralo y documenta las alternativas y sus consecuencias antes de ampliar el alcance.

S5

> ### 4. Verificación y criterios de aceptación
>
> Incorpora pruebas de regresión que demuestren:
>
> - El fallo reproducible antes de la corrección y su resolución posterior.
> - La escritura efectiva del contenido esperado, comprobada independientemente de la promesa JavaScript.
> - La preservación del contenido anterior ante operaciones rechazadas.
> - La continuidad de las restricciones para páginas web y extensiones no autorizadas.
> - La ausencia de ampliación de permisos de lectura.
>
> Utiliza exclusivamente datos sintéticos en un entorno de prueba controlado.
>
> Entrega la causa raíz demostrada, la matriz de resultados antes y después, la justificación de la solución seleccionada y las limitaciones residuales. Distingue explícitamente los resultados comprobados de las hipótesis y las pruebas que no pudieron ejecutarse.

## Tasks

- T1 S1-S3, S5 partial, def8119. Inline fixture and driver, delegated independent WebKit control and offline build. 14 policy rows. Safari, Chrome and activated cases outstanding.
- T2 S1, S3-S5 partial, def8119. Inline differential tests. No product divergence on matched controls. Real writes and original symptom not verified.

## Log

L1. $pstack:poteto-mode

> Investiga y corrige las incompatibilidades de escritura al portapapeles de las WebExtensions en Bruma mediante diagnóstico diferencial y evidencia experimental.
>
> **No presupongas que el defecto está en Bruma ni que conceder permisos adicionales constituye la solución.**
>
> ### 1. Reproducción y aislamiento
>
> Construye una extensión mínima, independiente de extensiones comerciales, que permita controlar individualmente las siguientes variables:
>
> - Presencia y concesión efectiva de `clipboardWrite`.
> - Contexto de ejecución: popup, content script y background, cuando la API esté disponible.
> - Presencia o ausencia de activación transitoria del usuario.
> - Escritura inmediata y diferida mediante la Async Clipboard API.
>
> Ejecuta los escenarios relevantes en Bruma y compáralos con Safari, Chrome y un host mínimo de WebKit sin la capa de integración de Bruma. Reutiliza la infraestructura experimental existente cuando corresponda.
>
> ### 2. Determinación de la causa raíz
>
> Reconstruye el recorrido completo desde la declaración del permiso hasta la escritura efectiva en el portapapeles.
>
> Registra los permisos solicitados y concedidos, el contexto de ejecución, la disponibilidad de la API, el estado de activación, las excepciones originales y el resultado observable.
>
> Identifica el primer punto de divergencia entre el comportamiento esperado y el observado. Distingue entre defectos de integración, restricciones deliberadas de seguridad y limitaciones del motor.
>
> No consideres automáticamente el comportamiento de Chrome como el contrato correcto.
>
> ### 3. Experimentación y solución
>
> Para cada decisión técnica que pueda resolverse experimentalmente, construye el prototipo mínimo necesario, compara los resultados y recomienda la alternativa respaldada por evidencia.
>
> Reserva para mí únicamente aquellas decisiones de producto o preferencias que los experimentos no puedan resolver.
>
> Si el defecto pertenece a Bruma, implementa la corrección general en la capa responsable, preservando los límites de seguridad existentes.
>
> No introduzcas:
>
> - Excepciones por identificador de extensión.
> - Modificaciones de extensiones de terceros.
> - Concesiones globales o implícitas de permisos adicionales.
> - Simulación artificial de gestos del usuario.
> - Mecanismos que eludan las restricciones de seguridad de WebKit.
>
> Si la limitación pertenece al motor y no existe una solución compatible con estas restricciones, demuéstralo y documenta las alternativas y sus consecuencias antes de ampliar el alcance.
>
> ### 4. Verificación y criterios de aceptación
>
> Incorpora pruebas de regresión que demuestren:
>
> - El fallo reproducible antes de la corrección y su resolución posterior.
> - La escritura efectiva del contenido esperado, comprobada independientemente de la promesa JavaScript.
> - La preservación del contenido anterior ante operaciones rechazadas.
> - La continuidad de las restricciones para páginas web y extensiones no autorizadas.
> - La ausencia de ampliación de permisos de lectura.
>
> Utiliza exclusivamente datos sintéticos en un entorno de prueba controlado.
>
> Entrega la causa raíz demostrada, la matriz de resultados antes y después, la justificación de la solución seleccionada y las limitaciones residuales. Distingue explícitamente los resultados comprobados de las hipótesis y las pruebas que no pudieron ejecutarse.

L2. 2026-12-27: Sí, dale con gpt-6.3-astra.
L3. The automated Bruma pasteboard is private. The browser API may use the system pasteboard. Never use the former as proof of the latter. Prefer read-only permission inspection and an unresolved ClipboardItem for policy checks here. Never infer a successful write from a pending operation.
L4. 2026-12-27. Baseline built offline. The first Swift popup timed out. Loading the worker and reporting permission and message errors produced a complete run. The first host reused the extension web configuration for the regular tab. Its content script stayed pending with the grant. Replacing the user content controller, changing the extension identity, storage and user agent did not reproduce Bruma's rejection. Neither existing-tab navigation nor waiting before navigation changed Bruma. Separating web configurations in the control matched Bruma.
L5. Risk: item 2 (permission grants in an isolated test host only). RDD disabled globally. Independent verification found that absent declarations could masquerade as optional. Observed RED: Missing expected exception. Added declaration checks and a withheld-grant control. Recheck passed. Node 6/6, existing extensions suite 41/41, matrix 14/14. See research/extensions/clipboard/observations.jsonl. No production changes. 504 authored lines excluding generated rows and this log. One experiment kept together.
L6. The matched runs had no document focus or activation. No physical click, personal browser profile change or real write. Recheck in a disposable GUI session with clipboard sharing disabled and permitted Safari and Chrome test profiles. Compare a real click to delayed execution. No correction is justified by current evidence. No post-fix run.
