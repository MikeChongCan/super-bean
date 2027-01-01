import uniffi.superbean_uniffi.*
import uniffi.superbean_uniffi.Operation
import java.io.File
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread

private val sample = File("crates/uniffi/tests/sample.bean").readText()
private const val number = "12345678901234567890123456.00"

private class Files(val text: String?, val gate: () -> Unit = {}) : FileSource {
    override fun read(path: String): FileData {
        gate()
        return FileData((if (path == "/part") sample else text ?: error("foreign failure")).toByteArray(), 0)
    }
    override fun list(path: String) = listOf(Child("part", false))
    override fun exists(path: String) = path == "/part"
}

private fun load(text: String?) = Loader().load("/root", listOf("/"), Files(text), null)

fun main() {
    val s = load("include \"pa*\"\nplugin \"missing_plugin\"\n")
    check(s.errors(0u, 10u).single().code == "plugin-unavailable")
    val d = s.directives(2u, 1u).single()
    val tx = (d.kind as Kind.Transaction).transaction
    check(tx.narration == "東京 ☕" && tx.postings.first().amount.number == number)
    val cell = s.query("select position limit 1", d.date, false).rows.single().single()
    check((cell as Cell.Position).value.units.number == number)
    val draft = Draft(d.date, emptyList(), Kind.Commodity("CAD"))
    for (op in listOf(Operation.Insert(draft), Operation.Replace(draft), Operation.Delete)) {
        val e = s.edit(d.index, op)
        check(e.filename == "/part" && e.hash.size == 32)
        val out = applyEdit(e, sample)
        check(("commodity CAD" in out) == (op !is Operation.Delete))
        check(("東京" in out) == (op is Operation.Insert))
        check(runCatching { applyEdit(e, sample + " ") }.exceptionOrNull() is LedgerException.Changed)
    }
    check("foreign failure" in load(null).errors(0u, 1u).single().message)
    val loader = Loader()
    val entered = CountDownLatch(1)
    val release = CountDownLatch(1)
    val worker = thread(isDaemon = true) {
        if (entered.await(10, TimeUnit.SECONDS)) loader.cancel()
        release.countDown()
    }
    val files = Files(sample) {
        entered.countDown()
        check(release.await(10, TimeUnit.SECONDS))
    }
    check(runCatching { loader.load("/root", listOf("/"), files, null) }.exceptionOrNull() is LedgerException.Cancelled)
    worker.join()
    val large = load("2025-01-01 event \"a\" \"b\"\n".repeat(100000))
    check(large.count() == 100000uL)
    for (i in 0 until 100000 step 1024) {
        val page = large.directives(i.toUInt(), 1024u)
        check(page.size == minOf(1024, 100000 - i))
        page.forEachIndexed { j, row ->
            check(row.index == (i + j).toULong() && row.line == (i + j + 1).toLong())
        }
    }
    check(large.directives(100000u, 1u).isEmpty())
    println("Kotlin passed")
}
