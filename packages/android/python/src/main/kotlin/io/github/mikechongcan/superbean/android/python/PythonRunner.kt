package io.github.mikechongcan.superbean.android.python

import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.ServiceConnection
import android.os.IBinder
import android.os.Message
import android.os.Messenger
import android.os.ParcelFileDescriptor
import android.os.SystemClock
import java.io.DataInputStream
import java.io.DataOutputStream
import java.io.File
import java.io.IOException
import java.util.concurrent.ArrayBlockingQueue
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Semaphore
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread
import uniffi.superbean_uniffi.LedgerException
import uniffi.superbean_uniffi.PluginRunner

/**
 * Use one runner per load. The plugin directory must contain trusted code in app-private storage.
 * A timeout retires the worker for this load because its Python object handles expired.
 */
class PythonRunner(
    private val context: Context,
    plugins: File? = null,
    private val timeoutMs: Long = 5_000,
    private val isForeground: () -> Boolean = { false },
) : PluginRunner {
    private val application = context.applicationContext
    private val pluginDir = plugins?.canonicalFile?.also { dir ->
        val inside = listOf(application.filesDir, application.cacheDir, application.noBackupFilesDir)
            .any { dir.path.startsWith(it.canonicalPath + File.separator) }
        require(inside && dir.isDirectory) { "Use a trusted, app-private plugin directory" }
    }
    private var session: WorkerConnection? = null
    private var active = false
    private var retired = false
    private var startedAt = 0L
    private var ownsWorker = false

    init {
        require(timeoutMs in 1..86_400_000)
    }

    @Synchronized override fun prestart() {
        check(!active && session == null) { "Use one Python runner per load" }
        if (worker.tryAcquire()) {
            ownsWorker = true
            try {
                val connection = WorkerConnection(application, context)
                session = connection
                connection.setImportant(isForeground())
                connection.start(pluginDir, minOf(timeoutMs, 5_000))
            } catch (e: Exception) {
                retire()
                throw LedgerException.Io(e.message ?: "Could not start the Python worker")
            }
        }
    }

    @Synchronized override fun beginLoad(paths: List<String>) {
        check(!active) { "Use one Python runner per load" }
        if (session == null) prestart()
        active = true
        retired = false
    }

    @Synchronized override fun send(frame: ByteArray) {
        if (!active || retired) throw LedgerException.Io("Python worker is unavailable for this load")
        try {
            when (frameKind(frame)) {
                "Cancel" -> {
                    retire()
                    return
                }
                "Run" -> {
                    check(startedAt == 0L) { "A Python plugin is already running" }
                    startedAt = SystemClock.elapsedRealtime()
                    val connection = session ?: throw IOException("A Python worker is already in use")
                    connection.setImportant(isForeground())
                }
                "Contents", "Directory", "FileError" -> check(startedAt != 0L)
                else -> throw IOException("Invalid host message")
            }
            session?.send(frame) ?: throw IOException("Python worker is not connected")
        } catch (e: Exception) {
            retire()
            throw LedgerException.Io(e.message ?: "Could not send to the Python worker")
        }
    }

    @Synchronized override fun poll(timeoutMs: ULong): ByteArray? {
        val worker = session ?: throw LedgerException.Io("Python worker is not connected")
        try {
            worker.setImportant(isForeground())
            val remaining = this.timeoutMs - (SystemClock.elapsedRealtime() - startedAt)
            if (remaining <= 0) throw IOException("Python plugin timed out")
            val reply = worker.poll(minOf(remaining.toULong(), timeoutMs).toLong())
            if (SystemClock.elapsedRealtime() - startedAt >= this.timeoutMs) {
                throw IOException("Python plugin timed out")
            }
            if (reply != null) {
                when (frameKind(reply)) {
                    "Success", "Failure" -> {
                        startedAt = 0
                        worker.setImportant(false)
                    }
                    "Read", "List" -> Unit
                    else -> throw IOException("Invalid worker reply")
                }
            }
            return reply
        } catch (e: Exception) {
            retire()
            throw LedgerException.Io(e.message ?: "Could not read the Python worker reply")
        }
    }

    @Synchronized override fun endLoad() {
        retire()
        active = false
    }

    private fun retire() {
        retired = true
        startedAt = 0
        try {
            session?.close()
        } finally {
            session = null
            if (ownsWorker) {
                ownsWorker = false
                worker.release()
            }
        }
    }

    private companion object {
        val worker = Semaphore(1)
    }
}

internal const val START = 1
internal const val STOP = 2

