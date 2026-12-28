
void command_history_add() {
    int i;

    if ('\0' == CMD[0]) return;

    CMD_NUM = -1;

    for (i = 0; i < CMD_HISTORY_NUM_REAL; i++)
        if ( 0 == strcmp( CMD_HISTORY[i], CMD ) )
            return;

    for (i = CMD_HISTORY_NUM_REAL; i > 0 ; i--)
        strcpy(CMD_HISTORY[i], CMD_HISTORY[i-1]);

    strcpy(CMD_HISTORY[0], CMD);

    if (CMD_HISTORY_NUM_REAL < CMD_HISTORY_NUM-1)
        CMD_HISTORY_NUM_REAL++;

}


char * insert_string( char s1[], unsigned int pos, const char s2[] )
{
    unsigned int n1 = strlen( s1 );
    unsigned int n2 = strlen( s2 );

    if ( n1 < pos ) pos = n1;

    unsigned int i;
    for (  i = 0; i < n1 - pos; i++ )
    {
        s1[n1 + n2 - i - 1] = s1[n1 - i - 1];
    }

    for ( i = 0; i < n2; i++)
    {
        s1[pos+i] = s2[i];
    }

    s1[n1 + n2] = '\0';

    return s1;
}



/* Dort beginnt das Zeichen vor Byte pos */
static unsigned zeichen_davor(unsigned pos)
{
    unsigned i = 0;

    while (i + zeichen_laenge(CMD + i) < pos)
        i += zeichen_laenge(CMD + i);
    return i;
}

/* Die ganze Zeile vom Schirm nehmen; die Schreibmarke steht bei Byte pos */
static void zeile_weg(unsigned pos, unsigned len)
{
    unsigned i;

    for (i = zeichen_zahl(CMD + pos, len - pos); i > 0; i--)
        printf(" ");
    for (i = zeichen_zahl(CMD, len); i > 0; i--)
        printf("%c %c", 8, 8);
}

/* Die ganze Zeile zeigen, die Schreibmarke danach bei Byte pos */
static void zeile_zeigen(unsigned pos, unsigned len)
{
    unsigned i;

    printf("%s", CMD);
    for (i = zeichen_zahl(CMD + pos, len - pos); i > 0; i--)
        printf("%c", 8);
}

