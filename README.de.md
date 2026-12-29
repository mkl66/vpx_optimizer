# VPX Optimizer

<img src="assets/logo.png" alt="Logo" width="160">

[English](README.md)

Behebt die Sound- und Bild-Meldungen des Table-Audits von Visual Pinball X (10.8.1 / 10.9), indem die Assets
eines `.vpx`-Tisches neu kodiert werden – nach denselben Regeln wie die „Fix“-Funktionen im Audit von VPX selbst
(`src/core/TableAudit.cpp`):

| VPX-Meldung | Behebung |
|---|---|
| `Error: sound 'x' is used for playfield physical sound but has multiple channels (not mono)` | Downmix nach Mono (Lautstärke bleibt erhalten), gespeichert als Ogg Opus |
| `sound 'x' is not stored in the 'Ogg Opus' format ...` | Neu-Kodierung als Ogg Opus (nur verlustfreie oder hochbitratige Quellen, nur wenn kleiner) |
| `Image 'x' is stored in the '.png' format instead of 'WebP' ...` | WebP verlustfrei (pixelgenau geprüft); JPEG → WebP verlustbehaftet mit der geschätzten JPEG-Qualität |
| `HDR image 'x' is stored in the '.hdr' format instead of 'EXR' ...` | EXR (PIZ, Half-Float wenn möglich) |

Bilder, die das Script mit FlexDMD direkt aus der Tischdatei lädt (`"VPX.<Name>"`), bleiben im alten Format, weil
FlexDMD kein WebP/EXR lesen kann. Setzt das Script den Namen erst zur Laufzeit zusammen (`"VPX." & Name`), bleiben alle
Bilder, deren Name im Script als Text vorkommt (auch wenn `"VPX."` erst in einer Variablen steht, z. B.
`FlexPath = "VPX."`). Ist ein solches FlexDMD-Bild bereits als WebP gespeichert (vom Autor oder von einer älteren
Optimizer-Version), wird es verlustfrei zurück nach PNG gewandelt – sonst bricht das DMD beim Start mit
„Typenkonflikt: 'AddActor'“ ab.

Dazu die Korrekturen, die das Audit von VPX selbst anbietet:

| VPX-Meldung | Korrektur (wie in VPX) |
|---|---|
| `Primitive 'x' uses translucency (lighting from below) while it is fully opaque` | Transluzenz aus (`Disable Lighting Below` = 1); VPX verwirft sie ohnehin, das Bild ändert sich nicht |
| `Light 'x' has a negative intensity` | Intensität 0 |
| `... had an invalid friction (...), it was set to 0` | Reibung 0 speichern (Spielfeld, Objekte, Materialien) |
| `Glass height seems invalid ...` | Glashöhe oben und unten auf 210 (Standard eines neuen Tischs) |
| `... backdrop image 'x' is not present in the table` | Backdrop-Bild-Verweis leeren |
| `VPM controller is used but table is missing a Timer object named 'PinMAMETimer'` (und `PulseTimer`) | Timer mit diesem Namen anlegen (aktiv, 100 ms) |
| `Duplicate declaration of 'x' in script at line n` | die früheren Deklarationen auskommentieren (VBScript verwendet ohnehin die letzte); Zeilennummern bleiben gleich, markiert mit `'DUPLICATE ... (VPX Optimizer)` |
| `Ball uses legacy 'spherical mapping' ...` | nur mit `--ball-mapping`: abschalten (die Kugel sieht danach anders aus) |

