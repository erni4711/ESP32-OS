/* Copyright (C) 2019-2021 Logaev Maxim (turbocat2001), GPLv2 */
/* Geaendert fuer ESP32-OS (Dezember 2026): Anordnung fuer einen Touchschirm
 * mit 640 Punkten Breite (Fenster 630 breit, Knoepfe 42-44 hoch, SHA-256 in
 * zwei Zeilen, "Copy" erst mit Ergebnis), Farben wie die Programme des
 * Systems, Textfeld ohne Fokus beim Start; beim Start alles leeren;
 * Einfuegen findet die Pruefsumme auch mitten in einem Text, Gross- und
 * Kleinschreibung zaehlt nicht. */

#include <sys/ksys.h>
#include <stdio.h>
#include <stdbool.h>
#include <stdlib.h>
#include <string.h>
#include <cryptal/md5.h>
#include <cryptal/sha1.h>
#include <cryptal/sha256.h>
#include <clayer/dialog.h>
#include <clayer/boxlib.h>

#define TRUE 1;
#define FALSE 0;
#define MAX_HASH_LEN 65 // Максимальная длина строки
#define FELD_LEN 200 /* auch mit Text darum, z. B. "SHA256: ..." */
#define WINDOW_W 630
#define WINDOW_H 280
#define RAND 14
#define ZEILE_Y(i) (30 + 48 * (i))
#define ZEILE_H 42
#define EINF_Y 176
/* Das Feld liegt ganz unten: Dort laesst es die Bildschirmtastatur frei (sie
 * kommt dann oben). So breit, dass eine SHA-256 (64 Stellen) hineinpasst. */
#define VERGL_Y 224
#define FELD_Y (VERGL_Y + 11)
#define FELD_W 518
#define HINWEIS_MD5 "Tap MD5 to calculate."
#define HINWEIS_SHA1 "Tap SHA-1 to calculate."
#define HINWEIS_SHA256 "Tap SHA-256 to calculate."
#define VERSION "%s - thashview 2.6.2"

/* ESP32-OS (kolibri/src/ctext.rs): Text in der Sprache des Systems und in der
 * glatten Schrift; im Stil "KolibriOS" wie im Original. */
extern const char *esp32os_t(const char *englisch, const char *deutsch);
extern int esp32os_alt(void);
extern void esp32os_text(int x, int y, int breite, unsigned farbe, const char *text);

#define EDIT_TEXT_SIZE 0x10000000
#define DATA(type, addr, offset) *((type*)((uint8_t*)addr+offset))

ksys_colors_table_t sys_color_table;

char hash_str_md5[MAX_HASH_LEN]=   HINWEIS_MD5; //Вывод MD5
char hash_str_sha1[MAX_HASH_LEN]=  HINWEIS_SHA1; //Вывод SHA1
char hash_str_sha256[MAX_HASH_LEN]=HINWEIS_SHA256; //Вывод SHA256
char edit_box_buff[FELD_LEN]; // Буффер для ввода
char *filename; // Имя обрабатываемого файла
char *title; // Заголовок окна

enum MYCOLORS // Цвета
{
    GREEN = 0x067D06 | EDIT_TEXT_SIZE,
    RED   = 0xFF0000 | EDIT_TEXT_SIZE,
    BLACK = 0x000000 | EDIT_TEXT_SIZE,
    WHITE = 0xFFFFFF,
    GREY  = 0x919191,
    GRUND = 0xF0F0F0,   // Fenstergrund
    KNOPF = 0xD8D8D8,   // gewoehnlicher Knopf
    HAUPT = 0x3A7BD5,   // Hauptknopf, Rand des Felds mit Fokus
    AUSWAHL = 0xC9D6EA,
    SCHRIFT = 0x202020,
    NEBEN = 0x505860    // Hinweise
};

edit_box hash_edit_box={FELD_W,RAND,FELD_Y,WHITE,AUSWAHL,HAUPT,GREY,EDIT_TEXT_SIZE, FELD_LEN-1, edit_box_buff,NULL,0}; // Создаём структуру edit_box
int md5_flag=0, sha1_flag=0, sha256_flag=0; // Флаги показывающие была ли уже рассчитана котрольная сумма в функции check_sum()

