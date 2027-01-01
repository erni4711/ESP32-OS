# Changelog

## Unreleased

- Added experimental source builds for the Waveshare ESP32-P4-WIFI6-Touch-LCD-4.3 with P4 revision v3.x on macOS and Linux (`--board waveshare-43`).

## 1.4 (2026-12-30)

The default style *KolibriOS* keeps its look. Unless noted otherwise, what is new here needs the style *Liquid Glass* or *Plain* (Settings > Personalise); the full resolution, the speed-ups, the Wi-Fi map, the speed test, skipping within a track, Files over Wi-Fi, the time zone, hidden networks, the microSD card while running, snooze, changing appointments, double tap to zoom, WebP pictures, the browser, the room temperature and the fixes apply to every style.

- **Sharp (new):** text, icons, wallpapers and windows use every pixel of the display: 1280×720 on the Waveshare, 800×480 on the Guition. Before, a picture of 640×360 was enlarged. The black bars on the Guition are gone; the 10.1-inch board should fill its 1280×800 pixels too (not checked on a board yet). The style *KolibriOS* keeps its pixel look. In the games the 3D scene is still enlarged, menus and text are sharp.
- **Smoother (new):** the Waveshare display runs at 66 instead of 55 Hz. Opening, dragging and scrolling keep up with the display far better on both boards.
- **Games (new):** on the Waveshare, Pudding Panic and Doom show a new picture at every refresh of the display, 55 per second. Quake and Cube World show 33 per second instead of 27. A level of Pudding Panic no longer starts with a short stutter.
- **Under your finger (new):** calendar months, photos and PDF pages move with your finger, and the next page comes in beside them. Doom draws pictures between its 35 steps per second, so movement is even; the game itself is unchanged.
- **Faster start:** the device no longer waits 3 seconds for a microSD card if there was none at the last start.
- **New look, your choice:** Settings > Personalise has three styles. *KolibriOS* is the look you know, with the hummingbird, and stays the default. *Liquid Glass* is new: clear glass panels that bend and blur the wallpaper behind them, smooth fonts, round controls. *Plain* is the same layout without transparency. Light, dark or automatic in all three.
- **Personalise:** nine accent colours, or automatic: buttons, switches and icons then match the wallpaper, your own picture too; five new wallpapers (each light and dark), gradients or your own picture, clear, medium or frosted glass, and seven icon sets: classic, new, on glass, one colour, and glass tiles with plain, accent-coloured or colourful symbols.
- **New start menu, taskbar and quick settings** in the new styles: a grid of all programs with folders, search on top; a floating taskbar; Wi-Fi, dark mode, lock, brightness and volume one tap away.
- **All programs redrawn:** larger touch targets, lists that scroll with momentum, clearer empty states and messages. This includes Settings, Files, Notes, Calendar, Clock, Weather, Music, Radio, News, Paint, the viewers, the network tools, all games, the on-screen keyboard and the KolibriOS C programs.
- **Animations:** in Liquid Glass and Plain, windows fade in and out, pages and switches cross-fade, folders and months slide a little, and changing the style, theme or wallpaper fades the whole screen. Half-drawn pages are never visible. Switch it off in Settings > Personalise.
- **Glass island (new):** music, radio, a running timer or a file transfer in the background shows as a small pill in the taskbar. Tap it: it grows into a card with pause, next, stop. Not in the style KolibriOS.
- **App overview (new):** swipe up from the taskbar to see all open windows side by side. Tap one to bring it to the front, swipe it up or tap the cross to close it, or close all at once.
- **Lock screen:** shows the playing title with previous, pause and next. Six clocks to choose from: bold, light, hands, a ring of minutes, stacked digits, or the time in words (English and German). The always-on display shows the same one. Settings > Lock & power.
- **Widgets (new):** the next appointment of today or tomorrow, and a month sheet with today and the days with appointments marked (off by default). Tap either to open the calendar. Two large ones show the start of your last note and a photo that changes every ten minutes (also off by default).
- **Widget stacks (new):** widgets that do not fit lie behind one of the same size. Dots show how many; swipe up or down on it to see the next one. The one you chose is still on top after a restart.
- **Pictures (new):** the program opens with a gallery: thumbnails of your photos, drawings and screenshots, newest first. Tap one, browse through all of them, and go back to where you were. The three dots on a picture set it as wallpaper or delete it.
- **Very large pictures:** progressive JPEG, GIF and BMP files that used to end with “picture too large” now open, scaled down (48 megapixels in 3.2 s on the Guition). Long GIF animations play to the end, and every picture appears in one piece.
- **Remote control:** a pause in the Wi-Fi no longer turns a swipe into a long press, and when the connection breaks, a touch that is still held counts for nothing. The picture on the PC keeps moving while a web page scrolls. Escape also closes the “Open file” window.
- **Files (new):** select several files at once to copy, move or delete them. Copying shows how far it is and can be cancelled; nothing half-copied stays behind, and a moved file is deleted only after it has been copied completely. There is one recycle bin for the microSD card and the internal storage, and lists update by themselves.
- **Copy and paste in Notes (new):** press and hold a word to select it, drag the handles, then cut, copy or paste.
- **Small games go on where you left off (new):** close the window whenever you like, the game is still there next time. A tap on *New game* can be taken back or asks first. Cards in Solitaire can be dragged, Sudoku has pencil marks, and the level you chose stays.
- **Doom and Quake (new):** after the Home button you go on where you were. Both use the brightness and volume of the device and pause while the screen is off. Doom also remembers the picture size and the other options of its menu.
- **PDF (new):** tap the page number to go to a page; a document opens at the page you read last.
- **Double tap to zoom (new):** in Pictures and in the PDF viewer, a double tap enlarges that spot, and another one goes back.
- **WebP pictures (new):** in Pictures, Files, the photo frame and the browser, and as wallpaper.
- **Network tools:** the search for devices, ping and the port check can be stopped, and they say clearly if there is no Wi-Fi or nobody answers.
- **Desktop menu (new):** press and hold a free spot of the desktop to change the wallpaper, choose widgets or arrange the desktop.
- **Notifications:** they no longer vanish for good: the quick settings list the last 20, with a dot at the clock while something is unread. They now stay in front of all windows but leave the buttons for minimising and closing free, and several files received one after the other make one notification. Tap one to open what it is about (a received file, a drawing, a screenshot, an appointment), or swipe it away.
- **Wi-Fi analyser, map (new):** draw the walls of your home with your finger, walk around and tap where you stand; the map colours in where the signal is good or weak. Saved on the device.
- **Faster:** lists and settings scroll pixel by pixel and several times quicker, buttons react without the short pause after a tap, and the start menu opens at once: its picture is drawn in advance while nothing else happens. The search window appears at once too, and the results follow. Windows and pages fade more smoothly. The picture and your finger no longer wait while a program draws its window. Settings stay usable while searching for Wi-Fi networks.
- **Settings react at once:** a tap takes effect immediately and is saved a moment later in the background. Changing the style, or light and dark, takes well under a second.
- **Weather, day by day (new):** tap a day of the forecast to see its temperature curve, chance of rain and the sky every three hours. Swipe to the next day.
- **Quick settings** sit on one glass panel and stay readable over widgets and windows.
- **One window per program:** tapping a program that is already open brings it to the front instead of opening it again, also with a double tap. For a second one, press and hold the icon and choose *New window*. Press and hold a program in the taskbar to see its name, open another window or close it. Unchanged in the style KolibriOS.
- **One taskbar entry per program:** a question such as "Delete?" no longer adds a second entry to the taskbar and the app overview, and it stays in front of its program until you answer it.
- **Wi-Fi list:** swipe through all networks instead of paging with arrows, in Settings and in the first-run setup. Known networks come first.
- **Folders on the desktop (new):** press and hold the desktop, choose *Arrange desktop* and drag one icon onto the middle of another. Drag more icons in, up to twelve. Tap the folder to open it, press and hold it to rename or dissolve it. In Liquid Glass and Plain.
- **Choose what is on the desktop (new):** press and hold a program in the start menu to add it to the desktop or remove it.
- **Tapping beside an open menu** now only closes the menu. Before, the tap also reached whatever was behind it, so a program could start by accident or Paint got a dot.
- **Speed test (new):** Network tools > *Speed* measures download, upload and response time of your internet connection (against Cloudflare, up to 60 MB, no personal data).
- **Music player (new):** shows title, artist, album and cover from the file (MP3; title and artist also from Ogg), in the player, on the glass island and on the lock screen. The track list names title and artist instead of file names, and Files shows the cover as a thumbnail. A damaged file no longer stops the music: the next track plays.
- **Music widget (new):** cover, title and buttons on the desktop, for the radio too. Switch it on in Settings > Personalise.
- **AAC (new):** Radio plays AAC stations and Music plays .aac and .m4a files. HE-AAC plays without its highest tones; protected or lossless .m4a files do not play.
- **Radio:** stations that are only offered over an encrypted connection (https) play too.
- **Skip within a track (new):** drag the progress bar, also while paused. Works for MP3, AAC, WAV, Ogg and MIDI; Ogg files now show their length.
- **Search** in the start menu also finds your notes (by name and text), upcoming appointments, files on the microSD card, and drawings and photos in the internal storage. Everyday words work too: *photos* finds Pictures, *alarm* finds the Clock.
- **Sounds (new):** Settings > Sound offers four alarm sounds to listen to, an alarm that starts quietly and gets louder, keyboard clicks and a sound for notifications (the last three are off at first).
- **Menus** have symbols, and what deletes something is red. There is no *Cancel* at the end any more: tap beside the menu to close it. In Liquid Glass and Plain.
- **Storage almost full (new):** a notification tells you when less than 24 KB of the internal storage is left. Tap it to open the storage page.
- **Games in your language:** Pudding Panic (menus, story, hints) and the block names in Cube World follow the language of the desktop, English or German.
- **Readable on any wallpaper:** with a dark wallpaper in the light design, widgets and the taskbar now switch to dark glass with white text, and windows get just enough cover for their text. Your own photos too, and the lock screen over a bright picture. Icon names get an outline where light and dark meet behind them.
- **Wi-Fi files:** create folders in the browser, and rename and delete there too. The last two only after you switch them on in the window on the device, and they are off again the next time. Deleted files go to the recycle bin of the microSD card if it has a folder `ESP32-OS`; otherwise they are deleted for good, and the browser says so before. Tested on a PC, not yet on a board with a card. Without a microSD card it shares your own folders in the internal storage (music, photos, documents, notes, drawings, screenshots).
- **News, Weather and Radio** load in the background: you can keep tapping and scrolling meanwhile. News shows the time of an article in your own time zone.
- **The on-screen keyboard** no longer covers the field you type in: the window moves up and back again afterwards.
- **Not enough memory:** if a program cannot start, the message names the open program to close.
- **Clearer messages:** the settings and the backup page say that the microSD card must be formatted as FAT32, and errors during an update are written in plain words. Radio, News, Weather and the App store say what went wrong and what helps, and if something could not be saved, the message names the likely reason.
- **Open file:** shows thumbnails of your pictures, also when you choose a wallpaper.
- **Passwords, Checksums and Pairs** now match the rest: smooth text in English or German, and the cards of Pairs show the new icons if you use them. The style KolibriOS stays as it was.
- **Console:** the line you type in stays visible above the on-screen keyboard, also after long output. Swipe to scroll back through the last 300 lines.
- **Time zone (new):** choose from 31 zones in Settings > Date & time or in the first-run setup. Summer time is taken care of.
- **Snooze (new):** 10 minutes more, on the lock screen too. If nobody stops the alarm, it rings again up to three times and then leaves a notification. It can be heard even with the volume at 0. During a full-screen game the device saves the game first and then rings on the desktop.
- **Calendar (new):** tap an appointment to change its title, time or reminder, or to move it to another day. Swiping sideways also turns the page from day to day. In Liquid Glass and Plain the icon shows today's date.
- **Erase this device (new):** Settings > Updates deletes everything of yours on the internal storage, including Wi-Fi passwords and the PIN, before you give the device away. The microSD card and the game files of Doom and Quake stay. In the style KolibriOS it is under Settings > System.
- **microSD card while running (new):** insert it at any time and open Settings > Storage; the device then looks for it. If needed, tap *Look for the card* there; in the style KolibriOS, open that page again. After taking a card out while the device is running, a restart is needed before a card works again; a message says so.
- **Hidden Wi-Fi networks (new):** *Other network...* at the end of the list takes a name and password. After a wrong password the device asks for it again, and saved networks that are out of range can be forgotten too.
- **Backup:** also contains your notes, drawings, screenshots, photos, documents and music from the internal storage, the Wi-Fi map and the state of the small games. Restoring keeps notes and files that are still there.
- **Wi-Fi:** connected sooner after switching on: 6.3 instead of 10.2 seconds on the Waveshare without a microSD card. It also comes back sooner after the router was restarted, and if the Wi-Fi chip fails, only the chip restarts and not the whole device.
- **Battery low (new):** a notification below 20 % and again below 10 % (Waveshare).
- **Safer questions:** a double tap on a button that asks back (restore, remove, start over) no longer counts as the answer.
- **Downloads and updates** in the App store and in Settings can be cancelled, and they go on where they stopped if Wi-Fi drops for a moment.
- **Browser, everyday use (new):** the start page takes an address or searches, and shows your bookmarks. Downloads show their progress and where the file is. Bookmarks can be removed and the history cleared. *Zoom 100 %* and *Copy address* in the menu, wide pages slide sideways, selection lists have larger rows, and a tap on the address selects it.
- **Browser, more pictures (new):** pages also show SVG pictures (without text, filters and masks) and WebP, and the small icons that many sites draw as a mask.
- **Browser, faster pages:** connections stay open for the next file, pages arrive compressed, and scripts that search a page for its elements run several times faster. A secure connection to a server you have just used is ready in under 0.1 seconds instead of 1.3 (measured on the Guition).
- **Browser, large pages:** very long pages load at the first try and are cut off before the memory runs out, and a message says so. If the scripts of a site need too much memory, the browser remembers it and loads the site without JavaScript. You can also choose that yourself in the menu.
- **Browser, dark pages (new):** in the dark design, pages that have a dark version of their own use it, with light logos and symbols where the page asks for them.
- **Browser, round corners:** round photos, cards and labels have smooth edges, and shadows fade out softly.
- **Browser, scripts we have no letters for** (Chinese, Arabic ...) show one quiet box per character instead of a tiny number code. The notice above a page goes away with a tap.
- **Browser, faster answers:** without Wi-Fi it says so at once and loads the page by itself as soon as Wi-Fi is there, and a server that does not answer holds it up for 8 instead of 20 seconds.
- **Browser, while a page builds:** the close button works at once instead of up to a second late, photos appear about ten times sooner, and swiping right after a page change no longer stalls. If the very first connection fails, the browser tries again by itself.
- **Programs open faster:** the window is prepared while your finger is still on the icon. In Liquid Glass and Plain.
- **Room temperature (new):** with an SHT3x sensor on the I²C pins, Weather also shows the temperature and humidity of your room, even without a place or Wi-Fi. Contributed by erni4711; not tried with a real sensor here yet.
- **Free memory in the taskbar (new):** Settings > Personalise, off at first. Tap it to open the task manager. Not in the style KolibriOS. After an idea by erni4711.
- **Third board, experimental:** the Waveshare ESP32-P4-WIFI6-Touch-LCD-10.1 (800×1280) can be built from source, with a printable stand. Contributed by erni4711, who runs it; there are no release files. `bauen_flashen.ps1 -ChipRevision rev3_x` builds for chips with revision v3.x, on both Waveshare boards.
- **Fixed:** restoring a file from the recycle bin of a microSD card can no longer write to the internal storage, even if the list on the card was changed.
- **Fixed:** a song opened from Files started a second music window that did nothing; Radio and Music blocked each other. Now whichever you start last plays.
- **Fixed:** the slide show went dark after two minutes. Files uploaded over Wi-Fi with long names lost their ending. Capital Ü, Ö and Ä were missing on the on-screen keyboard.
- **Fixed:** the script that fetches the sources stopped when Windows could not resolve a symbolic link. Found and fixed by erni4711.
- **Fixed:** the task manager showed far too little free memory, because it left out the part reserved for programs.
- **Fixed:** after changing the language, open windows kept their old title, and News and the Wi-Fi analyzer their last message.
- **Fixed:** with two calendar windows open, one could overwrite the appointments saved in the other. The same is fixed for Radio, News, Wake-on-LAN and the Wi-Fi map.
- **Fixed:** the calculator and the unit converter showed a decimal comma in English too.
- **Fixed:** the overview said *Not connected* although the Wi-Fi chip had connected by itself to a network it remembered.
- **Fixed:** a song title in a script the fonts do not have (Japanese, Arabic ...) shows the file name instead of an empty line.
- **Fixed:** Wi-Fi files shows folders with more than a thousand files.
- **Fixed:** a program that asked for a picture millions of pixels wide could crash the system.
- **Fixed:** a tap in one window could move the volume of the radio or the brightness in Settings if one of them was open behind it.
- **Faster downloads:** 13.5 instead of 4.0 Mbit/s down and 8.9 instead of 4.0 Mbit/s up, measured with the new speed test on the Guition. Applies to everything that loads from the internet.
- **Fixed:** pressing and holding the text field of a dialog (rename, Wi-Fi password) opened a menu that did not react to any tap, and the program was stuck.
- **Fixed:** in the console, `mv file .` and `ren a.txt A.txt` deleted the file. `cp` and `mv` failed with files over 0.8 MB, and `pkill` and `ps` did not find programs by name.
- **Fixed:** a power cut while saving could cost a saved game of Doom or Quake, your wallpaper, the remembered pages of PDF files or the stored data of a website.
- **Fixed:** a calendar reminder set to one day before was lost if the device was off for more than 12 hours at that time.
- **Fixed:** a PDF file with a large scan could close the PDF viewer. The page now shows a grey area, and the other pages stay readable.
- **Fixed:** News lost umlauts in feeds that do not use UTF-8.
- **Fixed:** in a Wi-Fi without internet, searching for updates and starting a download blocked the window.
- **Fixed:** Pudding Panic lost a win if you paused right after the finish.
- **On-screen keyboard:** typing fast with two thumbs no longer loses letters. Hold *Delete* or an arrow to repeat it, hold a letter for its accents (é, ê, ñ, ß ...), swipe on the space bar to move the cursor, tap shift twice for caps lock. A tap in the gap between two keys counts for the nearer one. Sentences start with a capital letter by themselves, but not in addresses and passwords; Settings > Touch & keys switches it off. While no window is showing, the keyboard symbol in the taskbar opens the search. The last two in Liquid Glass and Plain.
- **Two fingers:** buttons tapped quickly one after the other with two fingers all count, for example in the calculator. Before, taps that overlapped were lost.
- **Stopwatch:** up to 99 laps, and you can scroll through all of them.
- **Timer with a ring (new):** a running timer shows a ring that empties, the time left and when it ends. Pick 1 to 30 minutes with one tap, add or take off a minute while it runs, and repeat it when it is done. In Liquid Glass and Plain.
- **Alarm by weekday (new):** choose the days, for example Monday to Friday, or none for an alarm that rings once and then switches itself off. Below it says when it rings next, and so does the widget.
- **Games move (new):** in Four in a Row the disc falls behind the board and bounces once; in Number Slide the tiles glide, merge with a little pop and the new one grows; chess pieces slide to their square, so you see what the computer moved; the cards in Pairs turn over and those in Solitaire fly to their place. Quick swipes and taps count while things move. Off with animations off, and not in the KolibriOS style.
- **Moving weather symbol (new):** rain and snow fall, clouds drift, the sun turns, and at night there is a moon with stars. The lock screen shows the symbol too. Still when animations are off, unchanged in the style KolibriOS.
- **Weather and News without Wi-Fi:** Weather opens with the last forecast at once and says how old it is. Both offer a button to set up Wi-Fi and load by themselves as soon as it is connected.
- **Start menu:** long program names use two lines instead of being cut off.
- **Music and radio move:** waves run outwards from the play button, computed from the real sound. The glass island shows them too while music plays in the background. Off when animations are off.
- **Notes (new look):** the list shows the name and the first words of every note, the text stands on glass and has more room, also while typing. Your notes now save themselves: when the keyboard closes, when you open another note, when you close the window, and when you pause. A note is named after its first line, also when you change that line later, and the list scrolls to the open one. The one you edited last is at the top of the list, and pressing and holding a note offers to delete it. Files opened from Files (for example an .ini) still have a Save button. Smooth font with word wrap, tap into the text to place the cursor, swipe to scroll long notes. Unchanged in the style KolibriOS. Search, name and password fields use the smooth font as well.
- **Files:** shows where you are in plain words, and the list uses the chosen icon set. Long names are shortened in the middle, and *Picture 2* comes before *Picture 10*. The open dialog lists only files that fit (pictures, PDF).
- **Thumbnails in Files (new):** pictures show a small preview in the list, in the styles Liquid Glass and Plain.
- **Your own wallpaper is sharp:** it was stored at half the resolution and looked soft; now it is kept at full screen size and takes less space. If there is no room for a new one, the old one stays.
- **Long sessions:** when memory is short, caches of icons and glass make room first, so another window still opens next to several others. Fragmented memory no longer keeps programs from starting after hours of use.
- **Crashes stay small:** web pages that used up all the memory could crash the browser, and sometimes the whole device. Now loading stops instead. If a program does crash, the desktop keeps running, and `SETTINGS/CRASH.TXT` holds the reason for a bug report.
- **Scrolling:** the next rows of a list are drawn before you scroll, so nothing appears late at the edge. Widgets no longer vanish for a moment when you return to the desktop.
- **PDF viewer:** text without an embedded font (common in invoices and forms) is drawn in the smooth system font, bold where the file says so, with the right letter spacing.
- **Task manager:** icons and names as in the start menu, memory as bars. *End program* lets the program save first; if something stays unsaved, it asks for a second tap.
- **Paint:** choosing a colour or tool answers at once, and a drawing you have not saved yet is still there after a power cut.
- **User guide on your phone (new):** *Info* shows a QR code that opens the guide. In Liquid Glass and Plain.
- **Swipe back (new):** in Liquid Glass and Plain, swipe in from the left edge to go one level back: in Files, dialogs, News, Weather, Calendar, the start menu and the browser. A small bubble follows your finger and turns blue once letting go will do it.
- **Calmer lists:** in Liquid Glass and Plain, content fades out softly where a list continues, and large windows now fill the whole screen.
- **Browser, clearer messages:** a page that stays empty says so, and so does a form with empty required fields. Links to e-mail addresses and phone numbers say that they cannot be opened here. Choosing a file to upload is not possible.
- **Browser, devices at home:** addresses such as `192.168.1.1` open over http, so routers and printers work. The history shows your local time.
- **Browser:** new toolbar (back, forward, reload, address, bookmark star, tabs, menu), slim scroll bars, smooth text, a new start page and shorter error messages.
- **Mine Field:** new level *Easy* (the default, unless you already have a best time); the old board is *Hard*.

