package com.rockiestar.beancore.sample

import uniffi.beancore_uniffi.Amount
import uniffi.beancore_uniffi.Draft
import uniffi.beancore_uniffi.Kind
import uniffi.beancore_uniffi.Posting
import uniffi.beancore_uniffi.Transaction

internal object DemoTransaction {
    fun draft(
        date: String,
        narration: String,
        amount: String,
        currency: String = "USD",
        debit: String = "Assets:Cash",
        credit: String = "Equity:Opening",
    ): Draft {
        require(amount.matches(Regex("[0-9]+(\\.[0-9]+)?"))) { "Please enter a decimal amount." }
        require(narration.isNotBlank() && currency.isNotBlank() && debit.isNotBlank() && credit.isNotBlank()) {
            "Please fill in narration, currency, and accounts."
        }
        val postings = listOf(
            Posting(debit, Amount(amount, currency), null, null, null, null),
            Posting(credit, Amount("-$amount", currency), null, null, null, null),
        )
        return Draft(date, emptyList(), Kind.Transaction(
            Transaction("*", null, narration, emptyList(), emptyList(), postings),
        ))
    }
}
