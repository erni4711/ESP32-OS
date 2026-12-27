
int cmd_ren(char param[]) {
	char* argv[100];
    int argc;
    /*
	argv[0] - path (abs or rel) to file
	argv[1] - new filename
    */

    argc = parameters_prepare(param, argv);
    if (argc != 2) {
        printf(CMD_REN_USAGE);
        parameters_free(argc, argv);
        return TRUE;
    }
    //char *x;
    // argv[1] must be file name, not path 
    if (strrchr(argv[1], '/') != NULL) {
    	//printf("%d %s", x, argv[1]);
    	return FALSE;
    }

    // the kernel renames in place: "ren a.txt A.txt" is the same file, and
    // nothing has to be copied
    char *filename = (char*)malloc(FILENAME_MAX); filename[0] = '\0';
    if (argv[0][0] != '/')
    {
        strcpy(filename, cur_dir);
        strcat(filename, "/");
    }
    strcat(filename, argv[0]);

    kol_struct70 k70;
    k70.p00 = 10;
    k70.p04 = 0;
    k70.p12 = 0;
    k70.p16 = (unsigned) argv[1];
    k70.p20 = 0;
    k70.p21 = filename;
    unsigned result = kol_file_70(&k70);

    parameters_free(argc, argv);
    free(filename);

    return (result == 0);
}
