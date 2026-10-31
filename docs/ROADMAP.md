# Roadmap

## v0.2 — KML avanzato e tempo
- Slider temporale per TimeStamp/TimeSpan e animazione di gx:Track.
- NetworkLink: caricamento remoto, refreshMode/refreshInterval, viewRefresh.
- ScreenOverlay e PhotoOverlay (base).
- Rotazione delle icone (heading) e hotSpot completo.
- Region/Lod per i KML grandi.
- Undo/redo per le modifiche ai luoghi.
- Copia e incolla di luoghi (anche come testo KML negli appunti).

## v0.3 — Strumenti
- ~~Profilo altimetrico di percorsi e tracce.~~ Fatto (post v0.1.0).
- Import GPX, GeoJSON e CSV; export GeoJSON.
- Tour (gx:Tour): registrazione e riproduzione.
- Misura dell'area su terreno 3D (~~righello circolare~~ fatto post v0.1.0).
- Percorso e poligono 3D nel righello.
- Foto a livello strada (Mapillary, con token) dall'omino.
- Stampa / export ad alta risoluzione.

## v0.4 — Contenuti 3D
- Edifici 3D da OpenStreetMap (estrusione dei footprint) o 3D Tiles.
- Illuminazione del sole con data e ora, ombre del terreno.
- Immagini storiche (sorgenti con dimensione temporale, per esempio Esri Wayback).
- Nuvole, nebbia atmosferica e scattering più realistico.

## v0.5 — Multipiattaforma e distribuzione
- Build e test su Linux (X11/Wayland) e macOS (Metal); pacchetti .deb/AppImage e .dmg.
- Installer MSI/MSIX per Windows con associazione dei file .kml/.kmz e icona nell'eseguibile.
- Firma del codice e aggiornamento automatico.
- Localizzazione (IT/EN) con file di traduzione.

## Prestazioni (continuo)
- Texture array/atlas e draw indirect per ridurre i cambi di bind group.
- Generazione delle mesh terreno su thread worker.
- Clipmap o compressione BCn delle texture.
- Ricostruzione incrementale degli overlay (solo le feature modificate) e culling per chunk.
