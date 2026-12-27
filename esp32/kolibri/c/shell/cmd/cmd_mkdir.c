/* ESP32-OS: the kernel makes the folder. In KolibriOS mkdir was a pointer from
 * libc.obj; here the C library has a function of that name, and jumping to
 * what its first bytes say crashed. */
static int make_dir(char *path) {
	kol_struct70 k70;
	k70.p00 = 9;
	k70.p04 = k70.p12 = k70.p16 = 0;
	k70.p20 = 0;
	k70.p21 = path;
	return kol_file_70(&k70);
}

int cmd_mkdir(char dir[]) {
	unsigned dir_len = strlen(dir);
	if(!dir_len){
		printf(CMD_MKDIR_USAGE);
		return TRUE;
	}

	char *temp = malloc(dir_len+3);
	char *dir_path = strdup(dir);
	ksys_bdfe_t *bdfe = malloc(sizeof(ksys_bdfe_t));
	if(!dir_path || !temp || !bdfe){
		return FALSE;
	}
	
	if(dir[0]=='/' || dir[0]=='\\'){
		temp[0]='\0';
	}else{
		strcpy(temp,".");
	}

	char *pch = strtok(dir_path,"\\/");
	
	while (pch != NULL){
		strcat(temp, "/");
		strcat(temp, pch);
		if(_ksys_file_get_info(temp, bdfe)){
			if(make_dir(temp)){
				printf("\033[0;31;40m  FAIL  %s\n", temp);
			}else {
				printf("\033[0;32;40m  OK    %s\n", temp);
			}
		}else{
			printf("\033[0;33;40m  EXIST %s\n", temp);
		}
		pch = strtok(NULL, "\\/");
	}
	printf("\033[0m");
	free(bdfe);
	free(dir_path);
	free(temp);
	return TRUE;
}