package io.github.mikechongcan.superbean.android

import android.provider.DocumentsContract.Document
import java.io.FileNotFoundException
import java.io.IOException
import java.security.MessageDigest
import java.util.UUID
import uniffi.superbean_uniffi.LedgerException

internal data class SafRow(
    val id: String, val name: String, val mime: String, val modifiedMs: Long, val flags: Int,
) {
    val directory get() = mime == Document.MIME_TYPE_DIR
    fun supports(flag: Int) = flags and flag != 0
}

internal interface SafFolder {
    fun rows(): List<SafRow>
    fun read(id: String): ByteArray
    fun create(mime: String, name: String): String
    fun write(id: String, bytes: ByteArray)
    fun rename(id: String, name: String): String
    fun delete(id: String)
}

// Publication renames the stage. A journal and backup alone cannot trigger recovery.
private const val TOKEN = "superbean-[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}"
private val stagePattern = Regex("""($TOKEN)\.pending-([0-9a-f]{64})(?:\.[^.]+)?""")
private val legacyPattern = Regex("""($TOKEN)\.stage\.(.+)\.tmp(?:\.[^.]+)?""", RegexOption.DOT_MATCHES_ALL)

private fun digest(bytes: ByteArray) =
    MessageDigest.getInstance("SHA-256").digest(bytes).joinToString("") { "%02x".format(it) }

private data class Stage(val id: String, val token: String, val key: String, val legacy: String? = null) {
    val backup get() = "$token.backup"
    val journal get() = "$token.journal"
}

private fun SafRow.stage(): Stage? {
    if (directory || !name.startsWith("superbean-")) return null
    stagePattern.matchEntire(name)?.let {
        val (token, key) = it.destructured
        return Stage(id, token, key)
    }
    val (token, target) = legacyPattern.matchEntire(name)?.destructured ?: return null
    if (!isChildName(target)) return null
    return Stage(id, token, digest(target.encodeToByteArray()), target)
}

internal fun List<SafRow>.findFile(name: String): SafRow? {
    val matches = filter { it.name == name }
    if (matches.size > 1) throw IOException("Multiple files named $name")
    return matches.singleOrNull()
}

// Some providers append the MIME type's extension to the requested name.
private fun List<SafRow>.findSidecar(name: String): SafRow? {
    val matches = filter { it.name == name || it.name.startsWith("$name.") }
    if (matches.size > 1) throw IOException("Multiple files named $name")
    return matches.singleOrNull()
}

private fun journalBytes(name: String, stage: String, bytes: ByteArray) =
    "$name\u0000$stage\u0000${digest(bytes)}".encodeToByteArray()

internal fun SafFolder.open(requested: String? = null): List<SafRow> {
    val files = rows()
    val pairs = files.mapNotNull { it.stage() }.filter { stage ->
        files.any { !it.directory && (it.name == stage.backup || it.name.startsWith(stage.backup + ".")) }
    }
    for (stage in pairs) {
        try {
            val old = files.findSidecar(stage.backup) ?: continue
            if (old.directory) continue
            val journal = if (stage.legacy == null) files.findSidecar(stage.journal) else null
            val record = journal?.takeUnless { it.directory }?.let { read(it.id) }
            val name = stage.legacy ?: record?.decodeToString(throwOnInvalidSequence = true)
                ?.substringBefore('\u0000') ?: throw IOException("Missing ${stage.journal}")
            if (!isChildName(name) || digest(name.encodeToByteArray()) != stage.key ||
                pairs.count { it.token == stage.token } != 1) {
                throw IOException("Invalid recovery record for ${stage.token}")
            }
            if (record != null && !record.contentEquals(journalBytes(name, stage.id, read(stage.id)))) {
                throw IOException("Staged file changed for $name")
            }
            // Recheck the names after reading the journal and stage. Providers may be remote.
            val current = rows()
            if (current.singleOrNull { it.id == stage.id }?.stage() != stage ||
                current.findSidecar(stage.backup)?.id != old.id ||
                (journal != null && current.findSidecar(stage.journal)?.id != journal.id)) {
                throw IOException("Recovery files changed for $name")
            }
            if (current.any { it.name == name }) {
                // A replacement from another app permanently supersedes this backup.
                delete(stage.id)
                if (journal != null) delete(journal.id)
            } else {
                if (pairs.count { it.key == stage.key } != 1) throw IOException("Ambiguous recovery for $name")
                val restored = rename(old.id, name)
                if (rows().findFile(name)?.id != restored) throw IOException("Unexpected name for $restored")
            }
        } catch (e: Exception) {
            // The name hash identifies the affected file even when its journal cannot be read.
            if (requested != null && digest(requested.encodeToByteArray()) == stage.key) {
                throw IOException("Cannot recover $requested from ${stage.backup}", e)
            }
        }
    }
    return if (pairs.isEmpty()) files else rows()
}

