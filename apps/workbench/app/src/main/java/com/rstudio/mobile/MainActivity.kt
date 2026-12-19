package com.rstudio.mobile

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.ui.Modifier
import com.rstudio.mobile.runtime.RStudioRuntime
import com.rstudio.mobile.runtime.RStudioRuntimeFactory
import com.rstudio.mobile.ui.RStudioApp
import com.rstudio.mobile.ui.RStudioTheme

class MainActivity : ComponentActivity() {
    internal val runtime by viewModels<RStudioRuntime> { RStudioRuntimeFactory(application) }

    override fun onStop() {
        // Flush edits before the process becomes disposable. Running R work
        // belongs to the ViewModel and survives both stop and recreation.
        runtime.checkpoint()
        super.onStop()
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        setContent {
            RStudioTheme {
                Surface(
                    modifier = Modifier.fillMaxSize(),
                    color = MaterialTheme.colorScheme.background
                ) {
                    RStudioApp(runtime)
                }
            }
        }
    }
}