private class WorkerConnection(
    private val application: Context,
    private val context: Context,
) : AutoCloseable, ServiceConnection {
    private val connected = CountDownLatch(1)
    private val died = CountDownLatch(1)
    private val death = IBinder.DeathRecipient { died.countDown() }
    private val priority = object : ServiceConnection {
        override fun onServiceConnected(name: ComponentName, binder: IBinder) = Unit
        override fun onServiceDisconnected(name: ComponentName) = Unit
    }
    private val intent = Intent(application, PythonService::class.java)
    private val requests = ArrayBlockingQueue<ByteArray>(1)
    private val replies = ArrayBlockingQueue<Result<ByteArray>>(1)
    private var bound = false
    private var boosted = false
    @Volatile private var binder: IBinder? = null
    private var input: DataInputStream? = null
    private var output: DataOutputStream? = null
    private var starter: Thread? = null
    private var reader: Thread? = null
    private var writer: Thread? = null

    override fun onServiceConnected(name: ComponentName, binder: IBinder) {
        this.binder = binder
        connected.countDown()
    }

    override fun onNullBinding(name: ComponentName) = connected.countDown()
    override fun onBindingDied(name: ComponentName) = connected.countDown()
    override fun onServiceDisconnected(name: ComponentName) = died.countDown()

    fun setImportant(enabled: Boolean) {
        if (enabled == boosted) return
        if (enabled) {
            boosted = context.bindService(intent, priority, Context.BIND_AUTO_CREATE or Context.BIND_IMPORTANT)
            if (!boosted) runCatching { context.unbindService(priority) }
        } else {
            boosted = false
            context.unbindService(priority)
        }
    }

    fun start(plugins: File?, waitMs: Long) {
        starter = thread(name = "superbean-bind", isDaemon = true) {
            try {
                connect(plugins, waitMs)
            } catch (e: Exception) {
                replies.offer(Result.failure(e))
            }
        }
    }

    private fun connect(plugins: File?, waitMs: Long) {
        bound = application.bindService(intent, this, Context.BIND_AUTO_CREATE)
        if (!bound) {
            runCatching { application.unbindService(this) }
            throw IOException("Could not bind the Python worker")
        }
        if (!connected.await(waitMs, TimeUnit.MILLISECONDS)) throw IOException("Python worker bind timed out")
        val remote = binder ?: throw IOException("Python service disconnected")
        remote.linkToDeath(death, 0)

        val request = ParcelFileDescriptor.createPipe()
        request[0].use { workerInput ->
            output = DataOutputStream(ParcelFileDescriptor.AutoCloseOutputStream(request[1]))
            val response = ParcelFileDescriptor.createPipe()
            response[1].use { workerOutput ->
                input = DataInputStream(ParcelFileDescriptor.AutoCloseInputStream(response[0]))
                val message = Message.obtain(null, START)
                message.data.putParcelable("input", workerInput)
                message.data.putParcelable("output", workerOutput)
                message.data.putString("plugins", plugins?.path)
                Messenger(remote).send(message)
            }
        }

        val readPipe = input!!
        reader = thread(name = "superbean-pipe-read", isDaemon = true) {
            try {
                while (!Thread.currentThread().isInterrupted) {
                    val size = readPipe.readInt()
                    if (size !in 6..MAX_FRAME) throw IOException("Invalid Python worker frame length")
                    val reply = ByteArray(size)
                    readPipe.readFully(reply)
                    replies.put(Result.success(reply))
                }
            } catch (_: InterruptedException) {
            } catch (e: Exception) {
                replies.offer(Result.failure(e))
            }
        }
        val writePipe = output!!
        writer = thread(name = "superbean-pipe-write", isDaemon = true) {
            try {
                while (!Thread.currentThread().isInterrupted) {
                    val frame = requests.take()
                    writePipe.writeInt(frame.size)
                    writePipe.write(frame)
                    writePipe.flush()
                }
            } catch (_: InterruptedException) {
            } catch (e: Exception) {
                replies.offer(Result.failure(e))
            }
        }
    }

    fun send(frame: ByteArray) {
        if (frame.size > MAX_FRAME || !requests.offer(frame)) {
            throw IOException("Python worker request queue is unavailable")
        }
    }

    fun poll(timeoutMs: Long): ByteArray? {
        val reply = replies.poll(timeoutMs, TimeUnit.MILLISECONDS)
        if (reply != null) return reply.getOrThrow()
        if (died.count == 0L) throw IOException("Python worker stopped")
        return null
    }

    override fun close() {
        starter?.join()
        val remote = binder
        if (remote != null && remote.isBinderAlive) {
            runCatching { Messenger(remote).send(Message.obtain(null, STOP)) }
        }
        runCatching { setImportant(false) }
        if (bound) runCatching { application.unbindService(this) }
        if (remote != null && remote.isBinderAlive) runCatching { died.await(3, TimeUnit.SECONDS) }
        runCatching { remote?.unlinkToDeath(death, 0) }
        reader?.interrupt()
        writer?.interrupt()
        runCatching { input?.close() }
        runCatching { output?.close() }
    }
}