void command_get()
{
    unsigned key;

    unsigned i;
    unsigned cmdLen = 0;
    unsigned cmdPos = 0;
    CMD[0] = '\0';

    int clipNum; // number of clipboard slots
    char* clipBuf; // clipboard buffer
    char clipCopy[255+12];

    for (;;) {
        key = getch();
        if ( 0 != (key & 0xff) ) {
            key &= 0xff;
            switch (key) {
                case 27: // ESC
                    zeile_weg(cmdPos, cmdLen);
                    cmdLen = 0;
                    cmdPos = 0;
                    CMD[0] = '\0';
                    break;

                case 13: // ENTER
                    printf("\n\r");
                    command_history_add();
                    return;

                case 8: // BACKSPACE
                    if (cmdPos > 0)
                        {
                        zeile_weg(cmdPos, cmdLen);
                        i = zeichen_davor(cmdPos);
                        memmove(CMD + i, CMD + cmdPos, cmdLen - cmdPos + 1);
                        cmdLen -= cmdPos - i;
                        cmdPos = i;
                        zeile_zeigen(cmdPos, cmdLen);
                        }
                    break;


                case 9: // TAB
                    break;
                    
                    
                case 22: // Ctrl+V
                    clipNum = _ksys_clip_num();
                    if (clipNum > 0)
                        {
                        clipBuf = _ksys_clip_get(clipNum-1);
    //					printf("Length: %d, Type: %d, Encoding: %d\n", (int) *clipBuf, (int)*(clipBuf+4), (int)*(clipBuf+8));
                        if ( (int) *clipBuf > 0 ) // is clipboard empty?
                            {
                            if ((int)*(clipBuf+4)==0) // text?
                                {
                                if ((int)*(clipBuf+8)==1) // 866 encoding?
                                    {
                                        char *pasteText = clipBuf + 12;
                                        int pasteLen = strlen(pasteText);
                                        // (eine Zeile hat höchstens 255 Bytes, wie beim Tippen)
                                        if (cmdLen + pasteLen > 255)
                                            break;
                                        zeile_weg(cmdPos, cmdLen);
                                        insert_string(CMD, cmdPos, pasteText);
                                        cmdLen = strlen(CMD);
                                        cmdPos += pasteLen;
                                        zeile_zeigen(cmdPos, cmdLen);
                                    }
                                }
                            }
                        }
                    break;

                    
                case 3: // Ctrl+C
                    if ( cmdLen > 0 )
                        {
                        
                        *clipCopy = 12 + cmdLen;
                        *(clipCopy+4)=0;
                        *(clipCopy+8)=1;
                        
                        for (i = 0; i <= cmdLen; i++)
                            *(clipCopy+12+i) = CMD[i];
                            
                        _ksys_clip_set(12+cmdLen, clipCopy);
                        
                        }
                    break;
                    
                    
                default:
                    if (cmdLen < 255)
                        {
                        if ( kol_key_control() & 0x40 ) // �᫨ ������ CapsLock
                            if ( (kol_key_control() & 1) || (kol_key_control() & 2)) // �᫨ ������ ����
                                key = tolower(key);
                            else
                                key = toupper(key);

                        for (i = zeichen_zahl(CMD, cmdPos); i > 0; i--)
                            printf("%c %c", 8, 8);

                        for (i = cmdLen+1; i > cmdPos; i--)
                            CMD[i] = CMD[i-1];

                        CMD[cmdPos] = key;
                        cmdPos++;
                        cmdLen++;
                        zeile_zeigen(cmdPos, cmdLen);
                        }
                    break;

                }
            }
        else
            {
            key = (key>>8)&0xff;
            switch (key)
                {
                case 83: // Del
                    if (cmdPos < cmdLen)
                        {
                            zeile_weg(cmdPos, cmdLen);
                            i = zeichen_laenge(CMD + cmdPos);
                            memmove(CMD + cmdPos, CMD + cmdPos + i, cmdLen - cmdPos - i + 1);
                            cmdLen -= i;
                            zeile_zeigen(cmdPos, cmdLen);
                        }
                    break;


                case 0x47: // Home
                    // move internal cursor and cmdPos to the beginning of the line
                    for (i = zeichen_zahl(CMD, cmdPos); i > 0; i--)
                        printf("%c", 8);
                    cmdPos = 0;
                    break;

                case 0x4F: // End
                    // move internal cursor and cmdPos to the end of the line 
                    for (;cmdPos < cmdLen; cmdPos++) {printf("%c", CMD[cmdPos]);}
                    break;

                case 75: // Left
                    if (cmdPos > 0)
                        {
                            printf("%c", 8);
                            cmdPos = zeichen_davor(cmdPos);
                        }
                    break;


                case 77: // Right
                    if (cmdPos < cmdLen)
                        {
                            i = zeichen_laenge(CMD + cmdPos);
                            for (; i > 0; i--)
                                printf("%c", CMD[cmdPos++]);
                        }
                    break;


                case 72: // Up
                    if (CMD_HISTORY_NUM_REAL > 0 && CMD_NUM >= -1)
                        {

                        zeile_weg(cmdPos, cmdLen);

                        if (CMD_NUM < CMD_HISTORY_NUM_REAL-1)
                            CMD_NUM++;
    /*					else
                            CMD_NUM = 0;
    */
                        printf("%s", CMD_HISTORY[CMD_NUM]);
                        strcpy(CMD, CMD_HISTORY[CMD_NUM]);
                        cmdLen = strlen(CMD);
                        cmdPos = strlen(CMD);

                        }
                
                    break;


                case 80: // Down
                    if (CMD_HISTORY_NUM_REAL > 0 && CMD_NUM >= 0)
                        {

                        zeile_weg(cmdPos, cmdLen);

                        if (CMD_NUM > 0)
                            CMD_NUM--;
    /*					else
                            CMD_NUM = CMD_HISTORY_NUM_REAL-1;
    */
                        printf("%s", CMD_HISTORY[CMD_NUM]);
                        strcpy(CMD, CMD_HISTORY[CMD_NUM]);
                        cmdLen = strlen(CMD);
                        cmdPos = strlen(CMD);

                        }
                    break;


                case 0: // console window closed
                    cmd_exit(NULL);

            } // switch end
        } // if end
    } // for end

}



int command_get_cmd(char cmd[])
{
    unsigned i, len;
    int quote = 0;

    if (CMD[0]=='"')
    quote = 1;

    if (quote == 0)
        {
        for (i=0;;i++)
            {
            cmd[i] = CMD[i];
            if (0 == cmd[i])
                return i;
            if ( iswhite(cmd[i]) )
                {
                cmd[i] = '\0';
                break;
                }
            }
        return i+1;
        }
    else
        {
        len = 0;
        for (i=1;;i++)
            {
            cmd[len] = CMD[i];
            if (0 == cmd[len])
                {
                i--;
                break;
                }
            if ( cmd[len] == '"' )
                {
                cmd[len] = '\0';
                break;
                }
            len++;
            }
        trim(cmd);
        return i+1;
        }
}



typedef int (*handler1_t)(char* arg);



void command_execute()
{
    char cmd[256];
    char args[256];
    unsigned arg;
    int i;
    int result;

    trim(CMD);
    /* ESP32-OS D1: Zeilen mit |, >, >>, < (c/shell_zusatz.c) */
    if (esp32os_umleitung())
        return;
    arg = command_get_cmd(cmd);

    if ( !strlen(cmd) )
        return;

    strcpy(args, CMD+arg);
    trim(args);

    for (i = 0; i < NUM_OF_CMD; i++) {
        if (!strcmp(cmd, COMMANDS[i].name)) {
            result = ((handler1_t)COMMANDS[i].handler)(args);
            if (result == FALSE) {
                printf(UNKNOWN_CMD_ERROR);
            }
            return;
        }
    }

    if ( -1 != alias_search(CMD) ) {
        strcpy(CMD, ALIASES+64*1024+256*alias_search(CMD));
        command_execute();
        return;
    }

    executable_run(cmd, args);

}
