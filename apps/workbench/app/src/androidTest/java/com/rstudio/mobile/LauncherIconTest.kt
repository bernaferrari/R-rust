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
    @Test fun themedIconsRetainThreeCutoutsAfterTinting() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        for (id in listOf(R.mipmap.ic_launcher, R.mipmap.ic_launcher_round)) {
            val icon = context.getDrawable(id) as AdaptiveIconDrawable
            val mask = requireNotNull(icon.monochrome).mutate()
            mask.setTint(Color.BLUE)
            val bitmap = Bitmap.createBitmap(108, 108, Bitmap.Config.ARGB_8888)
            mask.setBounds(0, 0, bitmap.width, bitmap.height)
            mask.draw(Canvas(bitmap))
            for (y in listOf(38, 54, 70)) assertEquals(Color.TRANSPARENT, bitmap.getPixel(48, y))
            for (y in listOf(46, 62)) assertEquals(Color.BLUE, bitmap.getPixel(48, y))
            assertEquals(Color.TRANSPARENT, bitmap.getPixel(4, 4))
        }
    }
}