internal fun SafFolder.replace(name: String, change: (ByteArray) -> ByteArray) {
    val initial = open(name)
    val row = initial.findFile(name) ?: throw FileNotFoundException(name)
    if (row.directory || !row.supports(Document.FLAG_SUPPORTS_RENAME) ||
        !row.supports(Document.FLAG_SUPPORTS_DELETE)) {
        throw IOException("This provider cannot replace the ledger file safely")
    }
    val bytes = read(row.id)
    val changed = change(bytes)
    val token = "superbean-${UUID.randomUUID()}"
    val backup = "$token.backup"
    val key = digest(name.encodeToByteArray())
    val temp = create(row.mime, "$token.pending-$key")
    if (initial.any { it.id == temp }) throw IOException("Provider reused an existing document")
    val stage = Stage(temp, token, key)
    var journal: String? = null
    try {
        write(temp, changed)
        val id = create("text/plain", stage.journal)
        if (id == temp || initial.any { it.id == id }) throw IOException("Provider reused an existing document")
        journal = id
        val record = journalBytes(name, temp, changed)
        write(id, record)
        val files = rows()
        if (files.singleOrNull { it.id == temp }?.stage() != stage ||
            files.findSidecar(stage.journal)?.id != id || !record.contentEquals(read(id)) ||
            files.findSidecar(backup) != null || !changed.contentEquals(read(temp))) {
            throw IOException("Could not verify the staged file for $name")
        }
        if (files.findFile(name)?.id != row.id || !bytes.contentEquals(read(row.id))) {
            throw LedgerException.Changed()
        }
    } catch (e: Exception) {
        for (id in listOfNotNull(temp, journal)) {
            try { delete(id) } catch (cleanup: Exception) { e.addSuppressed(cleanup) }
        }
        throw e
    }

    val old: String
    var backupName = backup
    val published: String
    try {
        old = rename(row.id, backup)
        val files = rows()
        backupName = files.singleOrNull { it.id == old }?.name ?: backup
        if (files.findSidecar(backup)?.id != old || files.any { it.name == name } ||
            !bytes.contentEquals(read(old))) throw LedgerException.Changed()
        published = rename(temp, name)
    } catch (e: Exception) {
        // Either rename can take effect before the provider reports failure.
        val restored = try {
            val recovered = open(name)
            recovered.findSidecar(backup) == null && recovered.findFile(name) != null
        } catch (recovery: Exception) {
            e.addSuppressed(recovery)
            false
        }
        if (restored) throw e
        throw IOException("Could not replace $name. Check $name and $backupName.", e)
    }

    var actual = name
    try {
        val files = rows()
        actual = files.singleOrNull { it.id == published }?.name ?: name
        if (files.findFile(name)?.id != published || !changed.contentEquals(read(published)) ||
            old == published || files.findSidecar(backup)?.id != old || !bytes.contentEquals(read(old))) {
            throw IOException("Unexpected document after publication")
        }
    } catch (e: Exception) {
        throw IOException("Could not verify $actual ($published). Original: $backupName ($old).", e)
    }
    try {
        delete(old)
    } catch (e: Exception) {
        throw IOException("Saved $name. Could not confirm removal of $backupName.", e)
    }
    try {
        delete(journal)
    } catch (e: Exception) {
        throw IOException("Saved $name. Could not confirm removal of ${stage.journal}.", e)
    }
}
