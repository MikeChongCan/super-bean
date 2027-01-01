package io.github.mikechongcan.superbean.android.python

import java.io.IOException
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Test

class FrameTest {
    @Test fun readsCompactAndWideIds() {
        val header = "BCPL".encodeToByteArray() + byteArrayOf(1, 0x93.toByte())
        val compact = header + byteArrayOf(1, 2)
        val cancel = compact + 0xa6.toByte() + "Cancel".encodeToByteArray()
        assertEquals("Cancel", frameKind(cancel))
        val wide = header + byteArrayOf(0xcc.toByte(), -1, 0xcd.toByte(), 1, 0)
        val run = wide + byteArrayOf(0x81.toByte(), 0xa3.toByte()) + "Run".encodeToByteArray()
        assertEquals("Run", frameKind(run))
        assertThrows(IOException::class.java) { frameKind(run.copyOf(run.size - 1)) }
    }
}
