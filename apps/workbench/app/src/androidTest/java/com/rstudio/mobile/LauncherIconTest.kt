package com.rstudio.mobile

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.drawable.AdaptiveIconDrawable
import androidx.test.filters.SdkSuppress
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assert.assertEquals
import org.junit.Test

@SdkSuppress(minSdkVersion = 33)
class LauncherIconTest {
    @Test fun themedIconsRetainTheCounterStemAndLegAfterTinting() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        for (id in listOf(R.mipmap.ic_launcher, R.mipmap.ic_launcher_round)) {
            val icon = context.getDrawable(id) as AdaptiveIconDrawable
            val mask = requireNotNull(icon.monochrome).mutate()
            mask.setTint(Color.BLUE)
            val bitmap = Bitmap.createBitmap(108, 108, Bitmap.Config.ARGB_8888)
            mask.setBounds(0, 0, bitmap.width, bitmap.height)
            mask.draw(Canvas(bitmap))
            assertEquals(Color.TRANSPARENT, bitmap.getPixel(54, 46))
            assertEquals(Color.TRANSPARENT, bitmap.getPixel(52, 71))
            for (y in listOf(36, 46, 56, 70)) assertEquals(Color.BLUE, bitmap.getPixel(42, y))
            assertEquals(Color.BLUE, bitmap.getPixel(66, 46))
            assertEquals(Color.BLUE, bitmap.getPixel(64, 71))
            assertEquals(Color.TRANSPARENT, bitmap.getPixel(4, 4))
        }
    }
}