- **Native apps:** optional embedded PNG icons and titles add opt-in desktop shortcuts, with refresh through Storage apps; existing apps and background services remain unchanged.
- **HATi shortcuts:** Panel (formerly Desktop), Gallery, Camera and Admin are packaged with desktop icons; the built-in HATi icon has been removed. Standalone Camera discovers Home Assistant camera entities through Services and opens a paginated picker.
- **LCD-X display:** reduced scanout framebuffers from three to two, saving 2,048,000 bytes of PSRAM at native resolution. Other boards retain three framebuffers.
- **HATi Camera:** separate Rust Eapp for Camera tile JPEG previews and fullscreen viewing, refreshed every two seconds through the shared Home Assistant Services connection. Reuses the bounded media engine; no MJPEG/RTSP streaming or automatic deployment.
- **Native apps:** raised the loaded-image cap from 256 KiB to 320 KiB for the Camera-enabled Desktop. The 512 KiB file cap, PSRAM reserve and per-app heap defaults remain unchanged; only the actual image size is allocated.
- **HATi:** removed the old built-in panel and firmware-owned admin server. HATi now runs through separately installed native apps; shared configuration, stored data, certificate management and native transports remain available.
- **HATi Dart app:** standalone Rust `hatidart.eapp` with a touch dartboard, 501 scoring for up to six players, optional double-out, correction, missed visits and persistent games. Runs borderless fullscreen above the taskbar with a uniformly scaled layout. Requires a `-NativeApps` OS with the backward-compatible fullscreen window extension; existing framed apps remain compatible. Audio is not supported by the current app interface.
- **Native storage apps:** independently built RV32 `.eapp` programs can load from internal storage or microSD, with a versioned window/drawing/event/file interface, a Storage apps launcher, Rust (`no_std`) and C SDKs and counter examples. Native apps are trusted, unsandboxed code. The opt-in `-NativeApps` firmware profile permits PSRAM execution while retaining internal-RAM protection; normal builds reject native execution. Cache maintenance runs on an internal-RAM task stack. The Rust counter is hardware-verified from internal storage on LCD-X revision 3.2, including touch, saving and close/reopen persistence; microSD execution remains unverified on hardware.
- **Taskbar:** Settings → Display can show free system PSRAM and free program-pool space. The values update once per second; `--` means unavailable. Free space can be fragmented, and the pool figure does not include free memory inside running programs.
- **Unit converter:** length, mass, temperature, volume (US), area, speed, data (kB and KiB) and time. Type a value on the big keypad, tap a unit to switch to the next one, *Swap* turns the direction around; a line shows what one unit is worth. In *Start → More programs*. It remembers the last area and units.
- **File manager:** a copy that fails (storage full, read error) no longer leaves a cut-off file or half a folder behind; the recycle bin keeps the origin of all entries, however many.
- **Image viewer:** *1:1* now also shows small images at their real size.
- **App store:** says so when the choice cannot be saved.
- **Calculator:** rounding leftovers like 0.3 − 0.1 − 0.2 show 0; ± after an operator starts a negative number; a digit after % starts a new number.
- **Notes:** files that are not UTF-8 open read-only instead of being damaged on save; Windows line endings are kept; closing with unsaved text asks first.
- **Weather:** a missing value in the forecast no longer shifts the following days.
- **Clock:** a paused timer keeps its remaining time when adjusted; setting the alarm past the current minute no longer rings at once.
- **Paint:** filling an area that already has the colour no longer uses up an undo step.
- **Clock:** the stopwatch keeps at most 99 laps (longer numbers did not fit the list).
- **Solitaire:** *Undo* now also works while the game finishes itself at the end; finishing continues after your next move.

