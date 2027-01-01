package com.roadwaffle.ferry.ui.diagnostics

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.ui.browse.share
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.SymbolButton
import com.roadwaffle.ferry.ui.common.Waiting
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.time.LocalDate

/** The diagnostic report, all of it, before it goes anywhere. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun ReportScreen(
    ferry: Ferry,
    onBack: () -> Unit,
) {
    val context = LocalContext.current
    val report by produceState<String?>(null) {
        value =
            withContext(Dispatchers.IO) {
                val network =
                    ferry.device
                        .read()
                        .network.name
                        .lowercase()
                val phone = PhoneFacts.now(context, network, ferry.background.log.entries())
                DiagnosticReport.write(
                    ferry.core,
                    phone,
                    ferry.selfTest.state.value.steps.values,
                )
            }
    }
    Scaffold(topBar = {
        TopAppBar(
            title = { Text(stringResource(R.string.report)) },
            navigationIcon = { BackButton(onBack) },
            actions = {
                report?.let { text ->
                    SymbolButton(R.drawable.ic_share, R.string.share) {
                        val file = shared(ferry, "Ferry-report-${LocalDate.now()}.txt")
                        // What is sent is what is read here, to the letter.
                        file.writeText(text)
                        context.share(listOf(file), listOf(file.name))
                    }
                }
            },
        )
    }) { padding ->
        val text = report ?: return@Scaffold Waiting(Modifier.padding(padding))
        Column(Modifier.padding(padding).fillMaxSize().verticalScroll(rememberScrollState())) {
            Note(stringResource(R.string.report_all))
            SelectionContainer(Modifier.fillMaxWidth().padding(16.dp)) {
                Text(
                    text,
                    Modifier.testTag("report"),
                    fontFamily = FontFamily.Monospace,
                    style = MaterialTheme.typography.bodySmall,
                )
            }
        }
    }
}
