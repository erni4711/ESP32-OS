# Daten aus KolibriOS (GPL-2.0)

`icons32.png` stammt aus dem KolibriOS-Repository
(`data/common/icons32.png`, https://git.kolibrios.org/KolibriOS/kolibrios),
Copyright (C) KolibriOS team, GPL-2.0. Siehe `LICENSE` im Repo-Hauptordner.

`hati.svg` is the HATi project icon; `hati-icon.png` is its 32×32
rasterization for packaged HATi app shortcuts, separate from the KolibriOS
icon strip and not embedded as a built-in desktop symbol.
To regenerate it with ImageMagick:

```powershell
magick -background none -density 96 esp32\desktop\daten\hati.svg -resize 32x32 PNG32:esp32\desktop\daten\hati-icon.png
```

Änderung durch ESP32-OS: unten angehängt sind Symbol 131 (Lupe für die
Suche im Startmenü), Symbol 132 (Schloss für „Sperren“) und Symbol 133
(Radio), alle selbst gezeichnet, ebenfalls GPL-2.0. Die Symbole 0–130 sind unverändert.
