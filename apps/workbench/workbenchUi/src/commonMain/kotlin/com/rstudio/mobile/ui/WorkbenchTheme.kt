@file:OptIn(ExperimentalMaterial3ExpressiveApi::class)

package com.rstudio.mobile.ui

import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.rstudio.workbench.resources.*
import org.jetbrains.compose.resources.Font

private val IrisLight = lightColorScheme(
    primary = Color(0xFF5143BE), onPrimary = Color.White,
    primaryContainer = Color(0xFFE6E1FF), onPrimaryContainer = Color(0xFF332491),
    secondary = Color(0xFF524892), onSecondary = Color.White,
    secondaryContainer = Color(0xFFDCD6FF), onSecondaryContainer = Color(0xFF33297A),
    tertiary = Color(0xFF006C57), onTertiary = Color.White,
    tertiaryContainer = Color(0xFFAEF4D7), onTertiaryContainer = Color(0xFF004F40),
    background = Color(0xFFF0EFF9), onBackground = Color(0xFF1C1B27),
    surface = Color(0xFFFCFAFF), onSurface = Color(0xFF1C1B27),
    surfaceContainerLowest = Color.White, surfaceContainerLow = Color(0xFFF7F6FD),
    surfaceContainer = Color(0xFFF0EFF9), surfaceContainerHigh = Color(0xFFEAE8F4),
    surfaceContainerHighest = Color(0xFFE3E1EF), surfaceVariant = Color(0xFFEAE8F4),
    onSurfaceVariant = Color(0xFF525062), outline = Color(0xFF797688),
    outlineVariant = Color(0xFFCECBDC),
)

private val IrisDark = darkColorScheme(
    primary = Color(0xFFC7BFFF), onPrimary = Color(0xFF2B1781),
    primaryContainer = Color(0xFF41359A), onPrimaryContainer = Color(0xFFE7E1FF),
    secondary = Color(0xFFCDC4FF), onSecondary = Color(0xFF322969),
    secondaryContainer = Color(0xFF49416F), onSecondaryContainer = Color(0xFFE7E1FF),
    tertiary = Color(0xFF81DBBC), onTertiary = Color(0xFF00382B),
    tertiaryContainer = Color(0xFF005340), onTertiaryContainer = Color(0xFFABF4D6),
    background = Color(0xFF101015), onBackground = Color(0xFFECE9F6),
    surface = Color(0xFF191920), onSurface = Color(0xFFECE9F6),
    surfaceContainerLowest = Color(0xFF1C1B24), surfaceContainerLow = Color(0xFF22212B),
    surfaceContainer = Color(0xFF262530), surfaceContainerHigh = Color(0xFF2E2C39),
    surfaceContainerHighest = Color(0xFF393745), surfaceVariant = Color(0xFF363440),
    onSurfaceVariant = Color(0xFFC9C5D6), outline = Color(0xFF9894AA),
    outlineVariant = Color(0xFF494754),
)

@Composable
fun WorkbenchTheme(dark: Boolean, colors: ColorScheme? = null, content: @Composable () -> Unit) {
    val family = FontFamily(
        Font(Res.font.google_sans_flex_regular, FontWeight.Normal),
        Font(Res.font.google_sans_flex_medium, FontWeight.Medium),
        Font(Res.font.google_sans_flex_semibold, FontWeight.SemiBold),
        Font(Res.font.google_sans_flex_bold, FontWeight.Bold),
    )
    val type = remember(family) {
        val base = Typography()
        base.copy(
            titleLarge = base.titleLarge.copy(fontFamily = family, fontWeight = FontWeight.SemiBold),
            titleMedium = base.titleMedium.copy(fontFamily = family, fontWeight = FontWeight.SemiBold),
            titleSmall = base.titleSmall.copy(fontFamily = family, fontWeight = FontWeight.SemiBold),
            headlineSmall = base.headlineSmall.copy(fontFamily = family),
            bodyLarge = base.bodyLarge.copy(fontFamily = family),
            bodyMedium = base.bodyMedium.copy(fontFamily = family),
            bodySmall = base.bodySmall.copy(fontFamily = family),
            labelLarge = base.labelLarge.copy(fontFamily = family, fontWeight = FontWeight.SemiBold),
            labelMedium = base.labelMedium.copy(fontFamily = family, fontWeight = FontWeight.SemiBold),
            labelSmall = base.labelSmall.copy(fontFamily = family),
        )
    }
    MaterialExpressiveTheme(
        colorScheme = colors ?: if (dark) IrisDark else IrisLight,
        typography = type,
        shapes = Shapes(extraSmall = RoundedCornerShape(12.dp), small = RoundedCornerShape(14.dp),
            medium = RoundedCornerShape(18.dp), large = RoundedCornerShape(24.dp)),
        content = content,
    )
}
