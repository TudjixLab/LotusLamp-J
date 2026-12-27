#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>

typedef void (*cb_t)(int, void *);
typedef struct {
    char path[100];
    cb_t cb;
} mgt_t;

#define API(name) extern int name(void *)
API(BSA_MgtOpenInit);
API(BSA_MgtOpen);
API(BSA_MgtCloseInit);
API(BSA_MgtClose);
API(BSA_BleEnableInit);
API(BSA_BleEnable);
API(BSA_BleClAppRegisterInit);
API(BSA_BleClAppRegister);
API(BSA_BleClConnectInit);
API(BSA_BleClConnect);
API(BSA_BleClSearchInit);
API(BSA_BleClSearch);
API(BSA_BleClCloseInit);
API(BSA_BleClClose);
API(BSA_BleClAppDeregisterInit);
API(BSA_BleClAppDeregister);


API(BSA_BleClCacheLoadInit);
API(BSA_BleClCacheLoad);

API(BSA_BleClWriteInit);
API(BSA_BleClWrite);

static int search_done;
static int write_done;
static uint16_t write_status;
static int target53;
static uint8_t frame[9];
static uint16_t search_status;
static int opened, closed;
static int cache_pending;
static uint8_t cache_event[10];

static void cache_attr(uint8_t *p, uint16_t uuid,
                       uint16_t start, uint16_t end,
                       uint8_t type, uint8_t prop,
                       uint8_t primary)
{
    uint16_t len = 2;
    memcpy(p, &len, 2);
    memcpy(p + 4, &uuid, 2);
    memcpy(p + 20, &start, 2);
    memcpy(p + 22, &end, 2);
    p[24] = type;
    p[25] = 0;
    p[26] = prop;
    p[27] = primary;
}

static int load_static_cache(void)
{
    uint32_t buffer[74] = {0};
    uint8_t *p = (uint8_t *)buffer;
    uint16_t count = 2;

    int rc = BSA_BleClCacheLoadInit(buffer);
    if (rc) return rc;

    memcpy(p + 2, &count, 2);
    memcpy(p + 6, cache_event, 2);
    memcpy(p + 8, cache_event + 4, 6);

    cache_attr(p + 16, 0xFFF0,
               target53 ? 1 : 4,
               target53 ? 6 : 9, 3, 0, 1);
    cache_attr(p + 44, 0xFFF3,
               target53 ? 3 : 9,
               target53 ? 3 : 9,
               1, target53 ? 0x0E : 0x06, 0);

    return BSA_BleClCacheLoad(buffer);
}

static uint16_t conn_id;
static uint8_t client_id;
static uint8_t mac[6];


static void mgt_cb(int event, void *data)
{
    (void)data;
    printf("MGT event=%d\n", event);
}

static void ble_cb(int event, void *data)
{
    const uint8_t *p = data;

    printf("BLE event=%d\n", event);
    if (event == 3 && p) {
        uint16_t write_conn;
        memcpy(&write_conn, p, 2);
        memcpy(&write_status, p + 2, 2);
        printf("GATT WRITE COMPLETE: conn=%u status=%u (0x%04X)\n",
               write_conn, write_status, write_status);
        __atomic_store_n(&write_done, 1, __ATOMIC_RELEASE);
    }


    if (event == 10 && p) {
        memcpy(cache_event, p, sizeof(cache_event));
        __atomic_store_n(&cache_pending, 1, __ATOMIC_RELEASE);
    }


    if (event == 5 && p) {
        memcpy(&search_status, p, 2);
        __atomic_store_n(&search_done, 1, __ATOMIC_RELEASE);
    }

    if (p && (event == 5 || event == 6)) {
        printf("SEARCH event=%d data=", event);
        for (int i=0; i<4; i++)
            printf("%02X ", p[i]);
        puts("");
    }


    if (event == 1 && p &&
        p[4] == client_id &&
        memcmp(p+5, mac, 6) == 0) {
        uint16_t status;
        memcpy(&status,p,2);
        memcpy(&conn_id,p+2,2);
        printf("OPEN status=%u conn_id=%u\n",
               status,conn_id);
        __atomic_store_n(&opened,
            status == 0 ? 1 : -1,
            __ATOMIC_RELEASE);
    }

    if (event == 4 && p &&
        p[4] == client_id &&
        memcmp(p+5,mac,6) == 0)
        __atomic_store_n(&closed,1,
                         __ATOMIC_RELEASE);
}