## 1.3 (2026-12-22)

- **Wi-Fi:** the whole system could restart when a second program searched for networks after the first one had been closed (for example Settings, then the Wi-Fi analyzer). This also affected 1.2.
- **Settings survive a reset or power cut:** the internal storage could lose a directory or its allocation table when the power went away in the middle of a save (settings gone, first-run setup open again). Every single-sector write now goes through a small journal and is completed at the next start; space left allocated by an interrupted save is freed.
- **Backup on the microSD card (new):** Settings > Storage backs up settings, appointments, wallpaper, bookmarks and saved games (Doom, Quake, Cube World) into one checked file, on demand or automatically when something changed. *Restore* asks for a second tap and restarts; the first-run setup offers an existing backup. Never included: Wi-Fi passwords, PIN, cookies and browser history. The previous backup is kept.
- **Photo frame (new):** *Always-on* in Settings > Power now has three steps: off, clock, photos. Photos come from `ESP32-OS/Fotos` on the card (or `Fotos`, `Bilder`, `Pictures`, `DCIM`), one per minute at half brightness with a small clock.
- **Alarm:** if memory is short at the minute of the alarm, the clock keeps trying instead of staying silent.
- **Browser:** "Loading ..." could stay on screen forever when a script rebuilt the page while an image was still waiting for its server.
- **build_flash.sh:** Doom and Quake for the Guition were written to the addresses of an older partition table.
- **Smaller system:** the OS image is about 390 KB smaller than 1.2 (Guition: 89 % instead of 96 % of its slot), although many programs were added.
- **Remote control (new):** while the program runs (also minimised), a browser on a PC or phone in the same Wi-Fi shows the screen of the device and controls it with mouse, finger and keyboard. Address with a random key and QR code, new at every start; the lock screen and PIN also apply. Not encrypted, so use it in your own Wi-Fi only. In *Start → More programs → Network*.
- **Internet radio (new):** MP3 stations with title display, volume and automatic reconnect (SRF 3, Radio Swiss Pop, Deutschlandfunk and Radio Paradise preset); add your own stream or .m3u address. Keeps playing when minimised and when the screen is off. MP3 over HTTP only, no AAC. In *Start → More programs → Network*.
- **Files over Wi-Fi: QR code** – tap *QR code* and scan the address with the phone camera.
- **Lock like Windows:** Settings > Power has *Lock after* (off, 1–30 min without touch; the screen stays on and shows the lock screen), *Screen off / Always-on after* and *Sleep after*, plus *Lock now*. *Lock* is also in Start > System.
- **Files over Wi-Fi:** progress bar with percent and speed while uploading or downloading, on the device and in the browser.
- **Chess (new):** play against the computer (three levels), as White or Black, with take-back and promotion menu; the game is saved.
- **Files over Wi-Fi:** a slow or stalled browser can no longer keep the window from closing; ending the program from the task manager also closes the port.
- **Meshtastic (Beta, new):** ESP32-OS can act as a Meshtastic node on the public LongFast channel (EU 868) with an SX1262 LoRa module on the Waveshare pin header: chat, node list, relaying, 10 % airtime limit. Tested on the PC against a chip emulation and a real captured packet; radio not yet tested on hardware.
- **Files over Wi-Fi (new):** while the window is open, any browser in the same Wi-Fi can browse the SD card, download files and upload new ones (address with a random key shown on screen; SD card only, no delete).
- **Calendar appointments:** tap a day to see and add appointments (title, time, reminder from "at start" to "1 day before"); days with appointments show a dot; the reminder pops up as a notification and wakes the screen.
- **News (RSS) (new):** read up to four RSS/Atom feeds as tabs (Tagesschau, SRF News and heise preset), open a story with its text or in the browser, add or remove feeds.
- **Wake-on-LAN (new):** save up to five PCs with name and MAC address and wake them with one tap (magic packet to UDP port 9).
- **Lock screen redesign:** dimmed wallpaper, large smooth clock, battery and alarm as icons, round PIN keys with dots, unlock pill with lock icon.
- **Arrange desktop:** long-press an icon or widget and choose *Arrange desktop*; then drag icons and widgets with your finger, the other icons make room. Tap to finish; the layout is saved.
- **Start menu search:** *Search...* is the first entry of the start menu; without input it lists the recently used programs, typing filters by English and German name, tap or Enter starts. *Restart* moved to *System...*.
- **Dark mode:** Settings > Display > Dark. Windows, buttons and text of all programs turn dark (also the KolibriOS C programs); pictures and strong colors stay.
- **Lock screen:** optional lock screen with always-on display (dimmed clock, date, battery, alarm that moves every minute) and PIN (Settings > Power).
- **Desktop widgets:** clock with date, weather, battery and next alarm as tiles next to the icons (when there is room); tap opens the app, each tile can be switched off in Settings > Display.
- **Battery gauge (Waveshare):** the board measures its battery itself (GPIO20, divider 3.0) – percentage in the taskbar, no soldering.
- **Network tools (new):** network info and internet check, TCP ping, device search and port check in your own network.
- **Wi-Fi analyzer (new):** channel graph with the best channel, list with signal and security, signal history; passive (scan only).
- **Calculator:** tapping the display copies the number to the clipboard.
- **Number Slide:** *Undo move* takes back the last move.
- **Weather:** shows the time of the measurement ("As of 14:30").
- **Notes:** *Delete* moves the open note to the recycle bin (tap twice).
- **Image Viewer:** slideshow (*Show*): the next picture of the folder every 5 seconds.
- **Sudoku:** *Undo* takes back entries one by one (digits, erase, hints).
- **File Manager:** shows the free space of the current device next to the number of objects.
- **Taskbar:** tapping the clock opens the calendar (or brings it to the front).
- **Mine Field:** remembers the best time of a won game; after a win all mines are flagged.
- **Music:** swiping over the title list scrolls it; WAV files with 96 or 192 kHz no longer crash the player.
- **Music:** *Shuffle* plays the titles in a mixed order (each once), *Repeat* switches between off, all titles and the current title.
- **Info:** the About window shows how long the system has been running.
- **Calendar:** shows the ISO week number in front of every week.
- **Calculator:** a small line on the left of the display shows the calculation in progress (for example *12 ×*, after *=* the whole *12 × 3,5 =*).
- **Browser:** the toolbar is taller (40 instead of 30 pixels), so back, forward, stop, reload and the text buttons are easier to hit with a finger; icons sit centred instead of being stretched.
- **Look:** Paint marks the chosen colour with a strong frame and shows the brush size as a sample stroke; Notes shows several lines above the on-screen keyboard while typing (list and buttons step aside until the keyboard is hidden); the taskbar marks the active window with a white bar, dims minimised ones, gives many open windows their program icon and has a larger Wi-Fi button.
- **Browser, JavaScript:** more robust script support – dropdowns in a form no longer show their options twice after a page changes itself (also hidden ones shown later); long promise chains run in slices so the page stays responsive and endless ones no longer freeze the browser; pages that change the text encoding while loading, replace options of a list or reinsert removed elements keep working; site storage (`localStorage`) is tied to the site's origin inside the file.
- **Browser:** leaving or closing the browser stops its downloads in the background; a page whose fetch cannot start shows an error instead of loading forever; sites with many cookies and forms with unusual field names work; history and cookies are saved during browsing (not only when closing) and survive a full storage; a script in a frame that runs out of memory no longer reloads the frame; at most 5 tabs also for links that open a new window; downloads stop at 1 GB or when their tab is closed; copying very long text no longer closes the browser; servers that send extremely slowly or are unreachable no longer hold up the other images of a page.
- **On-screen keyboard:** after hiding it with *Hide*, tapping the text field again brings it back (Notes, text fields such as Rename, the console).
- **Look:** the date and time values in Settings stand in framed fields; Solitaire's German undo button now says *Rückgängig*.
- **Look:** scroll buttons show drawn arrows instead of small text characters; the task manager has taller rows and a readable disabled *End program* button; folders in the start menu show an arrow; Mine Field, Four in a Row, Music and the App store have clearer text, buttons and status markers.
- **Quake:** *New Game* during a game asks in its own menu instead of freezing; volume, sensitivity, brightness and *Always run* from the options menu are kept after leaving Quake.
- **Doom:** walking speed with the stick no longer depends on the *Mouse Sensitivity* slider and stays steady when the frame rate drops; a cut-off `DOOM1.WAD` is reported instead of crashing.
- **Pudding Panic:** a second finger on the pause field pauses the game while the thumb stays on the stick; fingers keep their role when another finger is lifted.
- **Block World:** the world is saved via a new file first, so a power cut while saving keeps the last good world; damaged values in a save are ignored.
- **Images:** CMYK JPEGs show the right colours; JPEGs stored component by component and greyscale JPEGs with unusual sampling decode correctly; prepared GIF, PNG and JPEG files can no longer use up the memory or keep the viewer busy for minutes.
- **Programs (KolibriOS libraries):** text fields, progress bars and scroll bars no longer crash with unusual values; file names with umlauts are saved correctly in the file dialog; settings files that cannot be read are not replaced by empty ones.
- **System:** returning from Doom or Quake after a power cut during start-up no longer ends in a restart loop or an older version; a freshly installed update is kept when a game is started before restarting; touch no longer sticks when the touch controller stops answering; Wi-Fi no longer stays in *connecting* forever and can join networks whose names are not UTF-8; starting without SD card is faster; installing an update no longer blocks settings and storage for seconds; the desktop says so when the settings memory had to be reset.
- **PDF viewer:** prepared or damaged files can no longer hang the viewer or fill its memory: a page stops after 30 seconds or two million drawing steps and shows what is done, marked *incomplete* in the title; files whose cross-reference table points to the wrong places are rebuilt from the objects themselves; *s* and *b* close the outline before stroking; files with more than 5000 pages show “5000+”; zooming at the memory limit no longer redraws the page on every tap.
- **System:** programs that pass unusual values (huge images, offsets at the end of the range, endless buttons or clipboard entries) can no longer crash or freeze the whole system; a program stuck sending to a server that does not read can be closed; file paths with backslashes or drive letters are refused; folder listings that do not fit report "more to come" correctly; setting the read-only flag and a date together works.
- **Unit converter:** length, mass, temperature, volume (US), area, speed, data (kB and KiB) and time. Type a value on the big keypad, tap a unit to switch to the next one, *Swap* turns the direction around; a line shows what one unit is worth. In *Start → More programs*. It remembers the last area and units.
- **First-run setup:** the clock step no longer resets the time that Wi-Fi just set; it only sets the clock if you changed it.
- **Taskbar:** when not all windows fit, the last place shows *+N*; each tap brings up the next hidden window. *100%* battery no longer hides under the keyboard button.
- **Notifications:** notifications shown right after each other no longer overlap, and closed ones free their place at the top at once.
- **File manager:** a copy that fails (storage full, read error) no longer leaves a cut-off file or half a folder behind; the recycle bin keeps the origin of all entries, however many.
- **Image viewer:** *1:1* now also shows small images at their real size.
- **App store:** says so when the choice cannot be saved.
- **Calculator:** rounding leftovers like 0.3 − 0.1 − 0.2 show 0; ± after an operator starts a negative number; a digit after % starts a new number.
- **Notes:** files that are not UTF-8 open read-only instead of being damaged on save; Windows line endings are kept; closing with unsaved text asks first.
- **Weather:** a missing value in the forecast no longer shifts the following days.
- **Clock:** a paused timer keeps its remaining time when adjusted; setting the alarm past the current minute no longer rings at once.
- **Paint:** filling an area that already has the colour no longer uses up an undo step.
- **Clock:** the stopwatch keeps at most 99 laps (longer numbers did not fit the list).
- **Solitaire:** *Undo* now also works while the game finishes itself at the end; finishing continues after your next move.

