package com.rstudio.mobile.components

import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.KeyboardHide
import androidx.compose.material3.*
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import org.jetbrains.compose.resources.stringResource
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp
import com.rstudio.workbench.resources.*

internal fun TextFieldValue.insertRKey(key: String): TextFieldValue {
    val start = selection.min
    val end = selection.max
    val selected = text.substring(start, end)
    val pair = key in listOf("()", "[]", "{}", "\"\"")
    val inserted = when {
        pair -> key.first() + selected + key.last()
        key == "<-" || key == "|>" -> " $key "
        else -> key
    }
    val cursor = start + inserted.length - if (pair) 1 else 0
    return TextFieldValue(text.replaceRange(start, end, inserted), TextRange(cursor))
}

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
internal fun EditorKeys(onInsert: (String) -> Unit, onHide: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.background).padding(vertical = 4.dp),
        horizontalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        Row(Modifier.weight(1f).horizontalScroll(rememberScrollState()),
            horizontalArrangement = Arrangement.spacedBy(4.dp)) {
            for (key in listOf("<-", "|>", "()", "[]", "$", ",", "\"\"", "#", "{}", "~", "%in%", "::")) {
                val emphasis = key == "<-" || key == "|>"
                val scheme = MaterialTheme.colorScheme
                FilledTonalButton(
                    onClick = { onInsert(key) },
                    modifier = Modifier.sizeIn(minHeight = 48.dp, minWidth = 48.dp),
                    shapes = ButtonDefaults.shapes(
                        shape = MaterialTheme.shapes.extraSmall,
                        pressedShape = androidx.compose.foundation.shape.CircleShape,
                    ),
                    colors = ButtonDefaults.filledTonalButtonColors(
                        containerColor = if (emphasis) scheme.primaryContainer else scheme.surfaceContainerLowest,
                        contentColor = if (emphasis) scheme.onPrimaryContainer else scheme.onSurface,
                    ),
                    contentPadding = PaddingValues(horizontal = 6.dp),
                ) { Text(key, fontFamily = FontFamily.Monospace) }
            }
        }
        FilledIconButton(onClick = onHide, modifier = Modifier.size(48.dp)) {
            Icon(Icons.Outlined.KeyboardHide, stringResource(Res.string.hide_keyboard))
        }
    }
}
