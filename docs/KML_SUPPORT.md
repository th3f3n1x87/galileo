# Supporto KML / KMZ

Legenda: ✅ letto, scritto e visualizzato · 🟡 letto e scritto, visualizzazione parziale · 💾 preservato nel round-trip, non visualizzato.

| Elemento | Stato | Note |
|---|---|---|
| Document, Folder | ✅ | visibility, open, name, description, Snippet, address |
| Placemark | ✅ | |
| Point | ✅ | icona + etichetta, extrude, altitudeMode |
| LineString, LinearRing | ✅ | tessellate (densificazione geodetica), extrude (pareti) |
| Polygon | ✅ | fori (innerBoundaryIs), extrude, triangolazione con suddivisione sull'ellissoide |
| MultiGeometry | ✅ | ricorsiva |
| gx:Track, gx:MultiTrack | 🟡 | disegnato come linea; tempi `when` preservati |
| Model | 💾 | |
| Style, StyleMap (normal/highlight) | ✅ | IconStyle (colore, scala, href), LabelStyle, LineStyle, PolyStyle (fill, outline) |
| IconStyle heading, hotSpot | 🟡 | letti e scritti; rotazione non applicata, hotSpot ricavato dall'icona (puntine e segnalini sulla punta, altre al centro). Scegliendo un'icona Galileo scrive l'hotSpot standard di puntine e segnalini |
| BalloonStyle, ListStyle | 💾 | il balloon mostra nome, descrizione (HTML convertito in testo) ed ExtendedData |
| altitudeMode / gx:altitudeMode | ✅ | clampToGround, relativeToGround, absolute; seaFloor trattati come ground |
| LookAt, Camera | ✅ | usati da "Vola" e all'apertura del file |
| TimeStamp, TimeSpan | 🟡 | letti e scritti; slider temporale pianificato (v0.2) |
| ExtendedData / Data | ✅ | SchemaData 💾 |
| GroundOverlay | ✅ | LatLonBox con rotation, color, altitude; gx:LatLonQuad 💾 |
| NetworkLink | 💾 | mostrato nell'albero; caricamento remoto e refresh pianificati |
| ScreenOverlay, PhotoOverlay, gx:Tour | 💾 | mostrati nell'albero |
| Region / Lod | 💾 | |
| atom:*, xal:*, estensioni sconosciute | 💾 | |
| KMZ | ✅ | `doc.kml` (o il primo `.kml` in radice) + risorse; icone e immagini risolte dall'archivio |
| Href relativi / assoluti / http(s) | ✅ | KMZ → cartella del file → URL (con cache su disco) |
| Codifiche | ✅ | UTF-8 (con o senza BOM), UTF-16 con BOM, fallback Latin-1 |

## Comportamento dell'export

- "Salva luogo come" esporta la feature selezionata in un nuovo Document, con tutti gli stili condivisi del layer d'origine (i riferimenti `#id` continuano a funzionare) e le sue risorse KMZ.
- Le modifiche di stile fatte in Galileo vengono salvate come `Style` inline: lo `styleUrl` resta e lo stile inline ha la precedenza.
- Le icone scelte da file (percorso locale assoluto) vengono copiate in `files/` dentro il KMZ e i loro href riscritti; nell'export KML restano percorsi locali.
- I colori sono scritti in `aabbggrr` e le coordinate nella forma più corta che si rilegge identica.