Zusätzlich (eigene Prüfung, nicht im VPX-Audit): Erzeugt das Script bei jeder DMD-Aktualisierung ein neues
FlexDMD-Bild nur für dessen Bitmap (`FlexDMD.NewImage("", id).Bitmap`, wie im DMD-Code von JP), wird der Tisch mit
der Zeit immer langsamer. Diese Stellen rufen dann eine angehängte Funktion `VPXOptFlexBitmap(id)` auf, die jedes
Bitmap nur einmal erzeugt und wiederverwendet; setzt das Script die Bitmaps sonst nirgends, bekommt ein DMD-Bild
außerdem nur dann ein neues Bitmap, wenn sich das Zeichen geändert hat (`VPXOptFlexSet`). Und ein
`ExecuteGlobal "Sub " & Name & "..."`, das immer denselben Code erzeugt (`FlashForMs` von JP), kompiliert die Sub nur
noch beim ersten Mal (sonst Ruckler). Liest das Script die Registry ohne Fehlerbehandlung (`WshShell.RegRead(...)`, z. B. das
NVRAM-Verzeichnis von Visual PinMAME), bricht der Tisch mit „Ungültige Wurzel in Registrierungsschlüssel“ ab, wenn der
Schlüssel fehlt (VPinMAME nicht installiert/eingerichtet); diese Aufrufe gehen dann über `VPXOptRegRead`, das für einen
fehlenden Schlüssel "" liefert. Aufrufe nach `On Error Resume Next` bleiben unverändert. Ein Aufruf von `NVOffset (n)`, den VPX 10.9 nicht mehr
unterstützt, wird auskommentiert (markiert mit `' NVOffset is not supported by VPX 10.9 (VPX Optimizer)`), außer das
Script definiert `NVOffset` selbst. Die Zeilennummern bleiben gleich. Ein Timer unter 17 ms (`uses a timer with a very
short period`), dessen `_Timer`-Sub nur Objekte bewegt, dreht oder ein-/ausblendet (z. B. Kugelschatten,
Flipper-Schatten, Spinner-Stangen), läuft danach einmal pro Bild (Intervall -1) statt bis zu 1000-mal pro Sekunde.
Timer, die Subs des Scripts aufrufen, Sounds spielen, Zähler hochzählen oder deren Intervall das Script selbst setzt,
bleiben unverändert. Ein Timer, der nur das FlexDMD-Bild an das DMD von VPX übergibt
(`DMDColoredPixels = FlexDMD.DmdColoredPixels`), läuft mit 17 ms (knapp 60-mal pro Sekunde, so oft wie FlexDMD
zeichnet) statt bei jedem Bild – bei 120 fps spart das die Hälfte dieser Arbeit.

Ein Objekt, das wie eine VBScript-Funktion heißt (z. B. eine Wand `InstR` für die rechte Anleitungskarte), überdeckt
diese Funktion (`InStr`) in allen Scripts, auch in `core.vbs`: Der Tisch bricht dann mit „Type mismatch“ ab, oft erst
beim ersten Münzeinwurf. Ein solches Objekt wird umbenannt (`InstRObj`), samt den Verweisen anderer Objekte und der
Collections. Verwendet das Script das Objekt, ersetzt eine `.vbs`-Datei neben dem Tisch das Script oder ist es eine
Collection, wird es nur gemeldet.

Ohne automatische Korrektur (auch VPX bietet keine): zu kurze Timer, statische Primitives, die das Script
anspricht, Textbox-DMDs, `Execute`, VideoCap, fehlendes `vpmInit`.

Ersetzt werden die Streams `GameStg/SoundN` und `GameStg/ImageN` und für die Korrekturen die betroffenen
`GameStg/GameItemN`, `GameStg/CollectionN`, `GameStg/GameData` (bei Script-Korrekturen auch das Script) und die Prüfsumme `GameStg/MAC` (MD2 wie in VPX). Die Korrekturen werden
nur angewendet, wenn sich die gespeicherte Prüfsumme des Tischs exakt nachrechnen lässt; sonst bleiben Tisch und
Objekte unverändert. Alle anderen Streams bleiben bitgleich. Die Eingabedatei wird nie verändert (mit `-b` nur umbenannt).

## Verwendung

```
vpx_optimizer "Tisch.vpx"        # Meldungen ausgeben, "Tisch (optimized).vpx" schreiben
vpx_optimizer "Tisch.vpx" -a     # nur analysieren, nichts schreiben
vpx_optimizer "Tisch.vpx" -a -v  # dazu alle Hinweise (Info) und jede Umwandlung
vpx_optimizer "Tisch.vpx" -g     # Ausgabe auf Deutsch (Standard: Englisch), auch die Hilfe: -g --help
vpx_optimizer "Tisch.vpx" -f     # Ausgabe auf Französisch, auch die Hilfe: -f --help
vpx_optimizer "Tisch.vpx" -b     # Original wird "Tisch (old).vpx", der optimierte Tisch heißt "Tisch.vpx"
```

Die Ausgabe ist englisch; mit `-g` (`--german`) deutsch, mit `-f` (`--french`) französisch. Die Audit-Meldungen selbst stehen in allen Sprachen im
englischen Wortlaut von VPX, damit sie sich mit dem VPX-Log vergleichen lassen.

Ausgabe:
1. alle Fehler und Warnungen des Tischs, im Wortlaut und in der Reihenfolge des VPX-Audits
   (Script, Tisch-Einstellungen, Objekte, Materialien, Sounds, Bilder, Backdrops; gegen das Log von
   VPX 10.9 geprüft). Die Hinweise (Info) werden gezählt, mit `-v` einzeln aufgelistet.
