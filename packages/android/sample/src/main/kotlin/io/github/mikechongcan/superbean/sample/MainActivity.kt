package io.github.mikechongcan.superbean.sample

import android.app.Activity
import android.app.AlertDialog
import android.content.Intent
import android.os.Build
import android.os.Bundle
import android.text.InputType
import android.view.Gravity
import android.content.res.Configuration
import android.view.View
import android.view.WindowInsets
import android.widget.Button
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.HorizontalScrollView
import android.widget.ScrollView
import android.widget.TextView
import com.google.android.material.button.MaterialButton
import io.github.mikechongcan.superbean.android.AndroidLedger
import io.github.mikechongcan.superbean.android.LedgerFileSource
import io.github.mikechongcan.superbean.android.LocalFileSource
import io.github.mikechongcan.superbean.android.SafFileSource
import io.github.mikechongcan.superbean.android.python.PythonRunner
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.superbean_uniffi.Cell
import uniffi.superbean_uniffi.Table
import uniffi.superbean_uniffi.Lot
import uniffi.superbean_uniffi.Kind
import uniffi.superbean_uniffi.LedgerException

class MainActivity : Activity() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    @Volatile private var visible = false
    private lateinit var content: LinearLayout
    private lateinit var status: TextView
    private lateinit var result: TextView
    private lateinit var rows: LinearLayout
    private lateinit var sql: EditText
    private lateinit var queryButton: Button
    private lateinit var editButton: Button
    private var busy = false

    private data class OpenLedger(val entry: String, val source: LedgerFileSource, val ledger: AndroidLedger)
    private var open: OpenLedger? = null

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        @Suppress("DEPRECATION")
        window.decorView.systemUiVisibility = if (resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK == Configuration.UI_MODE_NIGHT_YES) 0 else View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR or View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR
        val margin = (16 * resources.displayMetrics.density).toInt()
        content = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(margin, margin, margin, margin)
        }
        setContentView(ScrollView(this).apply {
            addView(content)
            if (Build.VERSION.SDK_INT >= 30) {
                setOnApplyWindowInsetsListener { view, insets ->
                    val bars = insets.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout())
                    view.setPadding(bars.left, bars.top, bars.right, bars.bottom)
                    insets
                }
            }
        })
        button("Open ledger folder") { chooseFolder() }
        button("Open sample ledger", primary = true) { launch { openSample() } }
        status = text("Please choose a ledger to open.")
        editButton = button("Add transaction") { transactionDialog() }.apply { isEnabled = false }
        sql = field(content, "BQL query", "SELECT date, narration, account, position LIMIT 20").apply {
            setSingleLine(false)
            maxLines = 6
        }
        queryButton = button("Run query") {
            val current = open ?: return@button
            launch {
                val table = current.ledger.query(sql.text.toString(), today())
                rows.removeAllViews()
                result.text = ""
                showTable(table)
                status.text = "Query results · ${table.rows.size} rows"
            }
        }.apply { isEnabled = false }
        button("View balances, transactions, and diagnostics") {
            val current = open ?: return@button
            launch { show(current) }
        }
        result = text("").apply { setTextIsSelectable(true) }
        rows = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL; content.addView(this) }
    }

    override fun onResume() {
        super.onResume()
        visible = true
    }

    override fun onPause() {
        visible = false
        super.onPause()
    }

    override fun onDestroy() {
        scope.cancel()
        open?.ledger?.close()
        super.onDestroy()
    }

    private fun chooseFolder() {
        if (busy) return
        val intent = Intent(Intent.ACTION_OPEN_DOCUMENT_TREE).addFlags(
            Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION,
        )
        @Suppress("DEPRECATION")
        startActivityForResult(intent, 1)
    }

    @Deprecated("Uses the system folder picker")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode != 1 || resultCode != RESULT_OK) return
        val tree = data?.data ?: return
        launch {
            val source = SafFileSource(contentResolver, tree)
            val names = withContext(Dispatchers.IO) {
                source.list("/ledger").filter {
                    !it.directory && (it.name.endsWith(".bean") || it.name.endsWith(".beancount"))
                }.map { it.name }
            }
            when (names.size) {
                0 -> status.text = "No .bean or .beancount files found in this folder."
                1 -> load("/ledger/${names.single()}", source)
                else -> AlertDialog.Builder(this)
                    .setTitle("Select ledger entry")
                    .setItems(names.toTypedArray()) { _, index ->
                        launch { load("/ledger/${names[index]}", source) }
                    }
                    .setNegativeButton("Cancel", null)
                    .show()
            }
        }
    }

    private suspend fun openSample() {
        SampleFiles.install(this)
        load("/ledger/sample.bean", LocalFileSource(SampleFiles.ledger(this)))
    }

    private suspend fun load(entry: String, source: LedgerFileSource) {
        status.text = "Loading ledger..."
        val plugins = SampleFiles.plugins(this).takeIf { source is LocalFileSource && it.isDirectory }
        val runner = plugins?.let { PythonRunner(this, it, isForeground = { visible }) }
        val next = OpenLedger(entry, source, AndroidLedger.load(entry, source, runner))
        open?.ledger?.close()
        open = next
        editButton.isEnabled = true
        queryButton.isEnabled = true
        show(next)
    }

    private suspend fun show(current: OpenLedger) {
        val diagnostics = current.ledger.errors(count = UInt.MAX_VALUE)
        val balances = current.ledger.accounts(count = UInt.MAX_VALUE, children = true)
        val entries = current.ledger.directives()
        val transactions = entries.mapNotNull { entry ->
            (entry.kind as? Kind.Transaction)?.let { entry.date to it.transaction }
        }
        val count = current.ledger.count()
        status.text = "${current.entry.substringAfterLast('/')} · $count directives"
        rows.removeAllViews()
        result.text = buildString {
            if (entries.any { (it.kind as? Kind.Event)?.description == "Plugin executed" }) {
                appendLine("Python plugin executed")
                appendLine()
            }
            appendLine("Diagnostics")
            if (diagnostics.isEmpty()) appendLine("None")
            diagnostics.forEach { appendLine("${it.filename}:${it.line}  ${it.message}") }
            appendLine()
        }
        rows.addView(TextView(this).apply { text = "Balances (including subaccounts)"; textSize = 18f })
        balances.forEach { row ->
            amountRow(row.account, row.lots.joinToString("\n", transform = ::displayLot))
        }
        rows.addView(TextView(this).apply { text = "Transactions (from first 256 directives)"; textSize = 18f })
        if (transactions.isEmpty()) rows.addView(TextView(this).apply { text = "None" })
        transactions.forEach { (date, transaction) ->
            rows.addView(TextView(this).apply { text = "$date  ${transaction.narration}" })
            transaction.postings.forEach {
                amountRow(it.account, "${it.amount.number} ${it.amount.currency}")
            }
        }
    }

    private fun amountRow(account: String, amount: String) {
        val stacked = resources.configuration.fontScale > 1.3f
        val line = LinearLayout(this).apply {
            orientation = if (stacked) LinearLayout.VERTICAL else LinearLayout.HORIZONTAL
        }
        fun size() = if (stacked) LinearLayout.LayoutParams(-1, -2) else LinearLayout.LayoutParams(0, -2, 1f)
        line.addView(TextView(this).apply { text = account }, size())
        line.addView(TextView(this).apply { text = amount; gravity = Gravity.END }, size())
        rows.addView(line)
    }

    private fun showTable(table: Table) {
        val width = (180 * resources.displayMetrics.density).toInt()
        val padding = (8 * resources.displayMetrics.density).toInt()
        val grid = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        fun row(values: List<String>, right: List<Boolean>) {
            val line = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
            values.forEachIndexed { index, value ->
                line.addView(TextView(this).apply {
                    text = value
                    textSize = 16f
                    gravity = if (right.getOrElse(index) { false }) Gravity.END else Gravity.START
                    setPadding(padding, padding, padding, padding)
                }, LinearLayout.LayoutParams(width, -2))
            }
            grid.addView(line)
        }
        row(table.columns.map { it.name }, List(table.columns.size) { false })
        table.rows.forEach { cells ->
            row(cells.map(::displayCell), cells.map { it is Cell.Amount || it is Cell.Number || it is Cell.Integer || it is Cell.Position || it is Cell.Inventory })
        }
        rows.addView(HorizontalScrollView(this).apply { addView(grid) })
    }

    private fun displayLot(lot: Lot): String {
        val units = "${lot.units.number} ${lot.units.currency}"
        val cost = lot.cost ?: return units
        val details = listOfNotNull("${cost.number} ${cost.currency}", cost.date, cost.label)
        return "$units {${details.joinToString(", ")}}"
    }

    private fun displayCell(cell: Cell): String = when (cell) {
        Cell.Null -> ""
        is Cell.Text -> cell.value
        is Cell.Number -> cell.value
        is Cell.Integer -> cell.value
        is Cell.Bool -> cell.value.toString()
        is Cell.Date -> cell.value
        is Cell.Amount -> "${cell.value.number} ${cell.value.currency}"
        is Cell.Position -> displayLot(cell.value)
        is Cell.Inventory -> cell.lots.joinToString(", ", transform = ::displayLot)
        is Cell.Set -> cell.items.joinToString(", ")
        is Cell.Dict -> cell.items.joinToString(", ") { "${it.key}: ${displayCell(it.value)}" }
        is Cell.Sequence -> cell.items.joinToString(", ", transform = ::displayCell)
        is Cell.Object -> cell.text
    }

    private fun transactionDialog() {
        val current = open ?: return
        if (busy) return
        val form = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            val padding = (24 * resources.displayMetrics.density).toInt()
            setPadding(padding, 0, padding, 0)
        }
        val date = field(form, "Date (YYYY-MM-DD)", today())
        val narration = field(form, "Narration", "")
        val debit = field(form, "Debit account", "Assets:Cash")
        val credit = field(form, "Credit account", "Equity:Opening")
        val amount = field(form, "Amount", "1.00").apply {
            inputType = InputType.TYPE_CLASS_NUMBER or InputType.TYPE_NUMBER_FLAG_DECIMAL
        }
        val currency = field(form, "Currency", "USD")
        val dialog = AlertDialog.Builder(this)
            .setTitle("Add transaction")
            .setView(ScrollView(this).apply { addView(form) })
            .setNegativeButton("Cancel", null)
            .setPositiveButton("Write to ledger", null)
            .create()
        dialog.setOnShowListener {
            dialog.getButton(AlertDialog.BUTTON_POSITIVE).setOnClickListener {
                val draft = try {
                    DemoTransaction.draft(date.text.toString(), narration.text.toString(), amount.text.toString(),
                        currency.text.toString(), debit.text.toString(), credit.text.toString())
                } catch (e: IllegalArgumentException) {
                    narration.error = e.message
                    return@setOnClickListener
                }
                dialog.dismiss()
                launch {
                    current.source.apply(current.ledger.append(draft))
                    load(current.entry, current.source)
                }
            }
        }
        dialog.show()
    }

    private fun today() = SimpleDateFormat("yyyy-MM-dd", Locale.ROOT).format(Date())

    private fun launch(block: suspend () -> Unit) {
        if (busy) return
        busy = true
        scope.launch {
            try {
                block()
            } catch (e: CancellationException) {
                throw e
            } catch (_: LedgerException.Changed) {
                status.text = "Ledger file changed. Reopen before writing."
            } catch (e: Exception) {
                status.text = "Operation failed. ${e.message.orEmpty()}"
            } finally {
                busy = false
            }
        }
    }

    private fun button(label: String, primary: Boolean = false, action: () -> Unit) =
        MaterialButton(this, null, if (primary) com.google.android.material.R.attr.materialButtonStyle
            else com.google.android.material.R.attr.materialButtonOutlinedStyle).apply {
        text = label
        setOnClickListener { action() }
        content.addView(this)
    }

    private fun text(label: String) = TextView(this).apply {
        text = label
        textSize = 16f
        content.addView(this)
    }

    private fun field(container: LinearLayout, label: String, initial: String): EditText {
        val id = View.generateViewId()
        container.addView(TextView(this).apply {
            text = label
            labelFor = id
        })
        return EditText(this).apply {
            this.id = id
            setSingleLine()
            setText(initial)
            container.addView(this)
        }
    }
}
