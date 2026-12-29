package io.github.habibium.libredownloadmanager.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.calculateEndPadding
import androidx.compose.foundation.layout.calculateStartPadding
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import io.github.habibium.libredownloadmanager.Licenses
import io.github.habibium.libredownloadmanager.R
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun LicenseScreen(licenses: Licenses, insets: WindowInsets, onBack: () -> Unit) {
    val context = LocalContext.current
    val paragraphs by produceState(emptyList(), licenses) { value = withContext(Dispatchers.IO) { licenses.read(context) } }
    val scrolling = TopAppBarDefaults.pinnedScrollBehavior()
    Scaffold(
        modifier = Modifier.nestedScroll(scrolling.nestedScrollConnection),
        topBar = {
            TopAppBar(
                title = { Text(stringResource(licenses.project)) },
                navigationIcon = { SymbolButton(R.drawable.ic_arrow_back, R.string.back, onBack) },
                windowInsets = insets.only(WindowInsetsSides.Horizontal + WindowInsetsSides.Top),
                colors = pageBarColors(),
                scrollBehavior = scrolling,
            )
        },
        containerColor = pageColor,
        contentWindowInsets = insets,
    ) { padding ->
        val direction = LocalLayoutDirection.current
        SelectionContainer {
            LazyColumn(
                Modifier.fillMaxSize(),
                contentPadding = PaddingValues(
                    start = padding.calculateStartPadding(direction) + 16.dp,
                    top = padding.calculateTopPadding(),
                    end = padding.calculateEndPadding(direction) + 16.dp,
                    bottom = padding.calculateBottomPadding() + 16.dp,
                ),
                verticalArrangement = Arrangement.spacedBy(12.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                items(paragraphs) {
                    Text(it, Modifier.widthIn(max = 720.dp).fillMaxWidth(), style = MaterialTheme.typography.bodySmall)
                }
            }
        }
    }
}
