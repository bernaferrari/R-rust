package com.rstudio.mobile.ui

import android.app.Activity
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.focus.FocusRequester
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.material3.Scaffold
import androidx.compose.material3.windowsizeclass.ExperimentalMaterial3WindowSizeClassApi
import androidx.compose.material3.windowsizeclass.WindowWidthSizeClass
import androidx.compose.material3.windowsizeclass.WindowHeightSizeClass
import androidx.compose.material3.windowsizeclass.calculateWindowSizeClass
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import com.rstudio.mobile.runtime.ResultView
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import com.rstudio.mobile.components.ConsoleView
import com.rstudio.mobile.components.DataTableView
import com.rstudio.mobile.components.DocumentTabs
import com.rstudio.mobile.components.EnvironmentBrowser
import com.rstudio.mobile.components.FileBrowser
import com.rstudio.mobile.components.HelpViewer
import com.rstudio.mobile.components.PackageBrowser
import com.rstudio.mobile.components.PlotView
import com.rstudio.mobile.components.ScriptEditor
import com.rstudio.mobile.components.EditorSessions
import com.rstudio.mobile.runtime.RStudioRuntime
import com.rstudio.mobile.runtime.RStudioUiState

@OptIn(ExperimentalMaterial3WindowSizeClassApi::class, ExperimentalMaterial3Api::class)
@Composable
fun RStudioApp(runtime: RStudioRuntime) {
    val activity = LocalContext.current as Activity
    val state by runtime.state.collectAsState()
    val csvPicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri: Uri? ->
        if (uri != null) runtime.importCsv(uri)
    }
    val scriptPicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri: Uri? ->
        if (uri != null) runtime.openScript(uri)
    }
    val projectPicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { uri: Uri? ->
        if (uri != null) runtime.openProject(uri)
    }
    val scriptExporter = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("text/x-r-source")) { uri: Uri? ->
        if (uri != null) runtime.saveScriptTo(uri)
    }
    val plotExporter = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("image/png")) { uri: Uri? ->
        if (uri != null) runtime.savePlotTo(uri)
    }
    val dataExporter = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("text/csv")) { uri: Uri? ->
        if (uri != null) runtime.exportDataTo(uri)
    }
    val reportExporter = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("text/html")) { uri: Uri? ->
        if (uri != null) runtime.exportReportTo(uri)
    }
    val packagePicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri: Uri? ->
        if (uri != null) runtime.installPackage(uri)
    }
    val projectExporter = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/zip")) { uri: Uri? ->
        if (uri != null) runtime.exportProjectTo(uri)
    }
    val workspaceExporter = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/octet-stream")) { uri: Uri? ->
        if (uri != null) runtime.saveWorkspaceTo(uri)
    }
    val workspacePicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri: Uri? ->
        if (uri != null) runtime.loadWorkspace(uri)
    }
    val actions = WorkbenchActions(
        openProject = { projectPicker.launch(null) },
        importData = {
            csvPicker.launch(
                arrayOf("text/csv", "text/tab-separated-values", "text/plain", "application/octet-stream")
            )
        },
        openScript = { scriptPicker.launch(arrayOf("text/x-r-source", "text/plain", "application/octet-stream")) },
        exportScript = { scriptExporter.launch(state.currentFileName) },
        exportPlot = { plotExporter.launch("Rplot-${state.plots.size.coerceAtLeast(1)}.png") },
        exportData = { dataExporter.launch("${state.dataTable?.title ?: "data"}.csv") },
        exportReport = { reportExporter.launch("${state.currentFileName.substringBeforeLast('.')}.html") },
        installPackage = { packagePicker.launch(arrayOf("application/zip", "application/octet-stream")) },
        exportProject = { projectExporter.launch("${state.projectName ?: "r-project"}.zip") },
        saveWorkspace = { workspaceExporter.launch("workspace.RData") },
        loadWorkspace = { workspacePicker.launch(arrayOf("application/octet-stream", "application/x-rdata", "*/*")) },
    )
    val window = calculateWindowSizeClass(activity)
    val expanded = window.widthSizeClass == WindowWidthSizeClass.Expanded &&
        window.heightSizeClass != WindowHeightSizeClass.Compact
    var destination by rememberSaveable { mutableStateOf(Destination.Editor) }
    var runtimeInfoOpen by rememberSaveable { mutableStateOf(false) }

    var tab by rememberSaveable { mutableStateOf(InspectTab.Environment) }
    var filesSelected by rememberSaveable { mutableStateOf(false) }
    val keyboardOpen = WindowInsets.ime.getBottom(LocalDensity.current) > 0
    val paneState = rememberSaveableStateHolder()
    val sessions = remember { EditorSessions() }
    val openIds = state.documents.map { it.id }.toSet()
    LaunchedEffect(openIds) { sessions.retain(openIds) }
    val consoleFocus = remember { FocusRequester() }
    var focusPrompt by remember { mutableStateOf(false) }
    var previousDocument by rememberSaveable { mutableStateOf(state.activeDocumentId) }
    var previousLoad by rememberSaveable { mutableStateOf(state.editorLoad) }
    LaunchedEffect(state.activeDocumentId, state.editorLoad) {
        if (previousDocument != state.activeDocumentId || previousLoad != state.editorLoad) {
            destination = Destination.Editor
            previousDocument = state.activeDocumentId
            previousLoad = state.editorLoad
        }
    }
    fun inspect(target: InspectTab) {
        tab = target
        filesSelected = false
        destination = Destination.Inspect
    }
    LaunchedEffect(Unit) {
        runtime.views.collect { view ->
            when (view) {
                ResultView.Table -> inspect(InspectTab.Data)
                ResultView.Plot -> inspect(InspectTab.Plots)
                ResultView.Console -> destination = Destination.Console
            }
        }
    }
    LaunchedEffect(state.lastPlot?.id) {
        if (expanded && state.lastPlot != null) inspect(InspectTab.Plots)
    }
    BackHandler(!expanded && destination != Destination.Editor) { destination = Destination.Editor }

    Scaffold(
        modifier = Modifier.imePadding(),
        containerColor = MaterialTheme.colorScheme.background,
        topBar = {
            if (!keyboardOpen || state.isRunning) WorkbenchTopBar(
                projectName = state.projectName,
                fileName = state.currentFileName,
                isDirty = state.isDirty,
                isRunning = state.isRunning,
                onOpenProject = actions.openProject,
                onRuntimeInfo = { runtimeInfoOpen = true },
                onStop = runtime::cancel,
                onRun = runtime::runCurrentCode,
                showFile = destination != Destination.Editor && !expanded,
            )
        },
        bottomBar = {
            if (!expanded && !keyboardOpen) {
                WorkbenchNavigationBar(destination, onSelect = { destination = it })
            }
        },
    ) { padding ->
        val workspace = Modifier.padding(padding).consumeWindowInsets(padding).fillMaxSize()
            .padding(horizontal = if (expanded) 14.dp else 8.dp, vertical = if (keyboardOpen) 0.dp else 4.dp)
        val inspector: @Composable () -> Unit = {
            InspectPane(state, runtime, actions.exportPlot, actions.exportData, actions.installPackage, tab) { tab = it }
        }
        val source: @Composable () -> Unit = { EditorPane(state, runtime, actions, sessions) }
        if (expanded) {
            Row(workspace, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                EditorWorkspace(Modifier.weight(1f), keyboardOpen, compact = false, source) { header, _, _ ->
                    ConsolePane(state, runtime, modifier = header)
                }
                WorkspacePane(Modifier.fillMaxHeight().weight(0.85f)) {
                    Column {
                        WorkspaceModeTabs(filesSelected, onSelectFiles = { filesSelected = it })
                        if (filesSelected) FilesPane(state, runtime, actions) else inspector()
                    }
                }
            }
        } else {
            Box(workspace) {
                paneState.SaveableStateProvider(destination.name) {
                    when (destination) {
                        Destination.Editor -> EditorWorkspace(keyboardOpen = keyboardOpen, compact = true, source = source) { header, collapsed, toggle ->
                            EditorOutput(
                                state.console, state.lastPlot, state.isRunning, header, collapsed, toggle,
                                showPlot = state.showPlotOutput, onSelectOutput = runtime::selectOutput,
                                onConsole = { destination = Destination.Console },
                                onPrompt = { focusPrompt = true; destination = Destination.Console },
                                onPlot = { inspect(InspectTab.Plots) },
                            )
                        }
                        Destination.Console -> WorkspacePane(Modifier.fillMaxSize()) {
                            ConsolePane(state, runtime, inputFocus = consoleFocus)
                            LaunchedEffect(focusPrompt) {
                                if (focusPrompt) consoleFocus.requestFocus()
                                focusPrompt = false
                            }
                        }
                        Destination.Inspect -> WorkspacePane(Modifier.fillMaxSize(), inspector)
                        Destination.Files -> WorkspacePane(Modifier.fillMaxSize()) { FilesPane(state, runtime, actions) }
                    }
                }
            }
        }
    }
    if (runtimeInfoOpen) {
        RuntimeInformationDialog(
            info = state.runtimeInfo,
            onDismiss = { runtimeInfoOpen = false },
            onReset = { runtime.resetSession(); runtimeInfoOpen = false },
        )
    }
}

