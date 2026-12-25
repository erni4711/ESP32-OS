/* Copyright (C) 2021- Rustem Gimadutdinov (rgimad), GPLv2 */
/* Geaendert fuer ESP32-OS (Dezember 2026): Anordnung fuer den Finger (Zeilen
 * und Knoepfe 44 hoch, Zeichensaetze als ganze Zeilenstuecke antippbar),
 * Farben wie die Programme des Systems. */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <sys/ksys.h>
#include <clayer/boxlib.h>

#define DATA(type, addr, offset) *((type*)((uint8_t*)addr+offset))
#define X_W(X, W) ((X<<16)+W)
#define Y_H X_W

#define WINDOW_WIDTH 500
#define WINDOW_HEIGHT 224
/* Beschriftung links, Felder rechts; drei Zeilen zu 44, unten die Knoepfe */
#define RAND 16
#define SPALTE 176
#define ZEILE_Y(i) (28 + 44 * (i))
#define UNTEN_Y 168
#define EDIT_BOX_PASSWORD_LEN_MAXLEN 16
#define EDIT_BOX_PASSWORD_GENERATED_MAXLEN 256
#define FONT_SIZE_DEFAULT 0x10000000
#define CHECKBOX_ENABLED 2

const char WINDOW_TITLE[] = "PasswordGen v0.2";

/* ESP32-OS (kolibri/src/ctext.rs): Text in der Sprache des Systems und in der
 * glatten Schrift; im Stil "KolibriOS" wie im Original. */
extern const char *esp32os_t(const char *englisch, const char *deutsch);
extern int esp32os_alt(void);
extern void esp32os_text(int x, int y, int breite, unsigned farbe, const char *text);

ksys_colors_table_t sys_color_table;
const color_t DRAWTEXT_FLAG_DEFAULT = 0x90000000;

edit_box *edit_box_password_len;
char edit_box_password_len_buf[EDIT_BOX_PASSWORD_LEN_MAXLEN];

edit_box *edit_box_password_generated;
char edit_box_password_generated_buf[EDIT_BOX_PASSWORD_GENERATED_MAXLEN];

check_box *check_box_az;
check_box *check_box_AZ;
check_box *check_box_09;
check_box *check_box_spec_char;

enum MYCOLORS {
    GREEN = 0x067D06,
    BLUE  = 0x0000FF,
    RED   = 0xFF0000,
    BLACK = 0x000000,
    WHITE = 0xFFFFFF,
    GREY  = 0x919191,
    GRUND = 0xF0F0F0,   /* Fenstergrund */
    KNOPF = 0xD8D8D8,   /* gewoehnlicher Knopf */
    HAUPT = 0x3A7BD5,   /* Hauptknopf, Haken, Rand des Felds mit Fokus */
    AUSWAHL = 0xC9D6EA,
    SCHRIFT = 0x202020
};

enum BUTTONS {
    BTN_QUIT = 1,
    BTN_GENERATE = 10,
    BTN_COPY = 20,
    /* a-z, A-Z, 0-9, Sonderzeichen */
    BTN_SATZ = 30
};

const char char_set_az[] = "abcdefghijklmnopqrstuvwxyz";
const char char_set_AZ[] = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
const char char_set_09[] = "0123456789";
const char char_set_spec_char[] = "!@#$%^&*_";

char resulting_char_set[75];
char password_generated[EDIT_BOX_PASSWORD_GENERATED_MAXLEN];

/* ---------------------------------------------------------- */

void generate_password_internal(char *dst, int length, int flag_az, int flag_AZ, int flag_09, int flag_spec_char) {
    int i, resulting_char_set_len;
    resulting_char_set[0] = '\0';
    if (flag_az == 0 && flag_AZ == 0 && flag_09 == 0 && flag_spec_char == 0) { return; }
    if (flag_az) { strcat(resulting_char_set, char_set_az); }
    if (flag_AZ) { strcat(resulting_char_set, char_set_AZ); }
    if (flag_09) { strcat(resulting_char_set, char_set_09); }
    if (flag_spec_char) { strcat(resulting_char_set, char_set_spec_char); }
    resulting_char_set_len = strlen(resulting_char_set);
    //debug_printf("resulting_char_set = %s\n", resulting_char_set
    for (i = 0; i < length; i++) {
        dst[i] = resulting_char_set[rand() % resulting_char_set_len];
    }
    dst[length] = '\0';
}