## 1.2 (2026-12-18)

- **Paint:** draw with your finger in eight colours and three brush sizes, with an eraser, a fill bucket, undo (four steps) and *Save* as PNG to `Zeichnungen` on the microSD card (internal flash without a card). The canvas starts drawing as soon as the finger touches it.
- **Number Slide:** a 4 × 4 sliding number puzzle (swipe or arrow keys, best score kept), in *Start → Games*.
- **Mine Field:** 14 × 8 fields with 18 mines; tap to open (the first tap is always safe), hold to place a flag, or switch *Tap: flag* on. In *Start → Games*.
- **Sudoku:** a new puzzle every time with exactly one solution, three levels, a big number pad, hints, and conflicts shown in red. In *Start → Games*.
- **Four in a Row:** 7 × 6 against the computer, three levels; who starts alternates. In *Start → Games*.
- **Snake:** swipe, tap beside the head or use the arrow keys; the snake grows and speeds up with every apple, best score kept. In *Start → Games*.
- **Pairs:** a memory game with 24 cards showing system icons; fewest moves kept. In *Start → Games*.
- **Solitaire:** Klondike (draw one) for the finger: tap a card, then where it goes; tap it twice to place it automatically. Undo, auto-finish at the end, best time kept. In *Start → Games*.
- **Clock:** new *Stopwatch* tab with tenths of a second and lap times.
- The firmware is about 165 KB smaller: the standard library no longer carries code to turn stack traces into function names (the boards have no debug information to look them up).
- The start menu keeps at most 15 entries; programs that do not fit move to the front of *More programs* (their desktop icon stays).
- For programs: `sys::zeichenflaeche_setzen` marks a drawing area where a finger drags right away instead of scrolling.