private data class WorkbenchActions(
    val openProject: () -> Unit,
    val importData: () -> Unit,
    val openScript: () -> Unit,
    val exportScript: () -> Unit,
    val exportPlot: () -> Unit,
    val exportData: () -> Unit,
    val exportReport: () -> Unit,
    val installPackage: () -> Unit,
    val exportProject: () -> Unit,
    val saveWorkspace: () -> Unit,
    val loadWorkspace: () -> Unit,
)

@Composable
private fun EditorPane(state: RStudioUiState, runtime: RStudioRuntime, actions: WorkbenchActions, sessions: EditorSessions) {
    var closeRequest by remember { mutableStateOf<com.rstudio.mobile.runtime.EditorDocument?>(null) }
    Column(Modifier.fillMaxSize()) {
        if (state.documents.size > 1) DocumentTabs(
            documents = state.documents,
            activeId = state.activeDocumentId,
            onSelect = runtime::activateDocument,
            onClose = { document ->
                if (document.isDirty) closeRequest = document else runtime.closeDocument(document.id)
            },
        )
        key(state.activeDocumentId, state.editorLoad) {
            ScriptEditor(
                initialCode = state.code,
                sessions = sessions,
                documentId = state.activeDocumentId,
                objects = state.environment.map { it.name },
                fileName = state.currentFileName,
                isDirty = state.isDirty,
                isRunning = state.isRunning,
                status = state.status,
                onCodeChange = { code ->
                    val current = runtime.state.value
                    if (current.activeDocumentId == state.activeDocumentId && current.editorLoad == state.editorLoad) {
                        runtime.updateCode(code)
                    }
                },
                onRunCode = runtime::runCode,
                onRunFile = runtime::runCurrentCode,
                onRenderPlot = runtime::renderCurrentCode,
                onImportCsv = actions.importData,
                onOpenScript = actions.openScript,
                onSaveScript = runtime::saveScriptLocal,
                onExportScript = actions.exportScript,
                diagnostics = state.diagnostics,
                onExportReport = actions.exportReport,
                onNew = runtime::newScript,
            )
        }
    }
    closeRequest?.let { document ->
        DiscardChangesDialog(
            documentName = document.name,
            onDismiss = { closeRequest = null },
            onDiscard = { runtime.closeDocument(document.id); closeRequest = null },
        )
    }
}