2. Gesamtgröße der Sounds vorher -> nachher
3. Gesamtgröße der Bilder vorher -> nachher
4. Größe der VPX-Datei vorher -> nachher (bei `-a` berechnet, ohne zu schreiben)

Danach: wie viele Meldungen behoben werden und welche bleiben; mit `-v` auch die Liste der Korrekturen.

Mit `-b` (`--backup`) wird der optimierte Tisch zuerst daneben geschrieben; erst danach wird das Original in
`<Name> (old).vpx` umbenannt und der optimierte Tisch bekommt den Originalnamen (so passen `.ini`, `.directb2s` und
PuP-Pack weiter). Gibt es `<Name> (old).vpx` schon, bricht das Programm ab, ohne etwas zu ändern. Nicht zusammen mit
`-a` oder `-o`.

Weitere Optionen: `-o <Datei>`, `--no-sounds`, `--no-images`, `--mono-only` (nur den Mono-Fehler beheben),
`--force-images` (auch umwandeln, wenn nicht kleiner), `--no-table-fixes` (nur Sounds und Bilder),
`--ball-mapping` (auch die Kugel-Darstellung umstellen).

Die Ausgabe ist farbig (Fehler rot, Warnungen gelb, Hinweise grau, Behobenes grün). Ohne Farben: `--no-color`
oder Umgebungsvariable `NO_COLOR`; bei Umleitung in eine Datei werden die Farben automatisch weggelassen.

Hinweis: Opus ist verlustbehaftet. Ein bereits verlustbehafteter Sound (MP3/Vorbis) bekommt eine zweite
Kompressionsgeneration – wie beim Fix in VPX.

## Weitere Optimierungen (alle standardmäßig aus)

```
vpx_optimizer "Tisch.vpx" --remove-unused        # nicht verwendete Sounds und Bilder entfernen
vpx_optimizer "Tisch.vpx" --merge-duplicates     # doppelte Sounds und Bilder nur einmal speichern
vpx_optimizer "Tisch.vpx" --max-texture 4096     # Bilder mit längerer Seite verkleinern
vpx_optimizer "Tisch.vpx" --directb2s            # auch "Tisch.directb2s" komprimieren
vpx_optimizer "D:\Tische" -r -b                  # alle Tische des Verzeichnisses (-r: auch Unterverzeichnisse)
vpx_optimizer "Tisch.vpx" -a --json              # maschinenlesbare Ausgabe
```

**Nach `--remove-unused` oder `--merge-duplicates` den Tisch testen.** Ein Name gilt als verwendet, wenn ihn ein
Datensatz des Tischs, seiner Objekte oder Collections enthält, oder wenn das Script (oder die `.vbs`-Datei neben dem
Tisch) ihn enthält oder zur Laufzeit zusammensetzen kann (`"fx_ball" & n`). Holt sich das Script einen Namen von
woanders (z. B. aus einer Textdatei oder einem gemeinsamen Script), ist das nicht zu erkennen. Doppelte (gleiche Daten
und Einstellungen) werden nur zusammengeführt, wenn das Script den Namen des entfernten nicht verwendet und sich alle
Verweise umbiegen lassen; vom Script abgespielte Namen bleiben also. Aus Tischen mit geschütztem Script oder nicht
nachvollziehbarer Prüfsumme wird nichts entfernt.

`--max-texture` verändert das Aussehen: große Bilder werden verkleinert (HDR bleibt EXR, die übrigen werden WebP).
Von FlexDMD geladene Bilder bleiben unverändert.

`--directb2s` komprimiert die PNG-Bilder im Backglass verlustfrei neu (gleiche Pixel, weiterhin PNG). Mit `-b` wird
das Original zu `Tisch (old).directb2s`; ohne `-b` heißt die neue Datei `Tisch (optimized).directb2s`.

In der GUI rechnet die Analyse die gewählten Optionen mit (mit Backglass sind die Größen Tisch plus Backglass); die Spalten *Assets* (Größe der unbenutzten und
doppelten Assets) und *Backglass* zeigen deren Anteil; nach
anderen Optionen oder einer anderen Programmversion werden die Tische neu analysiert.

**Verzeichnis:** `(old)`- und `(optimized)`-Dateien werden übersprungen, ein fehlerhafter Tisch hält die anderen nicht
auf, und der Rückgabewert ist 1, wenn ein Tisch gescheitert ist. `-o` geht nur mit einem einzelnen Tisch.

