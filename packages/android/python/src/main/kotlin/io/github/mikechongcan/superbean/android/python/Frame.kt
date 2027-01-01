package io.github.mikechongcan.superbean.android.python

import java.io.IOException

internal const val MAX_FRAME = 512 * 1024 * 1024

// BCPL 1 uses a MessagePack tuple [load, call, body].
internal fun frameKind(frame: ByteArray): String {
    var offset = 0
    fun byte(): Int {
        if (offset >= frame.size) throw IOException("Truncated worker frame")
        return frame[offset++].toInt() and 0xff
    }
    if (byte() != 0x42 || byte() != 0x43 || byte() != 0x50 || byte() != 0x4c ||
        byte() != 1 || byte() != 0x93) throw IOException("Invalid worker frame")
    repeat(2) {
        val width = when (byte()) {
            in 0..0x7f -> 0
            0xcc -> 1
            0xcd -> 2
            0xce -> 4
            0xcf -> 8
            else -> throw IOException("Invalid worker frame id")
        }
        offset += width
    }
    var tag = byte()
    if (tag == 0x81) tag = byte()
    if (tag !in 0xa1..0xbf) throw IOException("Invalid worker frame body")
    val length = tag - 0xa0
    if (length > frame.size - offset) throw IOException("Truncated worker frame body")
    return frame.decodeToString(offset, offset + length)
}