@Composable
private fun ConsolePane(
    state: RStudioUiState,
    runtime: RStudioRuntime,
    modifier: Modifier = Modifier,
    inputFocus: FocusRequester = remember { FocusRequester() },
) {
    ConsoleView(
        console = state.console,
        history = state.consoleHistory,
        lastValueSummary = state.lastValueSummary,
        errorMessage = state.errorMessage,
        isRunning = state.isRunning,
        status = state.status,
        onEvaluate = runtime::evaluateConsole,
        onClear = runtime::clearConsole,
        onCancel = runtime::cancel,
        inputFocus = inputFocus,
        header = modifier,
    )
}

@Composable
private fun InspectPane(
    state: RStudioUiState,
    runtime: RStudioRuntime,
    onExportPlot: () -> Unit,
    onExportData: () -> Unit,
    onInstallPackage: () -> Unit,
    tab: InspectTab,
    onSelect: (InspectTab) -> Unit,
) {
    Column(Modifier.fillMaxSize()) {
        InspectorTabs(tab.ordinal, onSelect = { onSelect(InspectTab.entries[it]) })
        Box(Modifier.weight(1f).fillMaxWidth()) {
            when (tab) {
                InspectTab.Data -> DataTableView(state.dataTable, onExport = onExportData, onLoadMore = runtime::loadMoreData)
                InspectTab.Plots -> PlotView(
                    plot = state.lastPlot,
                    plots = state.plots,
                    isRunning = state.isRunning,
                    onRender = runtime::renderCurrentCode,
                    onSelect = runtime::selectPlot,
                    onExport = onExportPlot,
                    onShare = runtime::sharePlot,
                )
                InspectTab.Environment -> EnvironmentBrowser(
                    entries = state.environment,
                    onRefresh = runtime::refreshEnvironment,
                    onOpen = runtime::inspectEnvironment,
                    onRemove = runtime::removeEnvironment,
                )
                InspectTab.Packages -> PackageBrowser(
                    packages = state.packages,
                    loaded = state.loadedPackages,
                    onRefresh = runtime::refreshPackages,
                    onLoad = runtime::loadPackage,
                    onInstall = onInstallPackage,
                    onRemove = runtime::removePackage,
                )
                InspectTab.Help -> HelpViewer(
                    helpResult = state.helpResult,
                    helpLoading = state.helpLoading,
                    onLookupHelp = runtime::evaluateHelp,
                    onClearHelp = runtime::clearHelpResult,
                )
            }
        }
    }
}

@Composable
private fun FilesPane(state: RStudioUiState, runtime: RStudioRuntime, actions: WorkbenchActions) {
    FileBrowser(
        projectName = state.projectName,
        projectRoot = state.projectRoot,
        projectFiles = state.projectFiles,
        importedPath = state.importedPath,
        recentScripts = state.recentScripts,
        onOpenProject = actions.openProject,
        onCloseProject = runtime::closeProject,
        onImportCsv = actions.importData,
        onOpenScript = actions.openScript,
        onNewScript = runtime::newScript,
        onOpenRecent = runtime::openRecentScript,
        onOpenProjectFile = runtime::openProjectFile,
        onRename = runtime::renameProjectFile,
        onDelete = runtime::deleteProjectFile,
        onCreateFolder = runtime::createProjectFolder,
        onExportProject = actions.exportProject,
        onSaveWorkspace = actions.saveWorkspace,
        onLoadWorkspace = actions.loadWorkspace,
    )
}
