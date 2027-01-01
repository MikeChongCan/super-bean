package io.github.mikechongcan.superbean.android

import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.launch
import kotlin.coroutines.resumeWithException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import java.util.concurrent.atomic.AtomicReference
import uniffi.superbean_uniffi.Draft
import uniffi.superbean_uniffi.FileSource
import uniffi.superbean_uniffi.Ledger
import uniffi.superbean_uniffi.Loader
import uniffi.superbean_uniffi.Operation
import uniffi.superbean_uniffi.PluginRunner

class AndroidLedger private constructor(private val ledger: Ledger) : AutoCloseable {
    companion object {
        suspend fun load(
            entry: String,
            source: FileSource,
            runner: PluginRunner? = null,
            roots: List<String> = listOf("/ledger"),
            prestartPython: Boolean = false,
        ): AndroidLedger = coroutineScope {
            // Keep the load in this scope so cancelAndJoin waits for worker teardown.
            suspendCancellableCoroutine { continuation ->
                val active = AtomicReference<Loader>()
                continuation.invokeOnCancellation { runCatching { active.get()?.cancel() } }
                launch(Dispatchers.IO) {
                    if (!continuation.isActive) return@launch
                    val result = try {
                        Loader().use { loader ->
                            if (prestartPython) loader.prestartPython()
                            active.set(loader)
                            try {
                                if (!continuation.isActive) return@launch
                                AndroidLedger(loader.load(entry, roots, source, runner))
                            } finally {
                                active.set(null)
                            }
                        }
                    } catch (e: Exception) {
                        continuation.resumeWithException(e)
                        return@launch
                    } catch (e: LinkageError) {
                        continuation.resumeWithException(e)
                        return@launch
                    }
                    continuation.resume(result) { _, value, _ -> value.close() }
                }
            }
        }
    }

    suspend fun count() = withContext(Dispatchers.IO) { ledger.count() }
    suspend fun directives(start: UInt = 0u, count: UInt = 256u) =
        withContext(Dispatchers.IO) { ledger.directives(start, count) }
    suspend fun errors(start: UInt = 0u, count: UInt = 256u) =
        withContext(Dispatchers.IO) { ledger.errors(start, count) }
    suspend fun accounts(start: UInt = 0u, count: UInt = 256u, children: Boolean = false) =
        withContext(Dispatchers.IO) { ledger.accounts(null, children, start, count) }
    suspend fun query(sql: String, today: String, numberify: Boolean = false) =
        withContext(Dispatchers.IO) { ledger.query(sql, today, numberify) }
    suspend fun edit(index: ULong, operation: Operation) =
        withContext(Dispatchers.IO) { ledger.edit(index, operation) }
    suspend fun append(draft: Draft) = edit(count(), Operation.Insert(draft))

    override fun close() = ledger.close()
}
