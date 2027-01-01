package io.github.mikechongcan.superbean.sample

import android.os.SystemClock
import android.util.Log
import io.github.mikechongcan.superbean.android.AndroidLedger
import io.github.mikechongcan.superbean.android.LocalFileSource
import io.github.mikechongcan.superbean.android.python.PythonRunner
import java.io.File
import kotlinx.coroutines.async
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import uniffi.superbean_uniffi.Kind
import uniffi.superbean_uniffi.LedgerException

internal object DeviceChecks {
    suspend fun run(context: DeviceCheckActivity) {
        SampleFiles.install(context)
        val source = LocalFileSource(SampleFiles.ledger(context))
        val entry = "/ledger/sample.bean"
        val plain = AndroidLedger.load(entry, source)
        check(plain.errors().any { it.code == "plugin-unavailable" })
        plain.close()

        val start = SystemClock.elapsedRealtime()
        val plugins = SampleFiles.plugins(context)
        val runner = PythonRunner(context, plugins, isForeground = { context.visible })
        val ledger = AndroidLedger.load(entry, source, runner)
        check(ledger.errors().isEmpty()) { ledger.errors().toString() }
        check(ledger.directives().any { row ->
            (row.kind as? Kind.Event)?.eventType == "python"
        })
        Log.i("BeanAndroid", "sample_python_ms=${SystemClock.elapsedRealtime() - start}")
        val edit = ledger.append(DemoTransaction.draft("2026-12-25", "Device test", "2.00"))
        val original = source.read(edit.filename).bytes
        val entryFile = File(SampleFiles.ledger(context), "sample.bean")
        entryFile.appendText(" ")
        check(runCatching { source.apply(edit) }.exceptionOrNull() is LedgerException.Changed)
        check(entryFile.readBytes().contentEquals(original + ' '.code.toByte()))
        entryFile.writeBytes(original)
        source.apply(edit)
        ledger.close()
        AndroidLedger.load(entry, source, runner).use { edited ->
            check(edited.errors().isEmpty())
            check(edited.accounts().any { it.account == "Assets:Cash" })
            check(edited.query("SELECT narration FROM #transactions WHERE narration = 'Device test'", "2026-12-25")
                .rows.size == 1)
        }

        val timeoutRoot = File(context.cacheDir, "timeout-check").apply { mkdirs() }
        context.assets.open("qa_timeout.py").use { input ->
            File(plugins, "qa_timeout.py").outputStream().use(input::copyTo)
        }
        File(timeoutRoot, "hang.bean").writeText("plugin \"qa_timeout\"\n")
        val timed = PythonRunner(context, plugins, timeoutMs = 1500L, isForeground = { context.visible })
        AndroidLedger.load("/ledger/hang.bean", LocalFileSource(timeoutRoot), timed).use {
            check(it.errors().any { row -> "timed out" in row.message }) { it.errors().toString() }
        }
        AndroidLedger.load(entry, source, runner).use { check(it.errors().isEmpty()) }
        Log.i("BeanAndroid", "timeout_kill_restart=pass")

        File(timeoutRoot, "large.bean").bufferedWriter().use { out ->
            out.write("2026-01-01 open Assets:Cash\n2026-01-01 open Equity:Opening\n")
            repeat(10_000) {
                out.write("2026-12-25 * \"test\"\n  Assets:Cash  1.00 USD\n  Equity:Opening\n")
            }
        }
        val large = File(timeoutRoot, "large.bean")
        File(timeoutRoot, "large_plugin.bean").bufferedWriter().use { output ->
            output.write("plugin \"sample_plugin\"\n")
            large.bufferedReader().use { it.copyTo(output) }
        }
        val perfRunner = PythonRunner(context, plugins, timeoutMs = 30_000, isForeground = { context.visible })
        val nativeTimes = mutableListOf<Long>()
        val pythonTimes = mutableListOf<Long>()
        val startupTimes = mutableListOf<Long>()
        repeat(20) {
            var started = SystemClock.elapsedRealtime()
            AndroidLedger.load("/ledger/large.bean", LocalFileSource(timeoutRoot)).use {
                check(it.count() == 10_002uL)
                check(it.errors().isEmpty())
            }
            nativeTimes += SystemClock.elapsedRealtime() - started
            started = SystemClock.elapsedRealtime()
            AndroidLedger.load("/ledger/large_plugin.bean", LocalFileSource(timeoutRoot), perfRunner, prestartPython = true).use {
                check(it.count() == 10_003uL)
                check(it.errors().isEmpty())
            }
            pythonTimes += SystemClock.elapsedRealtime() - started
            started = SystemClock.elapsedRealtime()
            val fresh = PythonRunner(context, plugins, timeoutMs = 30_000, isForeground = { context.visible })
            AndroidLedger.load(entry, source, fresh).use { check(it.errors().isEmpty()) }
            startupTimes += SystemClock.elapsedRealtime() - started
        }
        fun report(name: String, values: List<Long>) {
            Log.i("BeanAndroid", "$name samples_ms=${values.joinToString(",")} p95_ms=${values.sorted()[18]}")
        }
        report("load_10000", nativeTimes)
        report("load_10000_python", pythonTimes)
        report("python_fresh_sample_load", startupTimes)
        coroutineScope {
            val task = async { AndroidLedger.load("/ledger/hang.bean", LocalFileSource(timeoutRoot), timed).close() }
            delay(200)
            task.cancelAndJoin()
        }
        AndroidLedger.load(entry, source, runner).use { check(it.errors().isEmpty()) }
        Log.i("BeanAndroid", "cancel_restart=pass")
        FixtureChecks.run(context)
    }
}