**JSON** (`--json`, statt des Texts): `{ "schema": 1, "version", "analyse", "tables": [ ... ] }`. Jeder Tisch hat
`table`, `status` (`ok` oder `error`, dann mit `error`), `format_version`, `written` (Pfad oder null), `findings`
(`severity`, `text`, `fixable`), `counts`, `sizes` (`sounds`, `images`, `file`: `before`/`after` in Bytes), `removed`
(`kind`, `name`, `bytes`, `merged_into`), `resized` (`name`, `from`, `to`), `directb2s` (null, oder `before`, `after`,
`images`, `smaller`, `written`, oder `error`) und `table_fix_problem`. `schema` ändert sich, wenn ein Feld umbenannt
wird oder wegfällt.

## Bauen

```
cargo build --release
```

libopus wird mitgebaut und braucht cmake; `.cargo/config.toml` zeigt auf das cmake der Visual Studio Build Tools.

Vergleich zweier Tische Stream für Stream: `cargo run --release --example compare -- a.vpx b.vpx`

## Grafische Oberfläche

`vpx_optimizer_gui` (Bauen mit `cargo build --release --features gui`, oder aus dem Release) wählt Tische (Knopf oder
Drag & Drop), Optionen und Sprache, startet `vpx_optimizer` für jeden Tisch und zeigt dessen Ausgabe. Es sucht
`vpx_optimizer` neben sich, dann im PATH.
Mit *Pfad der Tische nicht prüfen* gilt eine `analyze.csv` von einem anderen Rechner (anderes Laufwerk, Windows oder
Linux) weiter: Die Tische werden am Namen unterhalb des gewählten Verzeichnisses erkannt. Von zwei
Einträgen desselben Tisches behält der nächste Lauf den mit dem neueren Zeitstempel.
Die Linux-Programme aus dem Release brauchen glibc 2.39 oder neuer (sie laufen auf Debian 13).

Der Knopf **NVOffset remove** im Reiter Analyse kommentiert die `NVOffset`-Aufrufe im Script aller Tische des
Verzeichnisses aus (`vpx_optimizer --nvoffset-only`, sonst wird nichts geändert), behält die Originale als `(old).vpx`
und markiert die Tische in `analyze.csv` als bereinigt.

Der Knopf **VBS embed** daneben übernimmt jede `<Name>.vbs` des Verzeichnisses in ihren Tisch `<Name>.vpx` und löscht
danach die `.vbs` (`vpx_optimizer --embed-vbs`, sonst wird nichts geändert). Der geschriebene Tisch wird geprüft, bevor
etwas ersetzt oder gelöscht wird; die Originale bleiben als `(old).vpx` erhalten.

Die Oberfläche hat drei Reiter; die ersten beiden ersetzen die PowerShell-Scripte `VPX-Ersparnis.ps1` und `VPX-Optimieren.ps1`:

- **Analyse:** analysiert alle Tische eines Verzeichnisses (auf Wunsch mit Unterverzeichnissen) und legt das Ergebnis als
  `analyze.csv` in diesem Verzeichnis ab (gleiches Format wie beim Script, nach jedem Tisch gespeichert; unveränderte
  Tische werden beim nächsten Lauf übersprungen). Die Ergebnisse stehen in einer scrollbaren Liste, nach eingesparten
  Bytes absteigend sortiert. Tische, die ein Optimierungslauf optimiert hat, werden in `analyze.csv` vermerkt und fehlen
  in der Liste, bis sie sich ändern.
- **Optimierung:** optimiert die Tische eines Verzeichnisses, deren Ersparnis über einer Schwelle (MB) liegt, auf
  Wunsch mit Backup (`(old).vpx`). Sie analysiert neue und geänderte Tische selbst und führt `analyze.csv` nach, ein eigener
  Analyselauf ist nicht nötig. Mit *Script auch unterhalb der Schwelle optimieren* wird bei Tischen unter der Schwelle nur
  das Script optimiert (`vpx_optimizer --script-only`).
- **Einzelne Tische:** die Optionen des Kommandozeilenprogramms für gewählte Dateien.

Das Verzeichnis (oben einmal gewählt, für Analyse und Optimierung), die Schwelle, die Optionen, die Sprache und das Aussehen merkt sich das Programm (`gui.ini` im
Konfigurationsordner des Benutzers).

Das Aussehen wählt man oben rechts: dunkles oder helles gebürstetes Aluminium oder blau bzw. grün eloxiertes Aluminium, mit einer Schraube in jeder Ecke des Fensters (wie beim VPX Migrator).
