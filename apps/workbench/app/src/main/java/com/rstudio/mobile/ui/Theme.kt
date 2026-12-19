package com.rstudio.mobile.ui

import android.app.Activity
import android.os.Build
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.dynamicDarkColorScheme
import androidx.compose.material3.dynamicLightColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.core.view.WindowCompat

private val LightColorScheme = lightColorScheme(
    primary = Color(0xFF125BC3),
    onPrimary = Color.White,
    primaryContainer = Color(0xFFDFECFF),
    onPrimaryContainer = Color(0xFF104891),
    secondary = Color(0xFF406080),
    secondaryContainer = Color(0xFFE1EDFF),
    onSecondaryContainer = Color(0xFF104B9D),
    tertiary = Color(0xFF087761),
    background = Color.White,
    surface = Color.White,
    surfaceContainer = Color(0xFFF3F6FB),
    surfaceContainerLow = Color(0xFFF7F9FC),
    surfaceVariant = Color(0xFFECF1F8),
    onSurface = Color(0xFF16253B),
    onBackground = Color(0xFF16253B),
    onSurfaceVariant = Color(0xFF51637A),
    outline = Color(0xFF72839A),
    outlineVariant = Color(0xFFDCE3EE),
)

private val DarkColorScheme = darkColorScheme(
    primary = Color(0xFF99C4FF),
    onPrimary = Color(0xFF002F65),
    primaryContainer = Color(0xFF143F73),
    onPrimaryContainer = Color(0xFFCCE2FF),
    secondary = Color(0xFFBAD1EF),
    secondaryContainer = Color(0xFF1B3C62),
    onSecondaryContainer = Color(0xFFB7D6FF),
    tertiary = Color(0xFF66D9BB),
    background = Color(0xFF0F1724),
    surface = Color(0xFF0F1724),
    surfaceContainer = Color(0xFF192436),
    surfaceContainerLow = Color(0xFF141F2F),
    surfaceVariant = Color(0xFF213149),
    onSurface = Color(0xFFE4EDFC),
    onBackground = Color(0xFFE4EDFC),
    onSurfaceVariant = Color(0xFFB1C0D6),
    outline = Color(0xFF8496AE),
    outlineVariant = Color(0xFF303F55),
)

@Composable
fun RStudioTheme(
    darkTheme: Boolean = isSystemInDarkTheme(),
    dynamicColor: Boolean = false,
    content: @Composable () -> Unit
) {
    val colorScheme = when {
        dynamicColor && Build.VERSION.SDK_INT >= Build.VERSION_CODES.S -> {
            val context = LocalContext.current
            if (darkTheme) dynamicDarkColorScheme(context) else dynamicLightColorScheme(context)
        }
        darkTheme -> DarkColorScheme
        else -> LightColorScheme
    }
    val view = LocalView.current
    if (!view.isInEditMode) {
        SideEffect {
            val window = (view.context as Activity).window
            WindowCompat.getInsetsController(window, view).isAppearanceLightStatusBars = !darkTheme
        }
    }

    MaterialTheme(
        colorScheme = colorScheme,
        typography = MaterialTheme.typography,
        shapes = MaterialTheme.shapes,
        content = content
    )
}
