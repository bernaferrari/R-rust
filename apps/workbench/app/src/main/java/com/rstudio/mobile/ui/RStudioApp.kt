package com.rstudio.mobile.ui

import android.app.Activity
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
import androidx.compose.foundation.layout.width
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Scaffold
import androidx.compose.material3.VerticalDivider
import androidx.compose.material3.windowsizeclass.ExperimentalMaterial3WindowSizeClassApi
import androidx.compose.material3.windowsizeclass.WindowWidthSizeClass
import androidx.compose.material3.windowsizeclass.calculateWindowSizeClass
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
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
    val expanded = calculateWindowSizeClass(activity).widthSizeClass == WindowWidthSizeClass.Expanded
    var destination by rememberSaveable { mutableStateOf(Destination.Editor) }
    var runtimeInfoOpen by rememberSaveable { mutableStateOf(false) }

    Scaffold(
        topBar = {
            WorkbenchTopBar(
                projectName = state.projectName,
                fileName = state.currentFileName,
                isDirty = state.isDirty,
                isRunning = state.isRunning,
                onOpenProject = actions.openProject,
                onRuntimeInfo = { runtimeInfoOpen = true },
                onStop = runtime::cancel,
                onRun = runtime::runCurrentCode,
            )
        },
        bottomBar = {
            if (!expanded) {
                WorkbenchNavigationBar(destination, onSelect = { destination = it })
            }
        },
    ) { padding ->
        if (expanded) {
            ExpandedWorkspace(state, runtime, actions, Modifier.padding(padding))
        } else {
            CompactWorkspace(state, runtime, actions, destination, Modifier.padding(padding))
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
private fun CompactWorkspace(
    state: RStudioUiState,
    runtime: RStudioRuntime,
    actions: WorkbenchActions,
    selected: Destination,
    modifier: Modifier,
) {
    Box(modifier.fillMaxSize()) {
        when (selected) {
            Destination.Editor -> EditorPane(state, runtime, actions)
            Destination.Console -> ConsolePane(state, runtime)
            Destination.Inspect -> InspectPane(state, runtime, actions.exportPlot, actions.exportData, actions.installPackage)
            Destination.Files -> FilesPane(state, runtime, actions)
        }
    }
}

@Composable
private fun ExpandedWorkspace(
    state: RStudioUiState,
    runtime: RStudioRuntime,
    actions: WorkbenchActions,
    modifier: Modifier,
) {
    Row(modifier.fillMaxSize()) {
        Column(Modifier.weight(1f)) {
            Box(Modifier.weight(1f).fillMaxWidth()) { EditorPane(state, runtime, actions) }
            HorizontalDivider()
            Box(Modifier.weight(0.62f).fillMaxWidth()) { ConsolePane(state, runtime) }
        }
        VerticalDivider()
        Column(Modifier.width(390.dp).fillMaxHeight()) {
            var filesSelected by rememberSaveable { mutableStateOf(false) }
            WorkspaceModeTabs(filesSelected, onSelectFiles = { filesSelected = it })
            if (filesSelected) FilesPane(state, runtime, actions) else InspectPane(state, runtime, actions.exportPlot, actions.exportData, actions.installPackage)
        }
    }
}

@Composable
private fun EditorPane(state: RStudioUiState, runtime: RStudioRuntime, actions: WorkbenchActions) {
    var closeRequest by remember { mutableStateOf<com.rstudio.mobile.runtime.EditorDocument?>(null) }
    Column(Modifier.fillMaxSize()) {
        DocumentTabs(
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
private fun ConsolePane(state: RStudioUiState, runtime: RStudioRuntime) {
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
    )
}

@Composable
private fun InspectPane(
    state: RStudioUiState,
    runtime: RStudioRuntime,
    onExportPlot: () -> Unit,
    onExportData: () -> Unit,
    onInstallPackage: () -> Unit,
) {
    var tab by rememberSaveable { mutableIntStateOf(0) }
    Column(Modifier.fillMaxSize()) {
        InspectorTabs(tab, onSelect = { tab = it })
        Box(Modifier.weight(1f).fillMaxWidth()) {
            when (InspectTab.entries[tab]) {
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
