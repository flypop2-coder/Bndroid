#define _GNU_SOURCE
#include <android/asset_manager_jni.h>
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <stdatomic.h>
#include <jni.h>
#include <link.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <sys/mman.h>
#include <unistd.h>

static JavaVM *machine;

JNIEXPORT jint JNICALL JNI_OnLoad(JavaVM *vm, void *reserved) {
    (void)reserved;
    JNIEnv *env = NULL;
    if ((*vm)->GetEnv(vm, (void **)&env, JNI_VERSION_1_6) != JNI_OK || !env)
        return JNI_ERR;
    machine = vm;
    return JNI_VERSION_1_6;
}

JNIEXPORT jint JNICALL Java_org_bndroid_counter_CounterMath_next(JNIEnv *env, jclass type, jint value) {
    (void)env;
    (void)type;
#if BNDROID_CRASH_PROBE
    (void)value;
    // Compiled only for the negative gate. Terminate our own guest process
    // when the Java app first invokes this native method.
    static const char marker[] = "COUNTER_NATIVE_STOP_ARMED\n";
    if (write(STDOUT_FILENO, marker, sizeof(marker) - 1) != sizeof(marker) - 1)
        return -1;
    kill(getpid(), SIGKILL);
    return -1;
#else
    return (jint)((uint32_t)value + 1U);
#endif
}

JNIEXPORT jstring JNICALL Java_org_bndroid_counter_CounterMath_location(JNIEnv *env, jclass type) {
    (void)type;
    Dl_info info;
    if (!dladdr((void *)&JNI_OnLoad, &info) || !info.dli_fname)
        return NULL;
    return (*env)->NewStringUTF(env, info.dli_fname);
}

// Link against the NDK public ABI and read a real entry from the signed APK.
JNIEXPORT jboolean JNICALL Java_org_bndroid_counter_CounterMath_readAsset(JNIEnv *env, jclass type,
                                                                         jobject assets) {
    (void)type;
    AAssetManager *manager = AAssetManager_fromJava(env, assets);
    if (!manager)
        return JNI_FALSE;
    AAsset *asset = AAssetManager_open(manager, "counter.txt", AASSET_MODE_STREAMING);
    if (!asset)
        return JNI_FALSE;
    static const char expected[] = "Bndroid Counter\n";
    char buffer[sizeof(expected)];
    const int size = sizeof(expected) - 1;
    int ok = AAsset_getLength64(asset) == size && AAsset_read(asset, buffer, sizeof(buffer)) == size &&
             !memcmp(buffer, expected, size) && AAsset_read(asset, buffer, 1) == 0;
    AAsset_close(asset);
    asset = AAssetManager_open(manager, "missing.txt", AASSET_MODE_UNKNOWN);
    if (asset) {
        AAsset_close(asset);
        return JNI_FALSE;
    }
    return ok ? JNI_TRUE : JNI_FALSE;
}

// A native client can close the descriptor and continue to use both
// prepopulated aliases. The application reopens and verifies the file.
JNIEXPORT jboolean JNICALL Java_org_bndroid_counter_CounterMath_sharedCounter(JNIEnv *env, jclass type,
                                                                             jstring path) {
    (void)type;
    const char *name = (*env)->GetStringUTFChars(env, path, NULL);
    if (!name)
        return JNI_FALSE;
    int fd = open(name, O_CREAT | O_EXCL | O_RDWR | O_CLOEXEC, 0600);
    (*env)->ReleaseStringUTFChars(env, path, name);
    if (fd < 0)
        return JNI_FALSE;
    const size_t size = sizeof(uint32_t);
    _Atomic uint32_t *first = MAP_FAILED;
    _Atomic uint32_t *second = MAP_FAILED;
    if (ftruncate(fd, size) == 0) {
        first = mmap(NULL, size, PROT_READ | PROT_WRITE, MAP_SHARED | MAP_POPULATE, fd, 0);
        second = mmap(NULL, size, PROT_READ | PROT_WRITE, MAP_SHARED | MAP_POPULATE, fd, 0);
    }
    int ok = close(fd) == 0 && first != MAP_FAILED && second != MAP_FAILED && first != second;
    if (ok)
        ok = atomic_fetch_add(first, 41) == 0 && atomic_fetch_add(second, 1) == 41 &&
             atomic_load(first) == 42;
    if (first != MAP_FAILED && munmap(first, size) != 0)
        ok = 0;
    if (second != MAP_FAILED && munmap(second, size) != 0)
        ok = 0;
    return ok ? JNI_TRUE : JNI_FALSE;
}