void notify_show(char *text) {
   _ksys_exec("/sys/@notify", text);
}

void* safe_malloc(size_t size) {
    void *p = malloc(size);
    if (p == NULL) {
       notify_show("'Memory allocation error!' -E");
       exit(0);
    } else {
        return p;
    }
}

void copy_to_clipboard(char *text) {
    char *temp_buffer = safe_malloc(EDIT_BOX_PASSWORD_GENERATED_MAXLEN + 12);
    memset(temp_buffer, 0, EDIT_BOX_PASSWORD_GENERATED_MAXLEN);
    DATA(char,temp_buffer,4) = KSYS_CLIP_TEXT;  /* TEXT */
    DATA(char,temp_buffer,8) = KSYS_CLIP_CP866; /* CP866 */
    strncpy(temp_buffer+12, text, EDIT_BOX_PASSWORD_GENERATED_MAXLEN - 1);
    _ksys_clip_set(strlen(text) + 12, temp_buffer);
    notify_show((char*)esp32os_t("'Copied to clipboard!' -I", "'In die Zwischenablage kopiert' -I"));
    free(temp_buffer);
}

edit_box* create_edit_box(unsigned int width, unsigned int left, unsigned int top,
    unsigned int color, unsigned int shift_color, unsigned int focus_border_color,
    unsigned int blur_border_color, unsigned int text_color, unsigned int max,
    char *text, void *mouse_variable, unsigned int flags)
{
    edit_box *eb = (edit_box*)safe_malloc(sizeof(edit_box));
    memset(eb, 0, sizeof(edit_box));
    eb->width = width;
    eb->left = left;
    eb->top = top;
    eb->color = color;
    eb->shift_color = shift_color;
    eb->focus_border_color = focus_border_color;
    eb->blur_border_color = blur_border_color;
    eb->text_color = text_color;
    eb->max = max;
    eb->text = text;
    eb->mouse_variable = mouse_variable;
    eb->flags = flags;
    return eb;   
}

check_box* create_check_box(unsigned int left_s, unsigned int top_s, unsigned int ch_text_margin,
    unsigned int color, unsigned int border_color, unsigned int text_color, char *text, unsigned int flags)
{
    check_box *cb = (check_box*)safe_malloc(sizeof(check_box));
    memset(cb, 0, sizeof(check_box));
    cb->left_s = left_s;
    cb->top_s = top_s;
    cb->ch_text_margin = ch_text_margin;
    cb->color = color;
    cb->border_color = border_color;
    cb->text_color = text_color;
    cb->text = text;
    cb->flags = flags;
    return cb;
}
/* ---------------------------------------------------------- */

/* Knopf mit mittiger Beschriftung. */
static void knopf(int x, int y, int w, int h, int id, ksys_color_t farbe, ksys_color_t schrift, const char *text)
{
    _ksys_define_button(x, y, w, h, id, farbe);
    esp32os_text(x, y + (h - 16) / 2, w, schrift, text);
}

static check_box *satz(int i)
{
    check_box *alle[4] = { check_box_az, check_box_AZ, check_box_09, check_box_spec_char };
    return alle[i & 3];
}

/* Das Textfeld ist nur 22 Punkte hoch: Ein Tipp in die 44 hohe Zeile darum
 * gibt ihm auch den Fokus. */