## 1.1 (2026-12-14)

- **Guition: updates over Wi-Fi and rollback.** Two firmware slots, the update loads only `guition-esp32os.bin`, checks its SHA-256 and falls back to the old slot if the new one does not start. The partition layout changes: install 1.1 once over USB with the web flasher; Guition settings are lost once.
- **Screen rotation:** *Settings → Display → Rotate screen 180 degrees*, also for Doom, Quake and screenshots; touch follows the rotation.
- **Browser, memory:** large pages with many pictures (for example 20min.ch) load: pages left behind no longer keep loading in the background, big pictures are decoded smaller, and pictures that do not fit are left out instead of stopping the page. HTML is cut off by free memory instead of always after 512 KB; a page that runs out of JavaScript memory is reloaded without JavaScript (this no longer hangs on the Guition).
- **Browser, CSS:** rounded corners (`border-radius`), shadows (`box-shadow`) and `display: grid` columns; transitions jump to their end state. Changing a class from JavaScript now takes effect.
- **PDF viewer:** embedded fonts (TrueType, CFF, Type 1) are drawn instead of the system font, fax images (CCITT group 3 and 4) are shown, and files over 4 MB open (read in blocks; limit 2 GB).
- Stability (2-hour stress test on the Guition, cross-check on the Waveshare): 17 faults fixed, among them start menu taps, game switching, large programs starting next to music, and Doom loading its WAD straight from the microSD card (1.9 s instead of a 39 s copy).
- JavaScript (QuickJS) is compiled for size so both images fit their slots again; scripts may run a little slower.

