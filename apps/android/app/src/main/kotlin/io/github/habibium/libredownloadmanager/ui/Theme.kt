package io.github.habibium.libredownloadmanager.ui

import android.os.Build
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialExpressiveTheme
import androidx.compose.material3.MotionScheme
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.dynamicDarkColorScheme
import androidx.compose.material3.dynamicLightColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDirection
import androidx.compose.ui.unit.LayoutDirection

@Composable
fun AppTheme(content: @Composable () -> Unit) {
    val dark = isSystemInDarkTheme()
    val colors = when {
        Build.VERSION.SDK_INT >= Build.VERSION_CODES.S -> {
            val context = LocalContext.current
            if (dark) dynamicDarkColorScheme(context) else dynamicLightColorScheme(context)
        }
        dark -> darkColors
        else -> lightColors
    }
    val typography = typographyFor(LocalLayoutDirection.current)
    MaterialExpressiveTheme(colors, MotionScheme.expressive(), typography = typography, content = content)
}

/**
 * All words are English, and names of files are in any language. So the letters decide the direction of a text,
 * and the system only on which side it starts.
 */
private fun typographyFor(direction: LayoutDirection): Typography {
    val start = if (direction == LayoutDirection.Rtl) TextAlign.Right else TextAlign.Left
    return Typography().map { it.copy(textDirection = TextDirection.ContentOrLtr, textAlign = start) }
}

private fun Typography.map(change: (TextStyle) -> TextStyle) = Typography(
    displayLarge = change(displayLarge),
    displayMedium = change(displayMedium),
    displaySmall = change(displaySmall),
    headlineLarge = change(headlineLarge),
    headlineMedium = change(headlineMedium),
    headlineSmall = change(headlineSmall),
    titleLarge = change(titleLarge),
    titleMedium = change(titleMedium),
    titleSmall = change(titleSmall),
    bodyLarge = change(bodyLarge),
    bodyMedium = change(bodyMedium),
    bodySmall = change(bodySmall),
    labelLarge = change(labelLarge),
    labelMedium = change(labelMedium),
    labelSmall = change(labelSmall),
    displayLargeEmphasized = change(displayLargeEmphasized),
    displayMediumEmphasized = change(displayMediumEmphasized),
    displaySmallEmphasized = change(displaySmallEmphasized),
    headlineLargeEmphasized = change(headlineLargeEmphasized),
    headlineMediumEmphasized = change(headlineMediumEmphasized),
    headlineSmallEmphasized = change(headlineSmallEmphasized),
    titleLargeEmphasized = change(titleLargeEmphasized),
    titleMediumEmphasized = change(titleMediumEmphasized),
    titleSmallEmphasized = change(titleSmallEmphasized),
    bodyLargeEmphasized = change(bodyLargeEmphasized),
    bodyMediumEmphasized = change(bodyMediumEmphasized),
    bodySmallEmphasized = change(bodySmallEmphasized),
    labelLargeEmphasized = change(labelLargeEmphasized),
    labelMediumEmphasized = change(labelMediumEmphasized),
    labelSmallEmphasized = change(labelSmallEmphasized),
)

// Generated with Material's tonal spot scheme from the green of the icon, #2B7038.
private val lightColors = lightColorScheme(
    primary = Color(0xFF37693D),
    onPrimary = Color(0xFFFFFFFF),
    primaryContainer = Color(0xFFB8F0B8),
    onPrimaryContainer = Color(0xFF1E5027),
    inversePrimary = Color(0xFF9DD49E),
    secondary = Color(0xFF516350),
    onSecondary = Color(0xFFFFFFFF),
    secondaryContainer = Color(0xFFD4E8D0),
    onSecondaryContainer = Color(0xFF3A4B3A),
    tertiary = Color(0xFF39656C),
    onTertiary = Color(0xFFFFFFFF),
    tertiaryContainer = Color(0xFFBDEAF2),
    onTertiaryContainer = Color(0xFF1F4D54),
    background = Color(0xFFF7FBF2),
    onBackground = Color(0xFF181D18),
    surface = Color(0xFFF7FBF2),
    onSurface = Color(0xFF181D18),
    surfaceVariant = Color(0xFFDEE5D9),
    onSurfaceVariant = Color(0xFF424940),
    surfaceTint = Color(0xFF37693D),
    inverseSurface = Color(0xFF2D322C),
    inverseOnSurface = Color(0xFFEEF2E9),
    error = Color(0xFFBA1A1A),
    onError = Color(0xFFFFFFFF),
    errorContainer = Color(0xFFFFDAD6),
    onErrorContainer = Color(0xFF93000A),
    outline = Color(0xFF727970),
    outlineVariant = Color(0xFFC1C9BE),
    scrim = Color(0xFF000000),
    surfaceBright = Color(0xFFF7FBF2),
    surfaceDim = Color(0xFFD7DBD3),
    surfaceContainer = Color(0xFFEBEFE6),
    surfaceContainerHigh = Color(0xFFE5E9E1),
    surfaceContainerHighest = Color(0xFFE0E4DB),
    surfaceContainerLow = Color(0xFFF1F5EC),
    surfaceContainerLowest = Color(0xFFFFFFFF),
)

private val darkColors = darkColorScheme(
    primary = Color(0xFF9DD49E),
    onPrimary = Color(0xFF023913),
    primaryContainer = Color(0xFF1E5027),
    onPrimaryContainer = Color(0xFFB8F0B8),
    inversePrimary = Color(0xFF37693D),
    secondary = Color(0xFFB8CCB5),
    onSecondary = Color(0xFF243424),
    secondaryContainer = Color(0xFF3A4B3A),
    onSecondaryContainer = Color(0xFFD4E8D0),
    tertiary = Color(0xFFA1CED6),
    onTertiary = Color(0xFF00363D),
    tertiaryContainer = Color(0xFF1F4D54),
    onTertiaryContainer = Color(0xFFBDEAF2),
    background = Color(0xFF101510),
    onBackground = Color(0xFFE0E4DB),
    surface = Color(0xFF101510),
    onSurface = Color(0xFFE0E4DB),
    surfaceVariant = Color(0xFF424940),
    onSurfaceVariant = Color(0xFFC1C9BE),
    surfaceTint = Color(0xFF9DD49E),
    inverseSurface = Color(0xFFE0E4DB),
    inverseOnSurface = Color(0xFF2D322C),
    error = Color(0xFFFFB4AB),
    onError = Color(0xFF690005),
    errorContainer = Color(0xFF93000A),
    onErrorContainer = Color(0xFFFFDAD6),
    outline = Color(0xFF8C9389),
    outlineVariant = Color(0xFF424940),
    scrim = Color(0xFF000000),
    surfaceBright = Color(0xFF363A35),
    surfaceDim = Color(0xFF101510),
    surfaceContainer = Color(0xFF1C211C),
    surfaceContainerHigh = Color(0xFF272B26),
    surfaceContainerHighest = Color(0xFF313630),
    surfaceContainerLow = Color(0xFF181D18),
    surfaceContainerLowest = Color(0xFF0B0F0B),
)
