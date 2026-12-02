package com.rstudio.mobile.runtime

import android.os.SystemClock
import androidx.lifecycle.Lifecycle
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import com.rport.uniffi.OperationStatus
import com.rport.uniffi.RSession
import com.rstudio.mobile.MainActivity
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class AndroidLifecycleTest {
    @Test
    fun workbenchReturnsToForegroundAndRecreates() {
        ActivityScenario.launch(MainActivity::class.java).use { activity ->
            assertEquals(Lifecycle.State.RESUMED, activity.state)
            activity.moveToState(Lifecycle.State.CREATED)
            assertEquals(Lifecycle.State.CREATED, activity.state)
            activity.moveToState(Lifecycle.State.RESUMED)
            activity.recreate()
            assertEquals(Lifecycle.State.RESUMED, activity.state)
        }
    }

    @Test
    fun cancelledEvaluationRecoversAndShutdownIsolatesTheNextSession() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        RSession().use { session ->
            session.configureAndroidPaths(context.filesDir.absolutePath, context.cacheDir.absolutePath, null)
            assertTrue(session.isActive())
            assertEquals("ready", session.eval("marker <- 42L; cat('ready')").trim())
            val operation = session.evalAsync("while (TRUE) 1")
            val startDeadline = SystemClock.uptimeMillis() + 15_000
            while (session.operationStatus(operation) == OperationStatus.Queued &&
                SystemClock.uptimeMillis() < startDeadline
            ) {
                Thread.sleep(20)
            }
            assertEquals(OperationStatus.Running, session.operationStatus(operation))
            session.cancelOperation(operation)
            val cancelDeadline = SystemClock.uptimeMillis() + 15_000
            while (session.operationStatus(operation) in setOf(
                    OperationStatus.Running,
                    OperationStatus.Cancelling,
                ) && SystemClock.uptimeMillis() < cancelDeadline
            ) {
                Thread.sleep(20)
            }
            assertEquals(OperationStatus.Cancelled, session.takeResult(operation))
            assertEquals("42", session.eval("cat(marker)").trim())
            session.shutdownWorker()
            assertFalse(session.isActive())
        }
        RSession().use { session ->
            assertEquals("FALSE", session.eval("cat(exists('marker', inherits=FALSE))").trim())
        }
    }
}