## 1.0.9 (2026-12-06)

- Guition: the picture no longer freezes in the browser. The picture processor (PPA) sometimes never finished a job while pages loaded; the CPU now scales and rotates the desktop itself, as on the Waveshare.
- Browser: when a page needs more memory than the browser has, the status bar says "Error loading: not enough memory (page too large)" instead of "no connection". Errors of embedded frames (for example a blocked consent frame) no longer turn the bar red.

## 1.0.8 (2026-12-05)

- New board, contributed by aramix (PR #3): Guition JC4880P443C_I_W (4.3" 480×800 ST7701, 16 MB flash), selected at build time; the Waveshare board stays the default. On the Guition the 640×360 desktop is shown scaled ×1.25 with black bars, log and flashing use the USB Serial/JTAG port, and updates over Wi-Fi are off. New build script for macOS/Linux: `esp32/firmware/build_flash.sh --board guition|waveshare`.

## 1.0.7 (2026-11-29)

- Browser: the status bar follows the language setting – English by default ("Loading …", "Page too large – cut off after 512 KB", "JavaScript memory full – page shown without JavaScript", "Error loading: no connection" and so on), German when the system language is German.
- Browser: the detail line on the error page ("Connection refused", "Address … not found (DNS error) …", "Secure connection … failed (TLS) …") also follows the language setting; before it was always German.
- Browser: the notes in the status bar belong to the tab that is loading (before, two tabs loading at the same time could mix them up).
- Taskbar: a tap while the taskbar redraws can no longer switch to the wrong window when another window closes at the same moment.
- Log (developer tool): lines written while a screenshot is sent over the serial line are kept and printed afterwards instead of being lost.
- Wikipedia on the board: the "connection aborted" seen once during the 1.0.6 work did not come back in the board test (en.wikipedia.org/wiki/Germany loads, cut off after 512 KB as intended); the cause of that one failure is not known, read errors are now logged with their cause.

## 1.0.6 (2026-11-29)

- On-screen keyboard: fast typing no longer loses letters. The system kept only one pressed key per window, so a second fast tap overwrote the first; now up to 32 taps wait in line. Switching to capitals or numbers redraws the keys in place, so the keyboard is never shown half drawn and taps during the switch still count. Measured: 10 minutes of fast typing (20 keys per second, two fingers) in Notes and in the browser, no crash and the right text. The crash that was reported while typing fast could not be reproduced; these are the input faults found while looking for it.
- No more light-blue flash when the board starts (166 ms of empty background before the first window). Windows are no longer shown half drawn: while a program redraws, the screen keeps the previous picture for up to 100 ms. Programs that redraw all the time still update at least every 100 ms.
- Browser: a thin status bar at the top says what is happening instead of a blank white page: "Lädt … N KB" while loading, a note when a page was cut off after 512 KB or shown without JavaScript (JavaScript memory full, or the page did not appear in time), and the reason when loading fails (no connection, timeout, certificate invalid, address not found, connection aborted). The texts are in German only for now.
- Start menu: opening and closing it quickly no longer loses taps or leaves it open by mistake (on the board 20 of 20 quick taps arrived). The open menu no longer shows up as a taskbar entry.
- Taskbar: every open window gets an entry (before, the third of three windows had none); entries get narrower when needed and keep their order.
- A tap on a button is no longer lost when the program redraws between press and release.
- Music player: the "No music files" note is no longer cut off. Task manager: "Fäden" with umlaut.
- Support: a Ko-fi link in the README and in the footer of the web flasher. ESP32-OS stays free and open source.
- Measured: two 75-minute endurance runs during this work (all programs, Start menu, browser, sleep mode): 0 crashes, 0 restarts, internal RAM stable (218 → 214 KB).

## 1.0.5 (2026-11-28)

- Music player: also plays Ogg Vorbis files (.ogg, .oga) with stb_vorbis 1.25 (MIT / public domain). Broken or cut-off files end with a message or at the last readable part, never with a crash.
- New App store: Doom and Quake can be removed and installed again over Wi-Fi from the latest GitHub release (HTTPS, SHA-256 from SHA256SUMS). Pudding Panic, Cube World, PasswordGen, TinyHashView and the example programs can be removed from and put back into the Start menu and desktop; they stay part of the firmware. The core system cannot be removed. Removing Doom or Quake asks for a second tap.
- App store: a download that fails or does not match its checksum leaves the game marked as not installed (never a half-written image). A Wi-Fi update and the App store never write to flash at the same time.
- Browser: the JavaScript button is translated ("No JS" / "With JS" in English).
- Start menu: the App store is under *More programs...*.
- Browser: no more half-minute freezes at the end of very large pages. The browser's memory manager now finds free blocks in a tree sorted by address (same placement as before, so no extra waste) instead of walking a long list. Measured on 30 test pages: no page ends early, no freeze, no restart.
- Stability: with system memory almost full, the system no longer stops; programs and windows are refused instead (40-minute test with only 600 KB left: 0 crashes).

## 1.0.4 (2026-11-27)

- Weather: new app with current weather and a 5-day forecast from Open-Meteo (no API key). Choose the place by touch in the app or in *Settings → Weather place*; without Wi-Fi it says so. Icon on the desktop and in the Start menu.
- On-screen keyboard: typing in Notes redraws only the text area, about 31 to 33 frames per second instead of 24 to 30.
- A program that cannot start (for example not enough memory) now shows a message with the reason instead of doing nothing.
- Music player: also plays WAV files (8 and 16 bit PCM, mono and stereo) and MIDI files (.mid, format 0 and 1, with a small built-in synthesizer); an empty folder says "No music files (MP3, WAV, MIDI)" and names the folder on a second line.
- Console: no more "File '/sys/settings/.shell' not found" at every start.
- Taskbar: long titles end with "..". File manager: in the recycle bin only "Recycle bin" is highlighted.
- Texts no longer contain characters the system font cannot show (boxes instead of "..." and "-").
- Stability: a program that is force-closed while it holds its own memory lock is now really ended; before, its memory stayed reserved and large programs (browser) could no longer start.
- Memory: opening the Start menu no longer leaves about 108 KB of PSRAM behind each time (about 1 MB per hour of heavy use, also in 1.0.3), and starting a program no longer leaves a few bytes of internal RAM behind (about 7–9 KB per 75 minutes of heavy use, also in 1.0.3). Programs no longer start when system memory is almost full, and an almost full system memory no longer restarts the board. Measured: 75-minute endurance run with all programs, the Start menu, the browser and sleep mode: 0 crashes, internal RAM and PSRAM stable.
- Smoother scrolling: on the desktop the processor enlarges and rotates the picture for the display itself instead of the 2D unit (about 40 MB/s). Swiping in the file manager 25 → 47 frames per second, in the browser 25 → 31.
- Memory: the desktop background picture needs 450 KB less; the browser gets 10.5 instead of 10 MB.
- Windows of original KolibriOS programs no longer open partly behind the taskbar (PasswordGen: the "Generate!" and "Copy" buttons were hidden).
- Image demo: no longer crashes when its picture in internal flash is damaged; the file is checked at start-up and written again.
- Browser: CSS variables (`var()`), `calc()` with one unit, the space syntax of `rgb()`/`hsl()` and logical properties such as `margin-inline-start` now work; `<script type="module">` and import maps are skipped like in a browser without modules; new `document.currentScript`, `ResizeObserver`, `IntersectionObserver`, `new Image()`, `performance.timing`. JavaScript may use up to 6 MB as long as 3 MB stay free for the page. Measured on 30 well-known pages: JavaScript errors 61 → 17, CSS declarations dropped because of `var()` 8677 → about 700; 22 pages load, 8 are cut off at 512 KB of HTML, none ends early.
## 1.0.3 (2026-11-25)

- Browser: tapping the Start button while the browser is open no longer crashes the system. A page that cannot load shows a readable reason (name not found, no connection, timeout) instead of an error code; DNS falls back to 1.1.1.1 when the router's server does not answer.
- Firmware update: connection errors are shown as readable text instead of codes like -28674.
- Stability: a program that uses up its own memory ends with "memory full" instead of taking the system down; windows and buffers are only created when the system keeps a reserve; new network connections need 48 KB of internal RAM.
- Internal RAM under load: about 206 KB free instead of 86 KB (display strips of the desktop and variables of the C programs moved to PSRAM).
- Large programs (browser, PDF viewer, image viewer) start reliably after long use: their memory comes from a pool reserved at start-up, so PSRAM no longer breaks into small pieces.
- A hardware fault in a program (for example a load or store access fault) ends only that program. On the board this protection never triggered before; it now uses the FreeRTOS critical-section counter instead of the interrupt threshold.
- Browser: starting the browser a second time no longer crashes the board (a static lock lived in the heap of the first browser).
- Windows of original KolibriOS programs (PasswordGen, TinyHashView, example GUI) no longer draw into the taller touch title bar; title bars and borders of all windows are complete.
- After a crash and restart, the message names the reason and the memory state at the time.
- File manager: recycle bin with restore; scrolling redraws only the list.
- Taskbar: a window's entry appears together with the window.
- Start button: tapping it again closes the open menu.
- First-run wizard: closing it with the X counts as done; it no longer appears at every start.
- Console: the KolibriOS shell runs in a native console window, and a new Matrix program shows falling characters.
- Shell: output redirection (>, >>), input from a file (<) and pipes (|) for built-in commands; new commands cat, grep, wc, head, tail and sort. Fixed two bugs of the original shell (ls -1, script detection).
- Sleep mode from the Start menu: the screen turns off, a tap wakes the board.

## 1.0.2 (2026-11-24)

- Quake: "New Game" no longer aborts with "progs.dat has wrong version number". The firmware treated the end of the PAK directory as the end of the file; in the shareware `pak0.pak` the game code lies behind the directory and was read as zeros.
- On-screen keyboard: a key is drawn smaller and darker while a finger rests on it, for every key including Shift, Backspace, Space and Enter. Only that key is redrawn.
- Defining a button (function 8) marks only the button as changed instead of the whole window.
- Browser: a page no longer takes the whole system down when internal RAM runs out. A new connection opens only with 32 KB of internal RAM left, otherwise the resource fails with "not enough memory". Closed TCP connections stay 10 s instead of 120 s in TIME_WAIT.

## 1.0.1 (2026-11-23)

- Settings opens again after power-on: it reserves 6 MB instead of 12 MB in one block (in 1.0 the largest free block after power-on was exactly 12 MB, too small for the program). Wallpapers from large photos are scaled down while loading.
- The serial log shows the largest free PSRAM block.

## 1.0 (2026-11-23)

First complete version. Acceptance tests and measurements are documented in `docs/development/PLAN.md` and `docs/nachweise/`.

- Kernel layer with the KolibriOS system functions in Rust, one heap per program, crash isolation, compositor with dirty rectangles, two firmware slots with rollback.
- Original KolibriOS C programs, unchanged: samples, PasswordGen, TinyHashView.
- Touch desktop: icons, taskbar, start menu, gestures, on-screen keyboard (Swiss German, US), English and German interface, first-run wizard.
- Programs: file manager, image viewer (large photos scaled down while decoding), PDF viewer, settings, notes, calculator, clock with alarm and timer, calendar, MP3 player, task manager, screenshot tool.
- Wi-Fi 6 through the ESP32-C6: scan, connect, remembered networks, NTP time.
- Web browser: NetSurf 3.11 with HTTPS, tabs, bookmarks, history, downloads, zoom, forms and JavaScript (QuickJS-ng).
- Games started from the desktop: Pudding-Panik, Würfelwelt, Doom, Quake.
- Firmware update over Wi-Fi from GitHub releases with checksum and rollback.
- Web flasher page and release build script with checks for credentials, development switches and game data.
