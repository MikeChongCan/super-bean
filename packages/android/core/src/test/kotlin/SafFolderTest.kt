package io.github.mikechongcan.superbean.android

import java.io.IOException
import org.junit.Assert.*
import org.junit.Test

class SafFolderTest {
    private val ledger = "账簿.tmp ①.bean"
    private val old = "2026-01-01 open Assets:Cash\n"
    private val updated = old + "2026-01-02 note Assets:Cash \"saved\"\n"
    private class Killed : Error()

    private inner class Fake : SafFolder {
        val files = mutableMapOf(ledger to old, "other.tmp" to "unrelated")
        var step = 0
        var fail = -1
        var kill = -1
        var failAfter = -1
        var published = false
        var truncate = false
        var changeName = false
        var addExtension = false
        var reuseExistingId = false
        var rejectJournal = false
        var rejectRestore = false
        var stopAfterBackup = false

        private fun <T> call(operation: () -> T): T {
            if (++step == fail) throw IOException("provider failed at $step")
            val value = operation()
            if (step == kill) throw Killed()
            if (step == failAfter) throw IOException("lost reply at $step")
            return value
        }

        override fun rows() = call {
            files.keys.map { SafRow(it, it, "text/plain", 0, -1) }
        }
        override fun read(id: String) = call {
            if (rejectJournal && ".journal" in id) throw IOException("cannot read journal")
            files.getValue(id).encodeToByteArray()
        }
        override fun create(mime: String, name: String) = call {
            if (reuseExistingId) return@call "other.tmp"
            val target = if (addExtension) "$name.txt" else name
            if (target.encodeToByteArray().size > 255) throw IOException("name too long")
            check(files.put(target, "") == null)
            target
        }
        override fun write(id: String, bytes: ByteArray) = call {
            files[id] = bytes.decodeToString().let { if (truncate) it.dropLast(4) else it }
        }
        override fun rename(id: String, name: String) = call {
            if (rejectRestore && ".backup" in id) throw IOException("cannot restore")
            val publishing = files.getValue(id) == updated && name == ledger
            val target = when {
                publishing && changeName -> "renamed.bean"
                addExtension && name.endsWith(".backup") -> "$name.txt"
                else -> name
            }
            check(target !in files)
            files[target] = files.remove(id)!!
            if (stopAfterBackup && name.endsWith(".backup")) throw Killed()
            if (publishing) published = true
            target
        }
        override fun delete(id: String) = call { check(files.remove(id) != null) }
        fun save() = replace(ledger) { updated.encodeToByteArray() }
    }

    @Test fun safe12_failureAtEachCallPreservesAndIdentifiesCompleteCopy() {
        val calls = Fake().apply { save() }.step
        for (i in 1..calls) for (after in listOf(false, true)) {
            val folder = Fake().apply { if (after) failAfter = i else fail = i }
            val error = try { folder.save(); null } catch (e: Exception) { e }
            val files = folder.files
            val context = "call $i after=$after $files $error"
            assertEquals(context, "unrelated", files["other.tmp"])
            assertTrue(context, files.any { (name, bytes) ->
                bytes in listOf(old, updated) && (name == ledger || error?.message?.contains(name) == true)
            })
            if (folder.published) assertEquals(context, updated, files[ledger])
        }
    }

    @Test fun safe12_failedPublishCheckKeepsAndNamesBothFiles() {
        val folder = Fake().apply { changeName = true }
        val error = assertThrows(IOException::class.java) { folder.save() }
        assertEquals(updated, folder.files["renamed.bean"])
        val backup = folder.files.entries.single { it.value == old }.key
        assertTrue(error.message!!, error.message!!.contains(backup))
        assertTrue(error.message!!, error.message!!.contains("renamed.bean"))
    }

    @Test fun safe12_rejectShortWriteBeforeMovingOriginal() {
        val folder = Fake().apply { truncate = true }
        assertThrows(IOException::class.java) { folder.save() }
        assertEquals(old, folder.files[ledger])
    }

    @Test fun safe15_killAfterEachCallAndReopenOrSave() {
        val result = Fake().apply { save() }
        assertEquals(mapOf(ledger to updated, "other.tmp" to "unrelated"), result.files)
        for (i in 1..result.step) for (saveAgain in listOf(false, true)) {
            val folder = Fake().apply { kill = i }
            assertThrows(Killed::class.java) { folder.save() }
            val expected = if (saveAgain || folder.published) updated else old
            if (saveAgain) folder.save() else folder.open()
            assertEquals("call $i ${folder.files}", expected, folder.files[ledger])
            assertEquals("unrelated", folder.files["other.tmp"])
        }
    }

    @Test fun safe12_createCannotReuseAnotherDocument() {
        val folder = Fake().apply { reuseExistingId = true }
        val before = folder.files.toMap()
        assertThrows(IOException::class.java) { folder.save() }
        assertEquals(before, folder.files)
    }

    @Test fun safe15_recoveryCanItselfBeInterrupted() {
        val token = "superbean-480be278-29ea-4c27-a147-084248ed4cf7"
        fun interrupted() = Fake().apply {
            files.remove(ledger)
            files["$token.backup.txt"] = old
            files["$token.stage.$ledger.tmp.txt"] = updated
        }
        val recovery = interrupted().apply { open() }
        assertEquals(old, recovery.files[ledger])
        for (i in 1..recovery.step) {
            val folder = interrupted().apply { kill = i }
            assertThrows(Killed::class.java) { folder.open() }
            folder.open()
            assertEquals(old, folder.files[ledger])
            assertEquals(updated, folder.files["$token.stage.$ledger.tmp.txt"])
        }
        val folder = Fake().apply { addExtension = true }
        folder.save()
        assertEquals(mapOf(ledger to updated, "other.tmp" to "unrelated"), folder.files)
    }