static void feld_maus(edit_box *feld)
{
    ksys_pos_t p = _ksys_get_mouse_pos(KSYS_MOUSE_WINDOW_POS);
    int x = (short)p.x, y = (short)p.y;
    int links = (int)feld->left, oben = (int)feld->top;
    int daneben = (y >= oben - 11 && y < oben) || (y >= oben + 22 && y < oben + 33);
    if (daneben && x >= links && x < links + (int)feld->width && (_ksys_get_mouse_buttons() & 1)) {
        if (!(feld->flags & ed_focus)) {
            feld->flags |= ed_focus;
            edit_box_draw(feld);
        }
        return;
    }
    edit_box_mouse(feld);
}

static void felder_maus(void)
{
    edit_box *a = edit_box_password_len, *b = edit_box_password_generated;
    int vorher = (a->flags & ed_focus) | (b->flags & ed_focus) << 8;
    feld_maus(a);
    feld_maus(b);
    if (vorher != ((a->flags & ed_focus) | (b->flags & ed_focus) << 8)) {
        /* Wechsel von Feld zu Feld: Das neue meldet seinen Fokus noch einmal,
         * sonst schliesst das verlassene die Bildschirmtastatur. */
        if (a->flags & ed_focus) { edit_box_draw(a); }
        if (b->flags & ed_focus) { edit_box_draw(b); }
    }
}

void redraw_window() {
    int i;
    ksys_pos_t schirm = _ksys_screen_size();
    _ksys_start_draw();
    _ksys_create_window((schirm.x + 1 - WINDOW_WIDTH) / 2, 20, WINDOW_WIDTH, WINDOW_HEIGHT,
        esp32os_alt() ? WINDOW_TITLE : esp32os_t("Passwords", "\3Passw\303\266rter"), GRUND, 0x14);

    esp32os_text(RAND, ZEILE_Y(0) + 14, 0, SCHRIFT, esp32os_t("Password length", "Passwortl\303\244nge"));
    esp32os_text(RAND, ZEILE_Y(1) + 14, 0, SCHRIFT, esp32os_t("Characters", "Zeichen"));
    esp32os_text(RAND, ZEILE_Y(2) + 14, 0, SCHRIFT, esp32os_t("Generated password", "Erzeugtes Passwort"));

    edit_box_draw(edit_box_password_len);
    for (i = 0; i < 4; i++) {
        /* der Knopf selbst ist unsichtbar (Bit 30) und reicht um Haken und Text */
        _ksys_define_button(SPALTE - 6 + 68 * i, ZEILE_Y(1), i < 3 ? 63 : 114, 43, BTN_SATZ + i | 0x40000000, 0);
        check_box_draw2(satz(i));
    }
    edit_box_draw(edit_box_password_generated);

    knopf(SPALTE, UNTEN_Y, 148, 44, BTN_GENERATE, HAUPT, WHITE, esp32os_t("Generate", "Erzeugen"));
    knopf(SPALTE + 156, UNTEN_Y, 100, 44, BTN_COPY, KNOPF, SCHRIFT, esp32os_t("Copy", "Kopieren"));

    _ksys_end_draw();
}

/* create and initialize components */ 
void create_components() {
    /* ESP32-OS: fest eingebaut, globale Variablen ueberleben das Beenden -
     * "Copy" gaebe sonst das Passwort vom letzten Mal heraus */
    edit_box_password_generated_buf[0] = 0;
    edit_box_password_len = create_edit_box(70, SPALTE, ZEILE_Y(0) + 11, WHITE, AUSWAHL, HAUPT, GREY, FONT_SIZE_DEFAULT, EDIT_BOX_PASSWORD_LEN_MAXLEN - 2, edit_box_password_len_buf, NULL, 0/*ed_focus*/);
    edit_box_set_text(edit_box_password_len, "10");

    check_box_az = create_check_box(X_W(SPALTE, 20), Y_H(ZEILE_Y(1) + 12, 20), 8, WHITE, HAUPT, SCHRIFT | FONT_SIZE_DEFAULT, "a-z", CHECKBOX_ENABLED);
    init_checkbox2(check_box_az);

    check_box_AZ = create_check_box(X_W(SPALTE + 68, 20), Y_H(ZEILE_Y(1) + 12, 20), 8, WHITE, HAUPT, SCHRIFT | FONT_SIZE_DEFAULT, "A-Z", CHECKBOX_ENABLED);
    init_checkbox2(check_box_AZ);

    check_box_09 = create_check_box(X_W(SPALTE + 136, 20), Y_H(ZEILE_Y(1) + 12, 20), 8, WHITE, HAUPT, SCHRIFT | FONT_SIZE_DEFAULT, "0-9", CHECKBOX_ENABLED);
    init_checkbox2(check_box_09);

    check_box_spec_char = create_check_box(X_W(SPALTE + 204, 20), Y_H(ZEILE_Y(1) + 12, 20), 8, WHITE, HAUPT, SCHRIFT | FONT_SIZE_DEFAULT, "!@#$%^&*_", 0);
    init_checkbox2(check_box_spec_char);

    edit_box_password_generated = create_edit_box(WINDOW_WIDTH - RAND - SPALTE, SPALTE, ZEILE_Y(2) + 11, WHITE, AUSWAHL, HAUPT, GREY, FONT_SIZE_DEFAULT, EDIT_BOX_PASSWORD_GENERATED_MAXLEN - 2, edit_box_password_generated_buf, NULL, 0/*ed_focus*/);
}

