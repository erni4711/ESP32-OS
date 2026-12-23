# Daten aus KolibriOS (GPL-2.0)

`icons32.png` stammt unverändert aus dem KolibriOS-Repository
(`data/common/icons32.png`, https://git.kolibrios.org/KolibriOS/kolibrios),
Copyright (C) KolibriOS team, GPL-2.0. Siehe `LICENSE` im Repo-Hauptordner.

`hati.svg` is the HATi project icon; `hati-icon.png` is its 32×32
rasterization for packaged HATi app shortcuts, separate from the KolibriOS
icon strip and not embedded as a built-in desktop symbol.
To regenerate it with ImageMagick:

```powershell
magick -background none -density 96 esp32\desktop\daten\hati.svg -resize 32x32 PNG32:esp32\desktop\daten\hati-icon.png
```
