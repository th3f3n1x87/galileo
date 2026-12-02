# Changelog

Formato: [Keep a Changelog](https://keepachangelog.com/it/1.1.0/). Versioni: [SemVer](https://semver.org/lang/it/).

## [Unreleased]

### Modificato
- **Dati portabili**: impostazioni (con le chiavi API), I miei luoghi, icone, cache e stato della finestra sono in `galileo-data` accanto all'eseguibile (nella radice del repository con `cargo run`), esclusa da git. `GALILEO_HOME` sceglie un'altra cartella. Se la cartella non è scrivibile si usano le cartelle di sistema. Al primo avvio vengono importati i dati della v0.1.x.
- La finestra Informazioni mostra la licenza GPL e il link al repository.

## [0.1.1] - 2026-11-30

### Licenza
- Galileo è ora software libero con licenza **GNU GPL v3 o successiva** (`GPL-3.0-or-later`) e il repository è pubblico.

### Aggiunto
- **Esplorazione a terra con l'omino** (come il Pegman di Google Earth): trascina l'omino (sotto i controlli di navigazione) sul globo, oppure cliccalo, per scendere al suolo con una discesa animata. Muoviti con W A S D o le frecce, guardati intorno trascinando, Shift per correre, Ctrl per andare piano, Q/E per abbassarti o alzarti (da 0,5 m a 3 km), doppio clic per andare in un punto, rotella per lo zoom ottico, Esc per tornare alla vista dall'alto. La quota segue il terreno.
- Spostamento dei segnaposto con il mouse: in Proprietà spunta "Sposta con il mouse" (oppure "✏ Modifica sul globo" dal menu contestuale o dal balloon), poi trascina l'icona sul globo. Lo stesso comando attiva la modifica dei vertici di percorsi e poligoni.
- Selettore di icone per i segnaposto: oltre 90 icone standard (puntine, segnalini colorati, numeri e lettere, forme, luoghi, trasporti, natura), icona da file (copiata nella cartella delle icone dei dati utente e inclusa nei KMZ esportati), icona da URL o puntina predefinita.
- `hotSpot` scritto per puntine e segnalini, così gli altri visualizzatori le ancorano come Galileo.
- Profilo altimetrico dei percorsi, come in Google Earth: pannello in basso con grafico, quota min/media/max, dislivello positivo e negativo, pendenza massima e media. Passando il mouse sul grafico il punto viene indicato sul globo; trascinando si seleziona un tratto e se ne vedono le statistiche. Si apre dal menu contestuale, dal balloon, da Proprietà e dal righello. Il terreno viene scaricato apposta (AWS Terrain Tiles) alla risoluzione adatta alla lunghezza, indipendentemente dalla vista.
- Righello: modalità **Cerchio** con raggio, circonferenza e area geodetici, salvabile come poligono.
- Opacità di linee e aree regolabile con un cursore in Proprietà.

### Modificato
- La selezione del LOD raffina per prime le tile con l'errore maggiore (le più vicine): quando il budget di disegno si esaurisce, per esempio guardando l'orizzonte da terra, restano nitide quelle vicine.
- Zoom con la rotella fluido: gli scatti si sommano a un obiettivo raggiunto con un'animazione morbida, mantenendo fermo il punto sotto il cursore.
- Le immagini appena caricate compaiono in dissolvenza (350 ms) sopra la versione meno dettagliata, invece di passare di colpo da sgranata a nitida.
- Le maniglie di modifica si agganciano dal punto in cui inizia il trascinamento, mantengono l'offset del mouse e mostrano il cursore a mano.
- Il clic sulle icone usa la loro area reale (puntine e segnalini ancorati sulla punta).

### Corretto
- Riempimento dei poligoni al suolo "bucherellato" in montagna: ora sono disegnati con stencil shadow volume, quindi il colore segue esattamente il terreno a qualsiasi livello di dettaglio, senza z-fighting, e le sovrapposizioni trasparenti si fondono correttamente.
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

[Unreleased]: https://github.com/th3f3n1x87/galileo/compare/v0.1.1...HEAD
[0.1.1]: https://github.com/th3f3n1x87/galileo/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/th3f3n1x87/galileo/releases/tag/v0.1.0
