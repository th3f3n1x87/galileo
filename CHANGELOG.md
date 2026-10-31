# Changelog

Formato: [Keep a Changelog](https://keepachangelog.com/it/1.1.0/). Versioni: [SemVer](https://semver.org/lang/it/).

## [Unreleased]

### Aggiunto
- Spostamento dei segnaposto con il mouse: in Proprietà spunta "Sposta con il mouse" (oppure "✏ Modifica sul globo" dal menu contestuale o dal balloon), poi trascina l'icona sul globo. Lo stesso comando attiva la modifica dei vertici di percorsi e poligoni.
- Selettore di icone per i segnaposto: oltre 90 icone standard (puntine, segnalini colorati, numeri e lettere, forme, luoghi, trasporti, natura), icona da file (copiata in `%APPDATA%\Galileo\data\icons` e inclusa nei KMZ esportati), icona da URL o puntina predefinita.
- `hotSpot` scritto per puntine e segnalini, così gli altri visualizzatori le ancorano come Galileo.

### Modificato
- Le maniglie di modifica si agganciano dal punto in cui inizia il trascinamento, mantengono l'offset del mouse e mostrano il cursore a mano.
- Il clic sulle icone usa la loro area reale (puntine e segnalini ancorati sulla punta).

### Corretto
- La modifica dello stile non cancella più gli elementi extra di `IconStyle` (per esempio `hotSpot`).

## [0.1.0] - 2026-10-30

Prima release.

### Aggiunto
- Globo 3D wgpu: LOD quadtree a errore in pixel, culling su frustum e orizzonte, precisione relativa all'occhio, reversed-Z, MSAA 4x, atmosfera, calotte polari.
- Terreno 3D da tile RGB (Terrarium, Mapbox/MapTiler RGB) con skirt ed esagerazione.
- Sorgenti tile configurabili (XYZ, TMS `{-y}`, WMTS REST, quadkey, sottodomini, chiavi API) e preset gratuiti (Esri, OSM, AWS Terrain).
- Loader multi-thread con priorità e cancellazione, cache su disco con limite di dimensione e pulizia LRU.
- Crate `galileo-kml`: parser e writer KML 2.2 tipizzati, KMZ con risorse, risoluzione di Style/StyleMap, preservazione degli elementi sconosciuti.
- Rendering KML: segnaposto (icone ed etichette), linee, poligoni con fori, estrusioni, MultiGeometry, gx:Track, GroundOverlay.
- Pannello Luoghi: I miei luoghi persistenti, luoghi temporanei, visibilità, drag & drop, cartelle, ordinamento, export KMZ/KML.
- Strumenti: segnaposto, percorso, poligono, righello (linea, percorso, poligono), editor proprietà con modifica vertici.
- Ricerca tramite Nominatim e parsing di coordinate (decimali, GMS, emisferi).
- Griglia lat/lon, bussola, salva immagine, barra di stato con coordinate e quota, statistiche F3.
- Workflow GitHub Actions solo manuali e script di release locale.

[Unreleased]: https://github.com/th3f3n1x87/galileo/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/th3f3n1x87/galileo/releases/tag/v0.1.0
