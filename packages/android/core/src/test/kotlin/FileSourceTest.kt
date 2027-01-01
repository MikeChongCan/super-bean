package io.github.mikechongcan.superbean.android

import java.nio.file.Files
import org.junit.Assert.*
import org.junit.Test

class FileSourceTest {
    @Test fun file1_existsMatchesFilesAndDirectoriesButNotPrefixes() {
        val root = Files.createTempDirectory("ledger").toFile()
        try {
            root.resolve("accounts").mkdir()
            root.resolve("accounts/main.bean").writeText("2026-01-01 open Assets:Cash\n")
            val source = LocalFileSource(root)
            assertTrue(source.exists("/ledger"))
            assertTrue(source.exists("/ledger/accounts"))
            assertTrue(source.exists("/ledger/accounts/main.bean"))
            assertFalse(source.exists("/ledger/account"))
            assertFalse(source.exists("/ledger/accounts/main"))
        } finally {
            root.deleteRecursively()
        }
    }
}