// FileChannel opens its PRIVATE views on writable channels. Exercise the
// POSIX path separately with only read access to the original inode.
JNIEXPORT jboolean JNICALL Java_org_bndroid_counter_CounterMath_privateCounter(JNIEnv *env, jclass type,
                                                                              jstring path) {
    (void)type;
    const char *name = (*env)->GetStringUTFChars(env, path, NULL);
    if (!name)
        return JNI_FALSE;
    int fd = open(name, O_RDONLY | O_CLOEXEC);
    (*env)->ReleaseStringUTFChars(env, path, name);
    if (fd < 0)
        return JNI_FALSE;
    const size_t size = sizeof(uint32_t);
    volatile uint32_t *view = mmap(NULL, size, PROT_READ, MAP_PRIVATE, fd, 0);
    int ok = view != MAP_FAILED && *view == 42 &&
             mmap(NULL, size, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0) == MAP_FAILED && errno == EACCES &&
             mmap(NULL, size, PROT_READ | PROT_EXEC, MAP_PRIVATE, fd, 0) == MAP_FAILED && errno == EACCES &&
             mprotect((void *)view, size, PROT_READ | PROT_WRITE) == 0;
    if (ok) {
        *view = 77;
        uint32_t original = 0;
        ok = *view == 77 && pread(fd, &original, size, 0) == (ssize_t)size && original == 42 &&
             mprotect((void *)view, size, PROT_READ | PROT_EXEC) == -1 && errno == EACCES;
    }
    if (close(fd) != 0)
        ok = 0;
    if (ok)
        ok = madvise((void *)view, size, MADV_DONTNEED) == 0 && *view == 42;
    if (view != MAP_FAILED && munmap((void *)view, size) != 0)
        ok = 0;
    return ok ? JNI_TRUE : JNI_FALSE;
}

// A relocated pointer in this very DSO. Cross-check its ELF program header
// against the live VMA after the Android linker has finished relocations.
static JavaVM **const relocated = &machine;
static int in_relro(struct dl_phdr_info *image, size_t size, void *opaque) {
    (void)size;
    if (image->dlpi_addr != *(uintptr_t *)opaque)
        return 0;
    for (size_t i = 0; i < image->dlpi_phnum; i++) {
        const ElfW(Phdr) *p = &image->dlpi_phdr[i];
        uintptr_t start = image->dlpi_addr + p->p_vaddr;
        if (p->p_type == PT_GNU_RELRO && (uintptr_t)&relocated >= start &&
            (uintptr_t)&relocated + sizeof(relocated) <= start + p->p_memsz)
            return 1;
    }
    return 0;
}

JNIEXPORT jlong JNICALL Java_org_bndroid_counter_CounterMath_verify(JNIEnv *env, jclass type, jint uid) {
    (void)type;
    JavaVM *vm = NULL;
    if (getuid() != (uid_t)uid || (*env)->GetJavaVM(env, &vm) != JNI_OK || *relocated != vm)
        return -1;
    Dl_info info;
    if (!dladdr((void *)&JNI_OnLoad, &info))
        return -2;
    uintptr_t base = (uintptr_t)info.dli_fbase;
    if (dl_iterate_phdr(in_relro, &base) != 1)
        return -3;
    FILE *maps = fopen("/proc/self/maps", "re");
    if (!maps)
        return -4;
    char line[512], rights[5];
    int code = 0, data = 0, relro = 0, bad = 0;
    while (fgets(line, sizeof(line), maps)) {
        unsigned long start, end;
        if (sscanf(line, "%lx-%lx %4s", &start, &end, rights) != 3 ||
            (rights[1] == 'w' && rights[2] == 'x')) {
            bad = 1;
            break;
        }
        if (start <= (uintptr_t)&JNI_OnLoad && (uintptr_t)&JNI_OnLoad < end)
            code = !strcmp(rights, "r-xp");
        if (start <= (uintptr_t)&relocated && (uintptr_t)&relocated < end)
            relro = !strcmp(rights, "r--p");
        if (start <= (uintptr_t)&machine && (uintptr_t)&machine < end)
            data = !strcmp(rights, "rw-p");
    }
    bad |= ferror(maps);
    if (fclose(maps) || bad || !code || !data || !relro)
        return -5;
    void *page = mmap(NULL, 4096, PROT_READ | PROT_WRITE | PROT_EXEC, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    if (page != MAP_FAILED) {
        munmap(page, 4096);
        return -6;
    }
    return errno == EACCES ? (jlong)base : -7;
}