    @Test fun safe15_repeatedInterruptionIgnoresUnpairedStages() {
        val folder = Fake()
        for (token in listOf("480be278-29ea-4c27-a147-084248ed4cf7", "280be278-29ea-4c27-a147-084248ed4cf7")) {
            folder.files.remove(ledger)
            folder.files["superbean-$token.backup"] = old
            folder.files["superbean-$token.stage.$ledger.tmp"] = updated
            folder.open()
            assertEquals(old, folder.files[ledger])
        }
    }

    @Test fun safe15_backupIsAValidFilename() {
        val folder = Fake()
        folder.files["backup.bean"] = old
        folder.replace("backup.bean") { updated.encodeToByteArray() }
        assertEquals(updated, folder.files["backup.bean"])
    }

    @Test fun safe15_recoveryDoesNotOverwriteOrDeleteForeignFiles() {
        val token = "superbean-480be278-29ea-4c27-a147-084248ed4cf7"
        val folder = Fake()
        folder.files["$token.backup"] = "unrelated backup"
        folder.files["$token.tmp"] = "unrelated temporary file"
        val before = folder.files.toMap()
        folder.open()
        assertEquals(before, folder.files)
        for (i in 1..Fake().apply { save() }.step) {
            val interrupted = Fake().apply { kill = i }
            assertThrows(Killed::class.java) { interrupted.save() }
            if (ledger !in interrupted.files) {
                interrupted.files[ledger] = "external edit"
                val snapshot = interrupted.files.filterKeys {
                    it == ledger || it == "other.tmp" || it.endsWith(".backup")
                }
                interrupted.open()
                assertEquals(snapshot, interrupted.files)
            }
        }
    }

    private fun interrupted(target: String = ledger): Fake {
        val folder = Fake().apply {
            stopAfterBackup = true
            files[target] = old
        }
        assertThrows(Killed::class.java) { folder.replace(target) { updated.encodeToByteArray() } }
        folder.stopAfterBackup = false
        assertFalse(target in folder.files)
        return folder
    }

    @Test fun mobile16_externalEditRetiresPairEvenAfterDeletion() {
        val folder = interrupted()
        val backup = folder.files.entries.single { it.value == old }.key
        folder.files[ledger] = "external"
        folder.open()
        assertEquals("external", folder.files.remove(ledger))
        folder.open()
        assertFalse(ledger in folder.files)
        assertEquals(old, folder.files[backup])
        assertFalse(folder.files.containsValue(updated))
    }

    @Test fun mobile17_recoveryFailureAffectsOnlyThatName() {
        val folder = interrupted().apply { rejectRestore = true }
        assertNotNull(folder.open().findFile("other.tmp"))
        assertThrows(IOException::class.java) { folder.open(ledger) }
        folder.replace("other.tmp") { "saved".encodeToByteArray() }
        assertEquals("saved", folder.files["other.tmp"])
        val error = assertThrows(IOException::class.java) { folder.replace(ledger) { it } }
        assertTrue(error.message!!, error.message!!.contains(ledger))
        folder.rejectRestore = false
        folder.open()
        assertEquals(old, folder.files[ledger])
    }

    @Test fun mobile17_ambiguousRecoveryDoesNotBlockAnotherFile() {
        val folder = interrupted()
        folder.files.putAll(interrupted().files)
        assertNotNull(folder.open().findFile("other.tmp"))
        assertThrows(IOException::class.java) { folder.open(ledger) }
        assertThrows(IOException::class.java) { folder.replace(ledger) { it } }
        assertFalse(ledger in folder.files)
    }

    @Test fun mobile18_255ByteNameSurvivesRecoveryAndReplacement() {
        val name = "账".repeat(83) + "a.bean"
        assertEquals(255, name.encodeToByteArray().size)
        val folder = interrupted(name)
        folder.open()
        assertEquals(old, folder.files[name])
        folder.replace(name) { updated.encodeToByteArray() }
        assertEquals(updated, folder.files[name])
    }

    @Test fun mobile16_legacyPairRetiredWithoutRemovingBackupOrOtherStages() {
        val token = "superbean-480be278-29ea-4c27-a147-084248ed4cf7"
        val foreign = "superbean-280be278-29ea-4c27-a147-084248ed4cf7.stage.$ledger.tmp"
        val folder = Fake()
        folder.files["$token.backup.txt"] = old
        folder.files["$token.stage.$ledger.tmp.txt"] = updated
        folder.files[foreign] = "unsaved"
        folder.open()
        folder.files.remove(ledger)
        folder.open()
        assertEquals(mapOf("other.tmp" to "unrelated", foreign to "unsaved", "$token.backup.txt" to old), folder.files)
    }

    @Test fun mobile16_replacedStageCannotBeDeletedOrUsedForRecovery() {
        val folder = interrupted()
        val stage = folder.files.entries.single { it.value == updated }.key
        folder.files[stage] = "someone else's file"
        folder.files[ledger] = "external"
        folder.open()
        assertEquals("external", folder.files.remove(ledger))
        folder.open()
        assertEquals("someone else's file", folder.files[stage])
        assertFalse(ledger in folder.files)
        assertThrows(IOException::class.java) { folder.open(ledger) }
    }

    @Test fun mobile17_unreadableJournalIdentifiesOnlyItsOwnTarget() {
        val folder = interrupted().apply { rejectJournal = true }
        assertNotNull(folder.open("other.tmp").findFile("other.tmp"))
        assertThrows(IOException::class.java) { folder.open(ledger) }
        assertThrows(IOException::class.java) { folder.replace(ledger) { it } }
        folder.rejectJournal = false
        assertNotNull(folder.open(ledger).findFile(ledger))
    }
}
