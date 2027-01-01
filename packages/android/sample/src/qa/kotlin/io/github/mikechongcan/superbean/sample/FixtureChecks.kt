package io.github.mikechongcan.superbean.sample

import android.util.Log
import io.github.mikechongcan.superbean.android.python.PythonRunner
import java.io.File
import java.util.zip.ZipInputStream
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONObject
import uniffi.superbean_uniffi.checkMobilePrestart
import uniffi.superbean_uniffi.runFixtures

internal object FixtureChecks {
    suspend fun run(context: DeviceCheckActivity) = withContext(Dispatchers.IO) {
        val pluginsDirectory = SampleFiles.plugins(context)
        checkMobilePrestart(PythonRunner(context, pluginsDirectory), PythonRunner(context, pluginsDirectory))
        Log.i("BeanAndroid", "mobile19_busy_retry=pass")
        val unpacked = File(context.cacheDir, "superbean-fixtures")
        unpacked.deleteRecursively()
        check(unpacked.mkdirs())
        try {
            ZipInputStream(context.assets.open("superbean-fixtures.zip")).use { zip ->
                while (true) {
                    val entry = zip.nextEntry ?: break
                    val file = File(unpacked, entry.name).canonicalFile
                    check(file.path.startsWith(unpacked.canonicalPath + File.separator))
                    if (entry.isDirectory) {
                        file.mkdirs()
                    } else {
                        file.parentFile?.mkdirs()
                        file.outputStream().use(zip::copyTo)
                    }
                }
            }
            val fixtures = File(unpacked, "staged")
            val runner = PythonRunner(context, File(fixtures, "plugins"), isForeground = { context.visible })
            val report = runFixtures(fixtures.path, runner)
            File(context.filesDir, "fixtures-report.json").writeText(report)
            val result = JSONObject(report)
            val failures = result.getJSONArray("failures")
            Log.i("BeanAndroid", "ledgers=${result.getInt("ledgers")} comparisons=${result.getInt("comparisons")} " +
                "queries=${result.getInt("queries")} fixture_failures=${failures.length()} " +
                "native_load_10000_ms=${result.getDouble("load_10000_ms")}")
            val plugins = result.getJSONArray("external_plugin_load_ms")
            for (index in 0 until plugins.length()) {
                val plugin = plugins.getJSONObject(index)
                Log.i("BeanAndroid", "external_plugin=${plugin.getString("fixture")} " +
                    "load_ms=${plugin.getDouble("ms")}")
            }
            for (index in 0 until failures.length()) {
                val failure = failures.getJSONObject(index)
                Log.e("BeanAndroid", "device fixture failed: ${failure.getString("fixture")} " +
                    "${failure.getString("mode")}")
            }
            check(failures.length() == 0) { "${failures.length()} fixture comparisons failed" }
        } finally {
            unpacked.deleteRecursively()
        }
    }
}