enum BUTTONS // Кнопки в интрефейсе
{
    BTN_QUIT=1,        //Выход
    BTN_MD5 = 10,      //Рассчитать md5-контрольную сумму
    BTN_SHA1 = 20,     //Рассчитать sha1-контрольную сумму
    BTN_SHA256 = 30,   //Рассчитать sha256-контрольную сумму
    BTN_COPY_MD5= 11,  //Скопировать в буффер обмена
    BTN_COPY_SHA1= 21,
    BTN_COPY_SHA256=31,
    BTN_CMP=40,        //Сравнить edit_box и контрольную сумму
    BTN_PASTE=50       //Вставить в edit_box(пока в разработке)
};

void notify_show(char *text)
{
   _ksys_exec("/sys/@notify", text);
}

void* safe_malloc(size_t size) // Безопасный malloc. Показывает уведомление об ошибке и закрывает программу если память не была выделена
{
    void *p=malloc(size);
    if(p==NULL){
       notify_show("'Memory allocation error!' -E");
       exit(0);
    }else{
        return p;
    }
}

void global_var_init(unsigned int size)  // Инициализируются глобальные массивы
{
  filename=safe_malloc(size);
  title=safe_malloc(size+20);
}

/* Функции генерации контрольных сумм */
void md5_hash(FILE* input, BYTE* hash )
{
    int input_size;
    BYTE *temp_buffer;
    temp_buffer=safe_malloc(1024);
    MD5_CTX ctx;
    md5_init(&ctx);
    while((input_size = fread(temp_buffer, 1, 1024, input)) > 0){
                md5_update(&ctx, temp_buffer, input_size);
    }
    md5_final(&ctx, hash);
    free(temp_buffer);
}

void sha1_hash(FILE* input, BYTE* hash )
{
    int input_size;
    BYTE *buffer;
    buffer=safe_malloc(1024);
    SHA1_CTX ctx;
    sha1_init(&ctx);
    while((input_size = fread(buffer, 1, 1024, input)) > 0){
                sha1_update(&ctx, buffer, input_size);
    }
    sha1_final(&ctx, hash);
    free(buffer);
}

void sha256_hash(FILE* input, BYTE* hash )
{
    int input_size;
    BYTE *buffer;
    buffer=safe_malloc(1024);
    SHA256_CTX ctx;
    sha256_init(&ctx);
    while((input_size = fread(buffer, 1, 1024, input)) > 0){
                sha256_update(&ctx, buffer, input_size);
    }
    sha256_final(&ctx, hash);
    free(buffer);
}


BYTE* check_sum(int alg) // Генерируем контрольные суммы используя один из алгоритмов
{
    FILE* input_file;
    BYTE *hash;
    input_file=fopen(filename,"rb");
    hash = safe_malloc(alg);
    switch (alg)
    {
        case MD5_BLOCK_SIZE :
            md5_hash(input_file, hash);
            md5_flag=1;
        break;

        case SHA1_BLOCK_SIZE :
            sha1_hash(input_file, hash);
            sha1_flag=1;
        break;

        case SHA256_BLOCK_SIZE :
            sha256_hash(input_file, hash);
            sha256_flag=1;
        break;
    }
    fclose(input_file);
    return hash;
}

void sprint_hash(BYTE *hash, char* hash_str, int hash_size) //Преобрауем двоичные данные из hash в строку hash_str
{
    char block[3];
    memset(hash_str, 0, MAX_HASH_LEN); // Очищаем строку для strcat
    for(int i=0; i<hash_size; i++)
    {
        sprintf(block,"%02x", hash[i]);
        strcat(hash_str,block);
    }
    free(hash);
}

/* Knopf mit mittiger Beschriftung. */
static void knopf(int x, int y, int w, int h, int id, ksys_color_t farbe, ksys_color_t schrift, const char *text)
{
    _ksys_define_button(x, y, w, h, id, farbe);
    esp32os_text(x, y + (h - 16) / 2, w, schrift, text);
}

/* Eine Zeile: Knopf zum Rechnen, Pruefsumme (64 Stellen in zwei Zeilen),
 * "Copy", sobald es ein Ergebnis gibt. */