void generate_and_show_password() {
    int f_az, f_AZ, f_09, f_spec, psw_len = atoi(edit_box_password_len_buf);
    if (psw_len == 0 || psw_len >= EDIT_BOX_PASSWORD_GENERATED_MAXLEN - 2) {
        notify_show((char*)esp32os_t("'Incorrect password length' -E", "'Diese L\303\244nge geht nicht' -E"));
    } else {
        f_az = check_box_az->flags & CHECKBOX_ENABLED;
        f_AZ = check_box_AZ->flags & CHECKBOX_ENABLED;
        f_09 = check_box_09->flags & CHECKBOX_ENABLED;
        f_spec = check_box_spec_char->flags & CHECKBOX_ENABLED;
        if (f_az == 0 && f_AZ == 0 && f_09 == 0 && f_spec == 0) {
            notify_show((char*)esp32os_t("'You must choose at least one character set' -E", "'Mindestens eine Zeichenart w\303\244hlen' -E"));
            return;
        }
        generate_password_internal(password_generated, psw_len, f_az, f_AZ, f_09, f_spec);
        edit_box_set_text(edit_box_password_generated, password_generated);
    }
}

int main(int argc, const char *argv[]) {
    int gui_event; /* variable for storing event */
    uint32_t pressed_button = 0; /* code of button pressed in window */
    ksys_oskey_t key; /* for saving pressed key */

    srand(time(0)*2/3); /* seeding the pseudo random number generator*/
    _ksys_get_system_colors(&sys_color_table);
    _ksys_set_event_mask(0xC0000027);
    create_components(); /* create and init some visual components */

    do
    {
        gui_event = _ksys_get_event();
        switch(gui_event)
        {
        case KSYS_EVENT_NONE:
            break;
        case KSYS_EVENT_REDRAW:
            redraw_window();
            break;
        case KSYS_EVENT_MOUSE:
            felder_maus();
            break;        
        case KSYS_EVENT_KEY:
            key = _ksys_get_key();
            edit_box_key_safe(edit_box_password_len, key);
            edit_box_key_safe(edit_box_password_generated, key);
            break;
        case KSYS_EVENT_BUTTON: 
            pressed_button = _ksys_get_button(); 
            switch (pressed_button) 
            {
                case BTN_GENERATE:
                    generate_and_show_password();
                    redraw_window();
                    break;

                case BTN_COPY:
                    copy_to_clipboard(edit_box_password_generated_buf);
                    redraw_window();
                    break;

                case BTN_SATZ:
                case BTN_SATZ + 1:
                case BTN_SATZ + 2:
                case BTN_SATZ + 3:
                    satz(pressed_button - BTN_SATZ)->flags ^= CHECKBOX_ENABLED;
                    redraw_window();
                    break;

                case BTN_QUIT:
                    return 0;
                    break;
            }
        }
    } while(1);
    return 0;
}
