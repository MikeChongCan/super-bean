package io.github.mikechongcan.superbean.android

import android.content.ContentResolver
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import java.io.FileNotFoundException
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import uniffi.superbean_uniffi.Child
import uniffi.superbean_uniffi.Edit
import uniffi.superbean_uniffi.FileData

/** The tree URI comes from ACTION_OPEN_DOCUMENT_TREE. */
class SafFileSource(
    private val resolver: ContentResolver,
    private val tree: Uri,
) : LedgerFileSource {
    private val rootId = DocumentsContract.getTreeDocumentId(tree)
    // A second tree handle must not recover a write that is still in progress.
    private companion object {
        val writeLock = Any()
    }

    private fun uri(id: String): Uri = DocumentsContract.buildDocumentUriUsingTree(tree, id)

    private fun children(id: String, name: String? = null) = synchronized(writeLock) { Folder(id).open(name) }

    private inner class Folder(private val parent: String) : SafFolder {
        override fun rows() = queryChildren(parent)
        override fun read(id: String) = readBytes(uri(id))

        override fun create(mime: String, name: String): String {
            val created = DocumentsContract.createDocument(resolver, uri(parent), mime, name)
                ?: throw IOException("Could not stage the ledger file")
            return DocumentsContract.getDocumentId(created)
        }

        override fun write(id: String, bytes: ByteArray) {
            resolver.openOutputStream(uri(id), "wt")?.use { it.write(bytes) }
                ?: throw IOException("Could not write the staged ledger file")
        }

        override fun rename(id: String, name: String): String {
            val renamed = DocumentsContract.renameDocument(resolver, uri(id), name)
                ?: throw IOException("Could not rename the document to $name")
            return DocumentsContract.getDocumentId(renamed)
        }

        override fun delete(id: String) {
            if (!DocumentsContract.deleteDocument(resolver, uri(id))) throw IOException("Could not delete $id")
        }
    }

    private fun queryChildren(id: String): List<SafRow> {
        val path = DocumentsContract.buildChildDocumentsUriUsingTree(tree, id)
        val projection = arrayOf(
            Document.COLUMN_DOCUMENT_ID,
            Document.COLUMN_DISPLAY_NAME,
            Document.COLUMN_MIME_TYPE,
            Document.COLUMN_LAST_MODIFIED,
            Document.COLUMN_FLAGS,
        )
        return resolver.query(path, projection, null, null, null)?.use { rows ->
            buildList {
                while (rows.moveToNext()) {
                    val name = rows.getString(1) ?: continue
                    if (isChildName(name)) {
                        add(SafRow(rows.getString(0), name, rows.getString(2), rows.getLong(3), rows.getInt(4)))
                    }
                }
            }
        } ?: throw IOException("Cannot list the folder")
    }

    private fun lookup(parts: List<String>): SafRow? {
        var row = SafRow(rootId, "", Document.MIME_TYPE_DIR, 0, 0)
        for (name in parts) {
            if (!row.directory) return null
            row = children(row.id, name).findFile(name) ?: return null
        }
        return row
    }

    private fun readBytes(uri: Uri) =
        resolver.openInputStream(uri)?.use { it.readBytes() }
            ?: throw FileNotFoundException(uri.toString())

    override fun read(path: String) = io {
        val row = lookup(pathParts(path)) ?: throw FileNotFoundException(path)
        if (row.directory) throw IOException("Expected a file")
        FileData(readBytes(uri(row.id)), row.modifiedMs * 1_000_000)
    }

    override fun list(path: String) = io {
        val row = lookup(pathParts(path)) ?: throw FileNotFoundException(path)
        if (!row.directory) throw IOException("Expected a folder")
        children(row.id).map { Child(it.name, it.directory) }
    }

    override fun exists(path: String) = io { lookup(pathParts(path)) != null }

    override suspend fun apply(edit: Edit): Unit = withContext(Dispatchers.IO) {
        synchronized(writeLock) { io { replace(edit) } }
    }

    private fun replace(edit: Edit) {
        val parts = pathParts(edit.filename)
        val name = parts.lastOrNull() ?: throw IOException("Expected a file")
        val parent = lookup(parts.dropLast(1)) ?: throw FileNotFoundException(edit.filename)
        Folder(parent.id).replace(name) { editedBytes(edit, it) }
    }
}
