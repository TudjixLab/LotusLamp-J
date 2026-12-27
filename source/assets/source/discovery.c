#include <stdio.h>
#include <stdint.h>
#include <unistd.h>
#include <string.h>
typedef void (*callback)(int,void *);
typedef struct { char path[100]; callback cb; } management;
typedef struct { uint32_t duration; callback cb; uint8_t params[16],mode,pad[7]; } discovery;
extern int BSA_MgtOpenInit(void*), BSA_MgtOpen(void*), BSA_MgtCloseInit(void*), BSA_MgtClose(void*);
extern int BSA_DiscStartInit(void*), BSA_DiscStart(void*);
static int done,count;
static void mgt(int ev,void *data) {}
static void result(int event,void *data){
 if(event==1){__atomic_store_n(&done,1,__ATOMIC_RELEASE);return;}
 if(event!=0 || !data)return;
 unsigned char *p=data;
 __atomic_add_fetch(&count,1,__ATOMIC_RELAXED);
 char name[25]={0};
 memcpy(name,p+9,24);
 if(memcmp(name,"MELK-OC21",9)){
  memset(name,0,sizeof(name));
  for(int i=278;i<517&&p[i]&&i+1+p[i]<=518;i+=1+p[i]){
   if((p[i+1]==8||p[i+1]==9)&&p[i]>=10){
    memcpy(name,p+i+2,p[i]>25?24:p[i]-1);break;
   }
  }
 }
 if(memcmp(name,"MELK-OC21",9))return;
 for(int i=0;name[i];i++)if(name[i]<32||name[i]>126)return;
 printf("FOUND %02X:%02X:%02X:%02X:%02X:%02X %.24s\n",p[0],p[1],p[2],p[3],p[4],p[5],name);
}
int main(void){
 management m={0}; discovery d={0}; uint32_t close[64]={0};
 setvbuf(stdout,NULL,_IONBF,0);
 if(BSA_MgtOpenInit(&m))return 1;
 strcpy(m.path,"/tmp/");m.cb=mgt;
 if(BSA_MgtOpen(&m))return 1;
 int rc=BSA_DiscStartInit(&d);
 if(!rc){
  d.duration=6;d.cb=result;d.mode=0x10;
  rc=BSA_DiscStart(&d);
  if(!rc){
   for(int i=0;i<125&&!__atomic_load_n(&done,__ATOMIC_ACQUIRE);i++)usleep(100000);
   if(!__atomic_load_n(&done,__ATOMIC_ACQUIRE))rc=2;
  }
 }
 if(!BSA_MgtCloseInit(close))BSA_MgtClose(close);
 printf("SCAN %d %d\n",rc,__atomic_load_n(&count,__ATOMIC_RELAXED));
 return rc?1:0;
}
