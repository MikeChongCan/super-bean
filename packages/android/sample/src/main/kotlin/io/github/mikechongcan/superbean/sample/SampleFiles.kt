package io.github.mikechongcan.superbean.sample

import android.content.Context
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

internal object SampleFiles {
    fun ledger(context: Context) = File(context.filesDir, "sample-ledger")
    fun plugins(context: Context) = File(context.filesDir, "sample-plugins")

    suspend fun install(context: Context) = withContext(Dispatchers.IO) {
        val template = File(ledger(context), "sample.bean")
        if (!template.exists()) copy(context, "sample.bean", template)
        copy(context, "plugins/sample_plugin.py", File(plugins(context), "sample_plugin.py"))
    }

    private fun copy(context: Context, asset: String, file: File) {
        file.parentFile?.mkdirs()
        val temporary = File.createTempFile(".superbean-", ".tmp", file.parentFile)
        try {
            context.assets.open(asset).use { src -> temporary.outputStream().use(src::copyTo) }
            check(temporary.renameTo(file)) { "Failed to install sample files." }
        } finally {
            temporary.delete()
        }
    }
}
