package io.github.mikechongcan.superbean.android

import java.io.File
import java.io.IOException
import java.nio.ByteBuffer
import java.nio.charset.CodingErrorAction
import java.security.MessageDigest
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import uniffi.superbean_uniffi.Child
import uniffi.superbean_uniffi.Edit
import uniffi.superbean_uniffi.FileData
import uniffi.superbean_uniffi.FileSource
import uniffi.superbean_uniffi.LedgerException
import uniffi.superbean_uniffi.applyEdit

internal const val LEDGER_ROOT = "/ledger"

internal fun pathParts(path: String): List<String> {
    if (path == LEDGER_ROOT) return emptyList()
    require(path.startsWith("$LEDGER_ROOT/")) { "Path outside the ledger folder" }
    return path.removePrefix("$LEDGER_ROOT/").split('/').also { parts ->
        require(parts.all(::isChildName)) { "Invalid ledger path" }
    }
}

internal fun isChildName(name: String) =
    name.isNotEmpty() && name != "." && name != ".." && name.none { it in "/\\\u0000" }

internal fun checkSource(edit: Edit, bytes: ByteArray) {
    val actual = MessageDigest.getInstance("SHA-256").digest(bytes)
    if (!MessageDigest.isEqual(actual, edit.hash)) throw LedgerException.Changed()
}

internal fun editedBytes(edit: Edit, bytes: ByteArray): ByteArray {
    checkSource(edit, bytes)
    val current = Charsets.UTF_8.newDecoder().onMalformedInput(CodingErrorAction.REPORT)
        .decode(ByteBuffer.wrap(bytes)).toString()
    return applyEdit(edit, current).encodeToByteArray()
}

internal inline fun <T> io(block: () -> T): T = try {
    block()
} catch (e: LedgerException) {
    throw e
} catch (e: Exception) {
    throw LedgerException.Io(e.message ?: "File access failed")
}

interface LedgerFileSource : FileSource {
    suspend fun apply(edit: Edit)
}

class LocalFileSource(root: File) : LedgerFileSource {
    private val root = root.canonicalFile
    private val writeLock = Any()

    private fun file(path: String): File {
        val parts = pathParts(path)
        val resolved = parts.fold(root) { dir, part -> File(dir, part) }.canonicalFile
        if (resolved != root && !resolved.path.startsWith(root.path + File.separator)) {
            throw IOException("Path outside the ledger folder")
        }
        return resolved
    }

    override fun read(path: String) = io {
        val file = file(path)
        FileData(file.readBytes(), file.lastModified() * 1_000_000)
    }

    override fun list(path: String) = io {
        val files = file(path).listFiles() ?: throw IOException("Cannot list the folder")
        files.filter { isChildName(it.name) }.mapNotNull {
            val child = path + "/" + it.name
            val resolved = runCatching { file(child) }.getOrNull() ?: return@mapNotNull null
            Child(it.name, resolved.isDirectory)
        }
    }

    override fun exists(path: String) = io { file(path).exists() }

    override suspend fun apply(edit: Edit): Unit = withContext(Dispatchers.IO) {
        synchronized(writeLock) {
            io {
                val current = file(edit.filename)
                val content = editedBytes(edit, current.readBytes())
                val temp = File.createTempFile(".superbean-", ".tmp", current.parentFile)
                try {
                    temp.outputStream().use {
                        it.write(content)
                        it.fd.sync()
                    }
                    checkSource(edit, current.readBytes())
                    if (!temp.renameTo(current)) throw IOException("Could not replace the ledger file")
                } finally {
                    temp.delete()
                }
            }
        }
    }
}
