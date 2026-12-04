package com.remoteferry.android.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/** Colors of the approved design (desktop and iOS), light and dark. */
@Immutable
data class Palette(
    val header: Color,
    val background: Color,
    val surface: Color,
    val border: Color,
    val text: Color,
    val muted: Color,
    val input: Color,
    val avatarBackground: Color,
    val avatarText: Color,
    val link: Color,
    val star: Color,
    val ok: Color,
    val danger: Color,
)

object Brand {
    val brand = Color(0xFFC2541C)        // buttons, white text on it
    val accent = Color(0xFFEF7F45)

    /** Session chrome (always dark, over the remote screen). */
    val bar = Color(0xF214213D)
    val barText = Color(0xFFE8EDF6)
    val barMuted = Color(0xFFC8D3E4)
    val key = Color(0xFF26334F)
    val fkey = Color(0xFF1D2943)
    val keysBackground = Color(0xFF14213D)
    val online = Color(0xFF3ECF7A)
    val warn = Color(0xFFF0B45A)
    val idle = Color(0xFF9AA6B8)
}

private val Light = Palette(
    header = Color(0xFF14213D), background = Color(0xFFF3F5F9), surface = Color(0xFFFFFFFF),
    border = Color(0xFFE1E6EE), text = Color(0xFF14213D), muted = Color(0xFF58677E), input = Color(0xFFF6F8FB),
    avatarBackground = Color(0xFFFDE7DA), avatarText = Color(0xFFB04A17), link = Color(0xFFB04A17),
    star = Color(0xFFE0752F), ok = Color(0xFF17804A), danger = Color(0xFFB3261E),
)

private val Dark = Palette(
    header = Color(0xFF081020), background = Color(0xFF0D1526), surface = Color(0xFF151F35),
    border = Color(0xFF27344F), text = Color(0xFFE8EDF6), muted = Color(0xFFA3B2C8), input = Color(0xFF0F182B),
    avatarBackground = Color(0xFF33231C), avatarText = Color(0xFFF6A77A), link = Color(0xFFF6A77A),
    star = Color(0xFFF6A77A), ok = Color(0xFF5FD99A), danger = Color(0xFFFF8A80),
)

val LocalPalette = staticCompositionLocalOf { Light }

object Theme {
    val colors: Palette @Composable get() = LocalPalette.current
    fun mono(size: TextUnit, weight: FontWeight = FontWeight.Normal) = TextStyle(fontFamily = FontFamily.Monospace, fontSize = size, fontWeight = weight)
}

@Composable
fun RemoteFerryTheme(content: @Composable () -> Unit) {
    val dark = isSystemInDarkTheme()
    val p = if (dark) Dark else Light
    val scheme = if (dark) {
        darkColorScheme(primary = Brand.brand, onPrimary = Color.White, background = p.background, surface = p.surface,
            onSurface = p.text, onBackground = p.text, surfaceContainerLow = p.surface, surfaceContainer = p.surface,
            surfaceContainerHigh = p.surface, surfaceContainerHighest = p.input, outline = p.border, error = p.danger,
            secondary = Brand.brand, tertiary = Brand.accent, onSurfaceVariant = p.muted)
    } else {
        lightColorScheme(primary = Brand.brand, onPrimary = Color.White, background = p.background, surface = p.surface,
            onSurface = p.text, onBackground = p.text, surfaceContainerLow = p.surface, surfaceContainer = p.surface,
            surfaceContainerHigh = p.surface, surfaceContainerHighest = p.input, outline = p.border, error = p.danger,
            secondary = Brand.brand, tertiary = Brand.accent, onSurfaceVariant = p.muted)
    }
    CompositionLocalProvider(LocalPalette provides p) {
        MaterialTheme(colorScheme = scheme, content = content)
    }
}

/** A card as in the design: surface, 1 px border, 16 px radius. */
@Composable
fun Card(modifier: Modifier = Modifier, padding: Dp = 16.dp, content: @Composable () -> Unit) {
    val shape = RoundedCornerShape(16.dp)
    Box(
        modifier
            .fillMaxWidth()
            .background(Theme.colors.surface, shape)
            .border(1.dp, Theme.colors.border, shape)
            .padding(padding),
    ) { content() }
}

@Composable
fun SectionLabel(text: String) {
    Text(
        text.uppercase(),
        fontSize = 12.sp,
        fontWeight = FontWeight.Bold,
        letterSpacing = 0.9.sp,
        color = Theme.colors.muted,
    )
}

@Composable
fun PrimaryButton(
    text: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    height: Dp = 52.dp,
    content: (@Composable () -> Unit)? = null,
) {
    Button(
        onClick = onClick,
        enabled = enabled,
        modifier = modifier.defaultMinSize(minHeight = height),
        shape = RoundedCornerShape(12.dp),
        colors = ButtonDefaults.buttonColors(
            containerColor = Brand.brand, contentColor = Color.White,
            disabledContainerColor = Brand.brand.copy(alpha = 0.55f), disabledContentColor = Color.White,
        ),
        contentPadding = PaddingValues(horizontal = 18.dp),
    ) {
        if (content != null) content() else Text(text, fontSize = 16.sp, fontWeight = FontWeight.Bold)
    }
}

@Composable
fun SecondaryButton(text: String, onClick: () -> Unit, modifier: Modifier = Modifier, height: Dp = 44.dp) {
    OutlinedButton(
        onClick = onClick,
        modifier = modifier.defaultMinSize(minHeight = height),
        shape = RoundedCornerShape(12.dp),
        border = BorderStroke(1.dp, Theme.colors.border),
        colors = ButtonDefaults.outlinedButtonColors(containerColor = Theme.colors.surface, contentColor = Theme.colors.text),
        contentPadding = PaddingValues(horizontal = 14.dp),
    ) {
        Text(text, fontSize = 15.sp, fontWeight = FontWeight.SemiBold)
    }
}

/** Status bar icons for the screen on show: light over the dark header, dark over a light background. */
@Composable
fun StatusBarIcons(lightIcons: Boolean) {
    val view = androidx.compose.ui.platform.LocalView.current
    val activity = androidx.compose.ui.platform.LocalContext.current as? android.app.Activity ?: return
    androidx.compose.runtime.DisposableEffect(lightIcons) {
        val c = androidx.core.view.WindowCompat.getInsetsController(activity.window, view)
        val before = c.isAppearanceLightStatusBars
        c.isAppearanceLightStatusBars = !lightIcons
        onDispose { c.isAppearanceLightStatusBars = before }
    }
}