int main(int argc, char **argv)
{
    unsigned int addr[6];

    #ifdef EXTRA_DEVICE
    if (argc != 4 ||
#else
    if (argc != 3 ||
#endif
        sscanf(argv[1], "%2x:%2x:%2x:%2x:%2x:%2x",
               &addr[0], &addr[1], &addr[2],
               &addr[3], &addr[4], &addr[5]) != 6) {
        fprintf(stderr, "Usage: %s MAC\n", argv[0]);
        return 2;
    }

    for (int i=0; i<6; i++)
        mac[i] = (uint8_t)addr[i];


#ifdef EXTRA_DEVICE
    if (strcmp(argv[3], "53") && strcmp(argv[3], "09")) return 2;
    target53 = !strcmp(argv[3], "53");
#else
    const uint8_t mac53[] = {0xBE,0x69,0xF3,0x55,0x63,0x09};
    const uint8_t mac09[] = {0xBE,0x16,0xB6,0x00,0x00,0x09};

    target53 = memcmp(mac, mac53, 6) == 0;

    if (!target53 && memcmp(mac, mac09, 6) != 0)
        return 2;

#endif
    if (strlen(argv[2]) != 18)
        return 2;

    for (int i = 0; i < 9; i++) {
        unsigned int v;
        if (sscanf(argv[2] + i*2, "%2x", &v) != 1)
            return 2;
        frame[i] = (uint8_t)v;
    }

    if (frame[0] != 0x7E || frame[8] != 0xEF)
        return 2;

    printf("TARGET=%s FRAME=%s\n", argv[1], argv[2]);


    mgt_t mgt;
    uint32_t reg[8] = {0};
    uint8_t *r = (uint8_t *)reg;
    uint8_t req[8] = {0};
    uint32_t cleanup[64] = {0};
    cb_t cb = ble_cb;
    uint8_t dereg;
    uint16_t close_req;
    int rc, result = 1;

    setvbuf(stdout,NULL,_IONBF,0);

    if (BSA_MgtOpenInit(&mgt)) return 1;
    strcpy(mgt.path,"/tmp/");
    mgt.cb = mgt_cb;

    rc = BSA_MgtOpen(&mgt);
    printf("MgtOpen=%d\n",rc);
    if (rc) return 1;


    uint32_t ble_enable[64] = {0};
    int ble_rc = BSA_BleEnableInit(ble_enable);
    if (ble_rc == 0)
        ble_rc = BSA_BleEnable(ble_enable);

    printf("BleEnable=%d\n", ble_rc);
    if (ble_rc != 0)
        goto finish;

    sleep(1);

    if (BSA_BleClAppRegisterInit(reg))
        goto finish;

    /* Application UUID: 16-bit */
    r[0] = 2;
    r[2] = 0x53;
    r[3] = 0xA7;
    memcpy(r+24,&cb,sizeof(cb));

    rc = BSA_BleClAppRegister(reg);
    client_id = r[20];
    printf("Register=%d client_if=%u\n",
           rc,client_id);
    if (rc || !client_id) goto finish;

    if (BSA_BleClConnectInit(req))
        goto deregister;

    req[0] = client_id;
    memcpy(req+1,mac,6);
    req[7] = 1;

    rc = BSA_BleClConnect(req);
    printf("Connect request=%d\n",rc);

    if (!rc) {
        for (int i=0;i<150;i++) {
            if (__atomic_load_n(&opened,
                                __ATOMIC_ACQUIRE))
                break;
            usleep(100000);
        }

        if (__atomic_load_n(&opened,
                            __ATOMIC_ACQUIRE)==1) {
            puts("GATT CONNECTED");

    for (int i = 0; i < 30; i++) {
        if (__atomic_load_n(&cache_pending, __ATOMIC_ACQUIRE))
            break;
        usleep(100000);
    }

    if (__atomic_load_n(&cache_pending, __ATOMIC_ACQUIRE)) {
        printf("STATIC CACHE LOAD=%d\n", load_static_cache());
        usleep(500000);
    }


            uint32_t search[6] = {0};
            int search_rc = BSA_BleClSearchInit(search);

            if (search_rc == 0) {
                memcpy(search, &conn_id, 2);
                search_rc = BSA_BleClSearch(search);
            }

            printf("GATT Search=%d\n", search_rc);

            for (int i=0; i<50; i++) {
                if (__atomic_load_n(&search_done, __ATOMIC_ACQUIRE))
                    break;
                usleep(100000);
            }

            if (__atomic_load_n(&search_done, __ATOMIC_ACQUIRE)
                && search_status == 0) {
                uint32_t write_buf[61] = {0};
                uint8_t *w = (uint8_t *)write_buf;
                uint16_t len = 9;
                uint16_t uuid_len = 2;
                uint16_t service = 0xFFF0;
                uint16_t characteristic = 0xFFF3;


                int wr = BSA_BleClWriteInit(write_buf);
                if (!wr) {
                    memcpy(w, &conn_id, 2);
                    memcpy(w + 4, &uuid_len, 2);
                    memcpy(w + 8, &service, 2);
                    w[28] = 1;
                    memcpy(w + 32, &uuid_len, 2);
                    memcpy(w + 36, &characteristic, 2);
                    w[56] = 1;
                    memcpy(w + 58, &len, 2);
                    memcpy(w + 60, frame, sizeof(frame));
                    wr = BSA_BleClWrite(write_buf);
                }

                printf("WRITE REQUEST=%d\n", wr);

                if (!wr) {
                    for (int i=0; i<50; i++) {
                        if (__atomic_load_n(&write_done,
                                            __ATOMIC_ACQUIRE))
                            break;
                        usleep(100000);
                    }
                }

            } else {
                puts("GATT SEARCH FAILED");
            }


            if (__atomic_load_n(&closed,
                                __ATOMIC_ACQUIRE)) {
                puts("REMOTE DISCONNECTED");
                goto deregister;
            }

            if (__atomic_load_n(&write_done, __ATOMIC_ACQUIRE)
                && write_status == 0) {
                puts("WAITING FOR BLE DELIVERY: 3 seconds");
                sleep(3);
            }

            BSA_BleClCloseInit(&close_req);
            close_req = conn_id;
            rc = BSA_BleClClose(&close_req);
            printf("Close request=%d\n",rc);

            for (int i=0;i<50;i++) {
                if (__atomic_load_n(&closed,
                                    __ATOMIC_ACQUIRE))
                    break;
                usleep(100000);
            }

            result = !__atomic_load_n(&write_done, __ATOMIC_ACQUIRE)
                || write_status != 0
                || rc != 0 ||
                !__atomic_load_n(&closed,
                                 __ATOMIC_ACQUIRE);
        } else {
            puts("GATT CONNECTION FAILED");
        }
    }

deregister:
    BSA_BleClAppDeregisterInit(&dereg);
    dereg = client_id;
    rc = BSA_BleClAppDeregister(&dereg);
    printf("Deregister=%d\n",rc);
    if (rc) result = 1;
    sleep(1);

finish:
    BSA_MgtCloseInit(cleanup);
    rc = BSA_MgtClose(cleanup);
    printf("MgtClose=%d\n",rc);
    return result || rc;
}
