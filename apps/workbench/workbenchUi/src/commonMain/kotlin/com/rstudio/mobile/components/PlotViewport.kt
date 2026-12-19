package com.rstudio.mobile.components

import kotlin.math.roundToInt

internal const val PLOT_FRACTION = 0.95f
internal const val MIN_PLOT_SCALE = 0.5f
internal const val MAX_PLOT_SCALE = 8f

internal enum class PlotDirection { Left, Right, Up, Down }

/** Screen coordinates stay physical in RTL, as do the axes of an R plot. */
internal data class PlotViewport(
    private val width: Int,
    private val height: Int,
    private val imageWidth: Int,
    private val imageHeight: Int,
    val scale: Float = 1f,
    val offsetX: Float = 0f,
    val offsetY: Float = 0f,
) {
    // Use the fitted bitmap, excluding the letterbox margins. The visible
    // bounds of a narrow plot can differ greatly from its layout bounds.
    private val fit = minOf(
        (width * PLOT_FRACTION).roundToInt().toFloat() / imageWidth,
        (height * PLOT_FRACTION).roundToInt().toFloat() / imageHeight,
    )
    private val limitX = ((imageWidth * fit * scale - width) / 2f).coerceAtLeast(0f)
    private val limitY = ((imageHeight * fit * scale - height) / 2f).coerceAtLeast(0f)

    val horizontalPercent: Int? get() = position(offsetX, limitX)
    val verticalPercent: Int? get() = position(offsetY, limitY)

    private fun position(offset: Float, limit: Float): Int? =
        if (limit > 0) (50f - 50f * offset / limit).roundToInt() else null

    private fun bounded(value: Float, limit: Float): Float =
        if (limit > 0f) value.coerceIn(-limit, limit) else 0f

    fun transform(zoom: Float = 1f, panX: Float = 0f, panY: Float = 0f): PlotViewport {
        val next = copy(scale = (scale * zoom).coerceIn(MIN_PLOT_SCALE, MAX_PLOT_SCALE))
        val ratio = next.scale / scale
        return next.copy(
            offsetX = bounded(offsetX * ratio + panX, next.limitX),
            offsetY = bounded(offsetY * ratio + panY, next.limitY),
        )
    }

    /** Move the viewport one quarter screen, leaving context for the next step. */
    fun pan(direction: PlotDirection): PlotViewport = when (direction) {
        PlotDirection.Left -> transform(panX = width / 4f)
        PlotDirection.Right -> transform(panX = -width / 4f)
        PlotDirection.Up -> transform(panY = height / 4f)
        PlotDirection.Down -> transform(panY = -height / 4f)
    }

    fun reset() = copy(scale = 1f, offsetX = 0f, offsetY = 0f)
}