static void zeile(int i, const char *name, const char *hash, int da, int btn, int btn_copy)
{
    int y = ZEILE_Y(i), mitte = y + (ZEILE_H - 16) / 2;
    knopf(RAND, y, 92, ZEILE_H, btn, KNOPF, SCHRIFT, name);
    if (strlen(hash) == 64) {
        _ksys_draw_text(hash, RAND + 108, mitte - 9, 32, 0x10000000 | SCHRIFT);
        _ksys_draw_text(hash + 32, RAND + 108, mitte + 9, 32, 0x10000000 | SCHRIFT);
    } else if (da) {
        _ksys_draw_text(hash, RAND + 108, mitte, 0, 0x90000000 | SCHRIFT);
    } else {
        /* Hinweis oder "wird berechnet": erst hier uebersetzt */
        esp32os_text(RAND + 108, mitte, 0, NEBEN, esp32os_t(hash, strncmp(hash, "Tap", 3) ? "Wird berechnet ..." : "Links antippen zum Berechnen"));
    }
    if (da) {
        knopf(WINDOW_W - RAND - 80, y, 80, ZEILE_H, btn_copy, KNOPF, SCHRIFT, esp32os_t("Copy", "Kopieren"));
    }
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

void redraw_window()
{
    if (esp32os_alt()) {
        sprintf(title, *filename == 3 ? "\3" VERSION : VERSION, filename + (*filename == 3));
    } else {
        const char *name = strrchr(filename, '/');
        sprintf(title, "\3%s \342\200\223 %s", esp32os_t("Checksums", "Pr\303\274fsummen"), name ? name + 1 : filename);
    }
    ksys_pos_t schirm = _ksys_screen_size();
    _ksys_start_draw();
    _ksys_create_window((schirm.x + 1 - WINDOW_W) / 2, 4, WINDOW_W, WINDOW_H, title, GRUND, 0x14);
    zeile(0, "MD5", hash_str_md5, md5_flag, BTN_MD5, BTN_COPY_MD5);
    zeile(1, "SHA-1", hash_str_sha1, sha1_flag, BTN_SHA1, BTN_COPY_SHA1);
    zeile(2, "SHA-256", hash_str_sha256, sha256_flag, BTN_SHA256, BTN_COPY_SHA256);
    esp32os_text(RAND, EINF_Y + 14, 0, NEBEN, esp32os_t("Paste or type the checksum to compare with:",
        "Pr\303\274fsumme zum Vergleichen einf\303\274gen oder tippen:"));
    knopf(WINDOW_W - RAND - 80, EINF_Y, 80, 44, BTN_PASTE, KNOPF, SCHRIFT, esp32os_t("Paste", "Einf\303\274gen"));
    edit_box_draw(&hash_edit_box);
    knopf(WINDOW_W - RAND - 80, VERGL_Y, 80, 44, BTN_CMP, HAUPT, WHITE, esp32os_t("Compare", "Pr\303\274fen"));
    _ksys_end_draw();
}

static int hexziffer(char c)
{
    char k = c | 32;
    return (c >= '0' && c <= '9') || (k >= 'a' && k <= 'f');
}

/* Erste Folge von genau 32, 40 oder 64 Hexziffern in den n Zeichen von s,
 * klein geschrieben nach ziel. 0: keine da. */
static int pruefsumme_finden(const char *s, int n, char *ziel)
{
    int i = 0, l, k;
    while (i < n) {
        for (l = 0; i + l < n && hexziffer(s[i + l]); l++);
        if (l == 32 || l == 40 || l == 64) {
            for (k = 0; k < l; k++) {
                ziel[k] = s[i + k] | 32;
            }
            ziel[l] = 0;
            return 1;
        }
        i += l + 1;
    }
    return 0;
}

/* Aus der Zwischenablage. Die Kodierung ist egal: Eine Pruefsumme besteht in
 * jeder aus denselben Zeichen (der Browser legt UTF-8 ab, frueher galt nur
 * cp866 und es geschah nichts). Ohne Pruefsumme bleibt das Feld, wie es ist. */
void paste_to_edit_buffer()
{
    char summe[MAX_HASH_LEN];
    int da = 0, anzahl = _ksys_clip_num();
    if (anzahl > 0) {
        char *blob = _ksys_clip_get(anzahl - 1);
        if ((uintptr_t)blob > 4) { /* sonst Fehlernummer */
            if (DATA(int, blob, 4) == KSYS_CLIP_TEXT) {
                da = pruefsumme_finden(blob + 12, DATA(int, blob, 0) - 12, summe);
            }
            free(blob);
        }
    }
    if (da) {
        memset(edit_box_buff, 0, FELD_LEN);
        strcpy(edit_box_buff, summe);
        edit_box_set_text(&hash_edit_box, edit_box_buff);
        hash_edit_box.text_color = BLACK;
        notify_show((char*)esp32os_t("'Pasted from clipboard!' -I", "'Aus der Zwischenablage eingef\303\274gt' -I"));
    } else {
        notify_show((char*)esp32os_t("'No checksum in the clipboard' -W", "'Keine Pr\303\274fsumme in der Zwischenablage' -W"));
    }
}

void copy_to_clipboard(char *text) // Копировать в буфер обмена
{
    int text_hash_len = strlen(text)/2;
    if(text_hash_len==MD5_BLOCK_SIZE  ||
       text_hash_len==SHA1_BLOCK_SIZE || 
       text_hash_len==SHA256_BLOCK_SIZE) // Если текст является хэш-строкой
    {
        char *temp_buffer=safe_malloc(MAX_HASH_LEN+12); // Выделяем память для времнного буфера
        memset(temp_buffer, 0, MAX_HASH_LEN);   // Зануляем буфер
        DATA(char,temp_buffer,4)=KSYS_CLIP_TEXT;     // Устанавливаем TEXT для буфера(Смещение 4 байта)
        DATA(char,temp_buffer,8)=KSYS_CLIP_CP866;    // Устанавливаем кодировку CP866(Смещение 8 байт)
        strncpy(temp_buffer+12, text, MAX_HASH_LEN-1); // Копируем данные из text во временный буфер(Смещение 12 байт)
        _ksys_clip_set(strlen(text)+12, temp_buffer); // Выполняем системный вызов и перемещаем данные из временного буфера в буфер обмена
        notify_show((char*)esp32os_t("'Copied to clipboard!' -I", "'In die Zwischenablage kopiert' -I"));   
        free(temp_buffer); // Освобожаем временный буфер.
    }
}

void print_pending_calc(char *str) // Выводим сообщение о том что контрольная суммма вычисляется.
{
  strcpy(str, "Please wait! Calculating checksum...");
  redraw_window();
}

/* Stimmt soll mit der Pruefsumme dieser Laenge ueberein? Sie wird erst
 * gerechnet, wenn sie noch fehlt. */
static int hash_compare(const char *soll)
{
    int alg = strlen(soll) / 2;
    char *ist = alg == MD5_BLOCK_SIZE ? hash_str_md5 : alg == SHA1_BLOCK_SIZE ? hash_str_sha1 : hash_str_sha256;
    int da = alg == MD5_BLOCK_SIZE ? md5_flag : alg == SHA1_BLOCK_SIZE ? sha1_flag : sha256_flag;
    if (!da) {
        print_pending_calc(ist);
        sprint_hash(check_sum(alg), ist, alg);
    }
    return !strcmp(soll, ist);
}

/* ESP32-OS: Das Programm ist fest eingebaut, seine globalen Variablen
 * ueberleben das Beenden. Ohne Leeren stuenden (und verglichen sich) beim
 * naechsten Start die Pruefsummen der vorigen Datei. */
static void leeren(void)
{
    md5_flag = sha1_flag = sha256_flag = 0;
    strcpy(hash_str_md5, HINWEIS_MD5);
    strcpy(hash_str_sha1, HINWEIS_SHA1);
    strcpy(hash_str_sha256, HINWEIS_SHA256);
    memset(edit_box_buff, 0, FELD_LEN);
    hash_edit_box.flags = 0;
    hash_edit_box.text_color = BLACK;
    edit_box_set_text(&hash_edit_box, edit_box_buff);
}

int main(int argc, char** argv)
{
    leeren();
    if(argc<2){ // Если аргументов нет, то запускаем диалог выбора фа
        open_dialog* dialog = kolibri_new_open_dialog(OPEN,0, 0, 420, 320);
        OpenDialog_init(dialog);
        OpenDialog_start(dialog); 
        if(dialog->status==SUCCESS){ // Если файл выбран
            /* the dialog gives UTF-8; without the \3 the kernel reads cp866 and
             * finds no file with an umlaut */
            global_var_init(strlen(dialog->openfile_path) + 2);
            sprintf(filename, "\3%s", dialog->openfile_path);
        }else{ // Если файл не выбран
            if (esp32os_alt()) { /* sonst: abgebrochen ist kein Fehler */
                notify_show("'No file selected!' -E");
            }
            exit(0);
        }
        free(dialog);
    }else{
        global_var_init(strlen(argv[1]) + 1);
        strcpy(filename, argv[1]);
    }

    if(NULL==fopen(filename,"rb")){ // Если файла нет или не открывается
        notify_show((char*)esp32os_t("'File not found!' -E", "'Datei nicht gefunden' -E"));
        exit(0);
    }
    if(_ksys_screen_size().x<WINDOW_W){
        notify_show("'Low screen resolution! Program will not display correctrly!' -W");
    }

    char soll[MAX_HASH_LEN];
    int gui_event; // Переменная для хранения события
    uint32_t pressed_button = 0; // Код нажатой кнопки в окне

    _ksys_get_system_colors(&sys_color_table);

    _ksys_set_event_mask(0xC0000027);// Устанавливаем маску событий
    do // Цикл обработки событий
    {
        gui_event = _ksys_get_event(); // Получаем событие
        switch(gui_event){ // Обрабатываем события
            case KSYS_EVENT_NONE:
                break;
            case KSYS_EVENT_REDRAW:
                redraw_window();
                break;
            case KSYS_EVENT_MOUSE:
                feld_maus(&hash_edit_box);
                break;        
            case KSYS_EVENT_KEY:
                hash_edit_box.text_color = BLACK;
                edit_box_key_safe(&hash_edit_box, _ksys_get_key());
                break;
            case KSYS_EVENT_BUTTON: // Событие обработки кнопок
                pressed_button = _ksys_get_button(); // Получение кода нажатой кнопки.
                switch (pressed_button){ // Проверка какая кнопка была нажата
                    case BTN_MD5:
                        print_pending_calc(hash_str_md5);
                        sprint_hash(check_sum(MD5_BLOCK_SIZE),hash_str_md5, MD5_BLOCK_SIZE);
                        break;
                    case BTN_SHA1:
                        print_pending_calc(hash_str_sha1);
                        sprint_hash(check_sum(SHA1_BLOCK_SIZE),hash_str_sha1, SHA1_BLOCK_SIZE);
                        break;
                    case BTN_SHA256:
                        print_pending_calc(hash_str_sha256);
                        sprint_hash(check_sum(SHA256_BLOCK_SIZE),hash_str_sha256, SHA256_BLOCK_SIZE);
                        break;
                    case BTN_COPY_MD5:
                        copy_to_clipboard(hash_str_md5);
                        break;
                    case BTN_COPY_SHA1:
                        copy_to_clipboard(hash_str_sha1);
                        break;
                    case BTN_COPY_SHA256:
                        copy_to_clipboard(hash_str_sha256);
                        break;
                    case BTN_PASTE:
                        paste_to_edit_buffer();
                        break;
                    case BTN_CMP:
                        if (!pruefsumme_finden(edit_box_buff, strlen(edit_box_buff), soll)) {
                            notify_show((char*)esp32os_t("'Not a checksum: it has 32, 40 or 64 characters (0-9, a-f)' -W",
                                "'Keine Pr\303\274fsumme: Sie hat 32, 40 oder 64 Zeichen (0-9, a-f)' -W"));
                        }else if(hash_compare(soll)){
                            notify_show((char*)esp32os_t("'The checksum matches' -OK", "'Die Pr\303\274fsumme stimmt' -OK"));
                            hash_edit_box.text_color = GREEN; // Устанавливаем текст ввода зелёным если контрольная сумма совпадает
                        }else{
                            notify_show((char*)esp32os_t("'The checksum does not match' -W", "'Die Pr\303\274fsumme stimmt nicht' -W"));
                            hash_edit_box.text_color = RED; // Устанавливаем текст ввода красным если контрольная суммы не совпадает
                        }
                        break;
                    case BTN_QUIT:
                        exit(0);
                        break;
                }
                redraw_window();
                break; 
        }
    }while(1);
    return 0;
}
