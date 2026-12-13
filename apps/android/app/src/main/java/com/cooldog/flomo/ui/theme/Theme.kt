package com.cooldog.flomo.ui.theme

import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.sp

object FlomoColors {
    val BgCanvas = Color(0xFFF5F6F7)
    val BgCard = Color(0xFFFFFFFF)
    val BgSubtle = Color(0xFFEFF1F3)
    val BgHover = Color(0xFFEAECEF)
    val BgActive = Color(0xFFE6F7EE)
    val BorderLight = Color(0xFFE7EAED)
    val BorderCard = Color(0xFFECEEF0)

    val TextPrimary = Color(0xFF1F2329)
    val TextSecondary = Color(0xFF5C6370)
    val TextMuted = Color(0xFF8F959E)

    val Accent = Color(0xFF30CF79)
    val AccentStrong = Color(0xFF22B365)
    val AccentDeep = Color(0xFF168649)
    val AccentSoft = Color(0xFFE9F9F0)
    val AccentSoftBorder = Color(0xFFCDEED9)

    val Danger = Color(0xFFE5484D)
    val DangerSoft = Color(0xFFFFECEC)
    val Warning = Color(0xFFF5A524)
    val WarningBg = Color(0xFFFEF3C7)
    val WarningText = Color(0xFF92400E)

    val HighlightBg = Color(0xFFFFF3A8)
    val SearchHitBg = Color(0xFFFDE68A)
    val SearchHitText = Color(0xFF78350F)

    val RefBg = Color(0xFFEFF6FF)
    val RefBorder = Color(0xFFDBEAFE)
    val RefText = Color(0xFF1D4ED8)

    val CodeBg = Color(0xFFF1F3F5)
    val CodeText = Color(0xFFC7254E)
    val PreBg = Color(0xFFF6F8FA)

    val SyncBusyBg = Color(0xFFE8F1FF)
    val SyncBusyText = Color(0xFF1D5FD1)
    val SyncErrBg = Color(0xFFFEE2E2)
    val SyncErrText = Color(0xFFB91C1C)

    // Heatmap 4-level Flomo emerald scale
    val Heat0Bg = Color(0xFFEBEDF0)
    val Heat0Text = Color(0xFF9BA1A8)
    val Heat1Bg = Color(0xFFB7F2D0)
    val Heat1Text = Color(0xFF166534)
    val Heat2Bg = Color(0xFF48D688)
    val Heat2Text = Color(0xFF0B4A26)
    val Heat3Bg = Color(0xFF179C54)
    val Heat3Text = Color(0xFFFFFFFF)
}

private val FlomoLightColorScheme = lightColorScheme(
    primary = FlomoColors.Accent,
    onPrimary = Color.White,
    primaryContainer = FlomoColors.AccentSoft,
    onPrimaryContainer = FlomoColors.AccentDeep,
    secondary = FlomoColors.AccentDeep,
    onSecondary = Color.White,
    secondaryContainer = FlomoColors.BgSubtle,
    onSecondaryContainer = FlomoColors.TextPrimary,
    background = FlomoColors.BgCanvas,
    onBackground = FlomoColors.TextPrimary,
    surface = FlomoColors.BgCard,
    onSurface = FlomoColors.TextPrimary,
    surfaceVariant = FlomoColors.BgSubtle,
    onSurfaceVariant = FlomoColors.TextSecondary,
    outline = FlomoColors.BorderLight,
    outlineVariant = FlomoColors.BorderCard,
    error = FlomoColors.Danger,
    onError = Color.White,
    errorContainer = FlomoColors.DangerSoft,
    onErrorContainer = FlomoColors.Danger,
)

private val FlomoTypography = Typography(
    titleLarge = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.Bold,
        fontSize = 18.sp,
        lineHeight = 24.sp,
        color = FlomoColors.TextPrimary,
    ),
    titleMedium = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.SemiBold,
        fontSize = 15.5.sp,
        lineHeight = 22.sp,
        color = FlomoColors.TextPrimary,
    ),
    titleSmall = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.SemiBold,
        fontSize = 13.5.sp,
        lineHeight = 19.sp,
        color = FlomoColors.TextPrimary,
    ),
    bodyLarge = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.Normal,
        fontSize = 15.sp,
        lineHeight = 24.sp,
        color = FlomoColors.TextPrimary,
    ),
    bodyMedium = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.Normal,
        fontSize = 14.sp,
        lineHeight = 22.sp,
        color = FlomoColors.TextPrimary,
    ),
    bodySmall = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.Normal,
        fontSize = 12.sp,
        lineHeight = 17.sp,
        color = FlomoColors.TextSecondary,
    ),
    labelMedium = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.Medium,
        fontSize = 12.sp,
        lineHeight = 16.sp,
    ),
    labelSmall = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.Medium,
        fontSize = 11.sp,
        lineHeight = 14.sp,
    ),
)

@Composable
fun CoolDogFlomoTheme(content: @Composable () -> Unit) {
    MaterialTheme(
        colorScheme = FlomoLightColorScheme,
        typography = FlomoTypography,
        content = content,
    )
}
