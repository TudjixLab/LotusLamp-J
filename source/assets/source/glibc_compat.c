extern int old_libc_start_main(
    int (*main_fn)(int, char **, char **),
    int argc,
    char **argv,
    void (*init)(void),
    void (*fini)(void),
    void (*rtld_fini)(void),
    void *stack_end
);

__asm__(".symver old_libc_start_main,__libc_start_main@GLIBC_2.4");

int __wrap___libc_start_main(
    int (*main_fn)(int, char **, char **),
    int argc,
    char **argv,
    void (*init)(void),
    void (*fini)(void),
    void (*rtld_fini)(void),
    void *stack_end
)
{
    return old_libc_start_main(
        main_fn, argc, argv,
        init, fini, rtld_fini, stack_end
    );
}
