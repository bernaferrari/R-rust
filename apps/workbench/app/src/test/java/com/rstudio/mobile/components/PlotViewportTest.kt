package com.rstudio.mobile.components

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class PlotViewportTest {
    @Test
    fun letterboxMarginsDoNotEnablePanAndShrinkingRecentres() {
        val initial = PlotViewport(400, 400, 100, 400)
        assertEquals(initial, initial.transform(panX = 200f, panY = -100f))
        val tall = initial.transform(zoom = 2f)
        assertNull(tall.horizontalPercent)
        assertEquals(50, tall.verticalPercent)
        assertEquals(tall, tall.pan(PlotDirection.Right))
        val bottom = tall.transform(panX = -400f, panY = -400f)
        assertEquals(100, bottom.verticalPercent)
        assertEquals(0f, bottom.offsetX, 0f)
        assertEquals(-180f, bottom.offsetY, 0f)
        assertEquals(initial, bottom.transform(zoom = 0.5f))
    }

    @Test
    fun gesturesAndDirectionalActionsSharePhysicalEdges() {
        val initial = PlotViewport(400, 400, 240, 240)
        val zoomed = initial.transform(zoom = 2f)
        val step = zoomed.pan(PlotDirection.Left).pan(PlotDirection.Down)
        assertEquals(zoomed.transform(panX = 100f, panY = -100f), step)
        val corner = step.pan(PlotDirection.Left).pan(PlotDirection.Down)
        assertEquals(0, corner.horizontalPercent)
        assertEquals(100, corner.verticalPercent)
        assertEquals(corner, corner.pan(PlotDirection.Left))
        assertEquals(corner, corner.pan(PlotDirection.Down))
        val opposite = corner.transform(panX = -1000f, panY = 1000f)
        assertEquals(100, opposite.horizontalPercent)
        assertEquals(0, opposite.verticalPercent)
        assertEquals(initial, opposite.reset())
    }

    @Test
    fun emptyViewportAndZoomExtremesStayBounded() {
        val empty = PlotViewport(0, 0, 2, 3)
        assertEquals(empty, empty.pan(PlotDirection.Up))
        val zoomed = empty.transform(zoom = 40f)
        assertEquals(MAX_PLOT_SCALE, zoomed.scale, 0f)
        assertEquals(MIN_PLOT_SCALE, zoomed.transform(zoom = 0.01f).scale, 0f)
        assertNull(zoomed.horizontalPercent)
        assertNull(zoomed.verticalPercent)
    }
}
