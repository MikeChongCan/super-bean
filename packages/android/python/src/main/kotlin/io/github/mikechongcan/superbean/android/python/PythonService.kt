package io.github.mikechongcan.superbean.android.python

import android.app.Service
import android.content.Intent
import android.os.Handler
import android.os.IBinder
import android.os.Messenger
import android.os.ParcelFileDescriptor
import android.os.Process
import android.util.Log
import java.io.File
import java.io.IOException
import java.util.UUID
import java.util.zip.ZipInputStream
import kotlin.concurrent.thread

class PythonService : Service() {
    private var started = false

    private external fun serve(input: Int, output: Int, home: ByteArray, compat: ByteArray, plugins: ByteArray): Int

    private fun installRuntime(): File {
        val root = File(filesDir, "superbean-runtime")
        val assetDir = "superbean-python"
        val version = assets.open("$assetDir/version").bufferedReader().use { it.readText().trim() }
        require(version.matches(Regex("[0-9a-f]{64}")))
        val runtime = File(root, version)
        if (runtime.isDirectory) return runtime
        check(root.mkdirs() || root.isDirectory)
        val pending = File(root, "install-${UUID.randomUUID()}")
        check(pending.mkdir())
        try {
            val lib = File(pending, "lib").apply { check(mkdir()) }
            assets.open("$assetDir/python315.zip").use { src ->
                File(lib, "python315.zip").outputStream().use(src::copyTo)
            }
            ZipInputStream(assets.open("$assetDir/runtime.zip")).use { zip ->
                while (true) {
                    val entry = zip.nextEntry ?: break
                    if (entry.isDirectory) continue
                    val file = File(pending, entry.name).canonicalFile
                    if (!file.path.startsWith(pending.canonicalPath + File.separator)) {
                        throw IOException("Invalid Python runtime archive")
                    }
                    file.parentFile?.mkdirs()
                    file.outputStream().use(zip::copyTo)
                }
            }
            if (!pending.renameTo(runtime)) throw IOException("Could not install the Python runtime")
        } finally {
            pending.deleteRecursively()
        }
        root.listFiles()?.filter { it != runtime }?.forEach { it.deleteRecursively() }
        return runtime
    }

    override fun onBind(intent: Intent): IBinder = Messenger(Handler(mainLooper) { message ->
        when (message.what) {
            STOP -> stopWorker()
            START -> {
                @Suppress("DEPRECATION")
                val input = message.data.getParcelable<ParcelFileDescriptor>("input")
                @Suppress("DEPRECATION")
                val output = message.data.getParcelable<ParcelFileDescriptor>("output")
                if (started || input == null || output == null) {
                    input?.close()
                    output?.close()
                } else {
                    started = true
                    val plugins = message.data.getString("plugins").orEmpty()
                    thread(name = "superbean-python") {
                        try {
                            input.use { read ->
                                output.use { write ->
                                    val runtime = installRuntime()
                                    System.loadLibrary("python3.15")
                                    System.loadLibrary("superbean_python_android")
                                    val result = serve(
                                        read.detachFd(), write.detachFd(), runtime.path.encodeToByteArray(),
                                        File(runtime, "compat").path.encodeToByteArray(), plugins.encodeToByteArray(),
                                    )
                                    if (result != 0) Log.e("BeanPython", "Python worker stopped with status $result")
                                }
                            }
                        } catch (e: Exception) {
                            Log.e("BeanPython", "Python worker failed", e)
                        } catch (e: LinkageError) {
                            Log.e("BeanPython", "Python worker libraries failed to load", e)
                        } finally {
                            stopWorker()
                        }
                    }
                }
            }
            else -> return@Handler false
        }
        true
    }).binder

    override fun onDestroy() {
        super.onDestroy()
        stopWorker()
    }

    private fun stopWorker() = Process.killProcess(Process.myPid())
}
