#include <jni.h>
#include <stdlib.h>
#include <unistd.h>

extern int bc_serve(int reader, int writer, const char *home, const char *compat,
                    const char *plugins);

static char *copy_path(JNIEnv *env, jbyteArray input) {
    jsize size = (*env)->GetArrayLength(env, input);
    char *path = malloc((size_t)size + 1);
    if (path == NULL) {
        return NULL;
    }
    (*env)->GetByteArrayRegion(env, input, 0, size, (jbyte *)path);
    if ((*env)->ExceptionCheck(env)) {
        free(path);
        return NULL;
    }
    path[size] = 0;
    return path;
}

JNIEXPORT jint JNICALL Java_io_github_mikechongcan_superbean_android_python_PythonService_serve(
    JNIEnv *env, jobject service, jint reader, jint writer, jbyteArray home_bytes,
    jbyteArray compat_bytes, jbyteArray plugin_bytes) {
    (void)service;
    char *home = copy_path(env, home_bytes);
    char *compat = home == NULL ? NULL : copy_path(env, compat_bytes);
    char *plugins = compat == NULL ? NULL : copy_path(env, plugin_bytes);
    int result = -1;
    if (plugins != NULL) {
        result = bc_serve(reader, writer, home, compat, plugins);
    } else {
        close(reader);
        close(writer);
    }
    free(home);
    free(compat);
    free(plugins);
    return result;
}
